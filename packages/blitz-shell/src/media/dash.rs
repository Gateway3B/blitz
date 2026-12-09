//! DASH manifests (MPEG-DASH MPDs) in the on-demand profile: each
//! representation is one fragmented MP4 file indexed by its `sidx` box
//! (`SegmentBase` with an `indexRange`). That is what YouTube serves, and
//! what a page would hand Shaka; here a `<video>` takes the manifest as its
//! `src`. Templated segments (`SegmentTemplate`, `SegmentList`) and live
//! manifests are not read.

/// One encoding of one stream
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Representation {
    pub(super) url: String,
    pub(super) mime: String,
    pub(super) codecs: String,
    pub(super) bandwidth: u64,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) frame_rate: f64,
    /// The `moov`, when the manifest says where it is
    pub(super) init: Option<(u64, u64)>,
    /// The `sidx`
    pub(super) index: (u64, u64),
}

#[derive(Debug, Default)]
pub(super) struct Manifest {
    /// Seconds
    pub(super) duration: Option<f64>,
    pub(super) representations: Vec<Representation>,
}

/// The tallest picture a stream is picked at: the pictures are converted
/// and uploaded on the CPU, which taller ones would outrun on a small device
const MAX_HEIGHT: u32 = 720;
/// Sound above this rate gains nothing a listener hears through a device
const MAX_SOUND_BANDWIDTH: u64 = 192_000;

/// Whether `bytes` is an MPD rather than media
pub(super) fn is_manifest(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(512)];
    let text = String::from_utf8_lossy(head);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    text.starts_with('<') && text.contains("<MPD")
}

pub(super) fn parse(text: &str) -> Result<Manifest, String> {
    let document = roxmltree::Document::parse(text).map_err(|error| error.to_string())?;
    let mpd = document.root_element();
    if mpd.tag_name().name() != "MPD" {
        return Err("not a DASH manifest".into());
    }
    if mpd.attribute("type") == Some("dynamic") {
        return Err("live DASH is not supported".into());
    }
    let mut manifest = Manifest {
        duration: mpd
            .attribute("mediaPresentationDuration")
            .and_then(iso_duration),
        representations: Vec::new(),
    };
    let base = base_url(mpd, None);
    for period in children(mpd, "Period") {
        let base = base_url(period, base.as_deref());
        for set in children(period, "AdaptationSet") {
            let base = base_url(set, base.as_deref());
            for representation in children(set, "Representation") {
                if let Some(parsed) = read_representation(set, representation, base.as_deref()) {
                    manifest.representations.push(parsed);
                }
            }
        }
    }
    Ok(manifest)
}

fn children<'a, 'input>(
    node: roxmltree::Node<'a, 'input>,
    name: &'static str,
) -> impl Iterator<Item = roxmltree::Node<'a, 'input>> {
    node.children()
        .filter(move |child| child.is_element() && child.tag_name().name() == name)
}

/// The node's `BaseURL`, resolved against its parent's
fn base_url(node: roxmltree::Node, parent: Option<&str>) -> Option<String> {
    let Some(own) = children(node, "BaseURL")
        .next()
        .and_then(|base| base.text())
        .map(str::trim)
    else {
        return parent.map(str::to_string);
    };
    match parent.and_then(|parent| url::Url::parse(parent).ok()) {
        Some(parent) => parent.join(own).ok().map(String::from),
        None => Some(own.to_string()),
    }
}

/// A representation that names its file and index; others are skipped
fn read_representation(
    set: roxmltree::Node,
    node: roxmltree::Node,
    base: Option<&str>,
) -> Option<Representation> {
    // Attributes a representation may leave to its adaptation set
    let attribute = |name: &str| node.attribute(name).or_else(|| set.attribute(name));
    let url = base_url(node, base)?;
    url::Url::parse(&url).ok()?;
    let segment_base =
        children(node, "SegmentBase").next().or_else(|| children(set, "SegmentBase").next())?;
    let index = segment_base.attribute("indexRange").and_then(byte_range)?;
    let init = children(segment_base, "Initialization")
        .next()
        .and_then(|init| init.attribute("range"))
        .and_then(byte_range);
    let mut mime = attribute("mimeType").unwrap_or_default().to_string();
    if mime.is_empty() {
        mime = match attribute("contentType") {
            Some("audio") => "audio/mp4".into(),
            Some("video") => "video/mp4".into(),
            _ => String::new(),
        };
    }
    Some(Representation {
        url,
        mime,
        codecs: attribute("codecs").unwrap_or_default().to_string(),
        bandwidth: attribute("bandwidth")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0),
        width: attribute("width")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0),
        height: attribute("height")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0),
        frame_rate: attribute("frameRate").and_then(frame_rate).unwrap_or(0.0),
        init,
        index,
    })
}

/// `a-b`
fn byte_range(value: &str) -> Option<(u64, u64)> {
    let (start, end) = value.trim().split_once('-')?;
    let (start, end) = (start.parse().ok()?, end.parse().ok()?);
    (start <= end).then_some((start, end))
}

/// `30` or `30000/1001`
fn frame_rate(value: &str) -> Option<f64> {
    match value.split_once('/') {
        Some((numerator, denominator)) => {
            let denominator: f64 = denominator.parse().ok()?;
            (denominator > 0.0).then(|| numerator.parse::<f64>().ok().map(|n| n / denominator))?
        }
        None => value.parse().ok(),
    }
}

/// An ISO 8601 duration as DASH writes them (`PT1H2M3.5S`, `P1DT2H`), in seconds
fn iso_duration(value: &str) -> Option<f64> {
    let rest = value.trim().strip_prefix('P')?;
    let (days, time) = match rest.split_once('T') {
        Some((days, time)) => (days, time),
        None => (rest, ""),
    };
    let mut seconds = 0.0;
    if !days.is_empty() {
        seconds += days.strip_suffix('D')?.parse::<f64>().ok()? * 86_400.0;
    }
    let mut number = String::new();
    for character in time.chars() {
        let unit = match character {
            'H' => 3600.0,
            'M' => 60.0,
            'S' => 1.0,
            _ => {
                number.push(character);
                continue;
            }
        };
        seconds += number.parse::<f64>().ok()? * unit;
        number.clear();
    }
    number.is_empty().then_some(seconds)
}

impl Manifest {
    /// The H.264 stream to show: the tallest at most `MAX_HEIGHT` and 30
    /// frames a second, else at most that tall, else the shortest
    pub(super) fn pictures(&self) -> Option<&Representation> {
        let h264 = || {
            self.representations.iter().filter(|representation| {
                representation.mime.starts_with("video")
                    && representation.codecs.starts_with("avc1")
            })
        };
        let fits = |r: &&Representation| r.height <= MAX_HEIGHT;
        let tallest = |r: &&Representation| (r.height, r.bandwidth);
        h264()
            .filter(fits)
            .filter(|r| r.frame_rate <= 30.5)
            .max_by_key(tallest)
            .or_else(|| h264().filter(fits).max_by_key(tallest))
        .or_else(|| h264().min_by_key(|r| (r.height, r.bandwidth)))
    }

    /// The AAC stream to hear: the richest up to `MAX_SOUND_BANDWIDTH`
    pub(super) fn sound(&self) -> Option<&Representation> {
        let aac = || {
            self.representations.iter().filter(|representation| {
                representation.mime.starts_with("audio")
                    && representation.codecs.starts_with("mp4a")
            })
        };
        aac()
            .filter(|r| r.bandwidth <= MAX_SOUND_BANDWIDTH)
            .max_by_key(|r| r.bandwidth)
            .or_else(|| aac().min_by_key(|r| r.bandwidth))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static"
     mediaPresentationDuration="PT10M35.5S" profiles="urn:mpeg:dash:profile:isoff-on-demand:2011">
  <BaseURL>https://media.example/videos/</BaseURL>
  <Period>
    <AdaptationSet mimeType="video/mp4">
      <Representation id="1" codecs="avc1.4D401E" bandwidth="250000" width="640" height="360" frameRate="30">
        <BaseURL>360.mp4</BaseURL>
        <SegmentBase indexRange="741-2248"><Initialization range="0-740"/></SegmentBase>
      </Representation>
      <Representation id="2" codecs="avc1.4D401F" bandwidth="400000" width="854" height="480" frameRate="30000/1001">
        <BaseURL>480.mp4</BaseURL>
        <SegmentBase indexRange="741-2248"><Initialization range="0-740"/></SegmentBase>
      </Representation>
      <Representation id="3" codecs="avc1.4D4020" bandwidth="2000000" width="1280" height="720" frameRate="60">
        <BaseURL>720.mp4</BaseURL>
        <SegmentBase indexRange="740-2247"><Initialization range="0-739"/></SegmentBase>
      </Representation>
      <Representation id="4" codecs="vp9" bandwidth="500000" width="854" height="480" frameRate="30" mimeType="video/webm">
        <BaseURL>480.webm</BaseURL>
        <SegmentBase indexRange="220-2370"/>
      </Representation>
    </AdaptationSet>
    <AdaptationSet contentType="audio">
      <Representation id="5" codecs="mp4a.40.2" bandwidth="130000" mimeType="audio/mp4">
        <BaseURL>https://cdn.example/sound.m4a</BaseURL>
        <SegmentBase indexRange="632-1500"><Initialization range="0-631"/></SegmentBase>
      </Representation>
      <Representation id="6" codecs="mp4a.40.5" bandwidth="50000" mimeType="audio/mp4">
        <BaseURL>low.m4a</BaseURL>
        <SegmentBase indexRange="632-1500"/>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;

    #[test]
    fn reads_representations_and_picks_what_plays() {
        assert!(is_manifest(MANIFEST.as_bytes()));
        assert!(!is_manifest(b"\0\0\0\x1cftypdash"));
        let manifest = parse(MANIFEST).unwrap();
        assert_eq!(manifest.duration, Some(635.5));
        assert_eq!(manifest.representations.len(), 6);
        let pictures = manifest.pictures().unwrap();
        assert_eq!(pictures.url, "https://media.example/videos/480.mp4");
        assert_eq!(pictures.init, Some((0, 740)));
        assert_eq!(pictures.index, (741, 2248));
        assert!((pictures.frame_rate - 29.97).abs() < 0.01);
        let sound = manifest.sound().unwrap();
        assert_eq!(sound.url, "https://cdn.example/sound.m4a");
        assert_eq!(sound.mime, "audio/mp4");
    }

    #[test]
    fn durations() {
        assert_eq!(iso_duration("PT1H2M3.5S"), Some(3723.5));
        assert_eq!(iso_duration("P1DT1S"), Some(86_401.0));
        assert_eq!(iso_duration("PT"), Some(0.0));
        assert_eq!(iso_duration("1H"), None);
    }

    #[test]
    fn live_and_templated_manifests_are_refused_or_skipped() {
        assert!(parse(r#"<MPD type="dynamic"><Period/></MPD>"#).is_err());
        let templated = parse(
            r#"<MPD><Period><AdaptationSet mimeType="video/mp4"><Representation codecs="avc1" bandwidth="1">
            <BaseURL>https://a.example/v.mp4</BaseURL><SegmentTemplate media="$Number$.m4s"/>
            </Representation></AdaptationSet></Period></MPD>"#,
        )
        .unwrap();
        assert!(templated.representations.is_empty());
    }
}
