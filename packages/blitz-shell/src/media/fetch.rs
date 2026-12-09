//! Byte ranges of a remote file, for sources played while they download.

use blitz_traits::net::Bytes;
use std::sync::OnceLock;
use std::time::Duration;

/// Fetches parts of files. Called from the media threads, never the page's.
pub(super) trait Fetch: Send + Sync {
    /// Bytes `start..=end` of `url`
    fn range(&self, url: &str, start: u64, end: u64) -> Result<Bytes, String>;
}

/// Over HTTP, with a `Range` header and a few tries
pub(super) struct HttpFetch;

/// Tries for one range before giving up on it
const TRIES: u32 = 3;

fn client() -> &'static reqwest::blocking::Client {
    // Made on a media thread: reqwest's blocking client runs its own runtime,
    // which cannot start inside the page's
    static CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        let builder = reqwest::blocking::Client::builder();
        #[cfg(target_os = "android")]
        let builder = builder.tls_backend_preconfigured(android_tls());
        builder
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_default()
    })
}

/// rustls with the ring provider and Mozilla's roots, as blitz-net has on
/// Android (aws-lc needs CMake to cross-compile)
#[cfg(target_os = "android")]
#[allow(deprecated, reason = "ring's provider lacks post-quantum key exchange")]
fn android_tls() -> rustls::ClientConfig {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("ring supports the default TLS versions")
    .with_root_certificates(roots)
    .with_no_client_auth()
}

impl Fetch for HttpFetch {
    fn range(&self, url: &str, start: u64, end: u64) -> Result<Bytes, String> {
        let mut error = String::new();
        for attempt in 0..TRIES {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(300 * u64::from(attempt)));
            }
            match fetch_once(url, start, end) {
                Ok(bytes) => return Ok(bytes),
                Err(why) => error = why,
            }
        }
        Err(error)
    }
}

fn fetch_once(url: &str, start: u64, end: u64) -> Result<Bytes, String> {
    let response = client()
        .get(url)
        .header(reqwest::header::RANGE, format!("bytes={start}-{end}"))
        .send()
        .and_then(|response| response.error_for_status())
        .map_err(|error| error.to_string())?;
    let partial = response.status() == reqwest::StatusCode::PARTIAL_CONTENT;
    let bytes = response.bytes().map_err(|error| error.to_string())?;
    if partial {
        return Ok(bytes);
    }
    // A server that ignores ranges sends the whole file
    let (start, end) = (start as usize, (end as usize + 1).min(bytes.len()));
    if start >= end {
        return Err("the range is past the end of the file".into());
    }
    Ok(bytes.slice(start..end))
}

#[cfg(test)]
pub(super) mod memory {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// Files held in memory, counting the ranges asked of them
    #[derive(Default)]
    pub(in crate::media) struct MemoryFetch {
        pub(in crate::media) files: HashMap<String, Bytes>,
        pub(in crate::media) requests: Mutex<Vec<(String, u64, u64)>>,
    }

    impl Fetch for MemoryFetch {
        fn range(&self, url: &str, start: u64, end: u64) -> Result<Bytes, String> {
            self.requests
                .lock()
                .unwrap()
                .push((url.to_string(), start, end));
            let file = self.files.get(url).ok_or("no such file")?;
            let end = (end as usize + 1).min(file.len());
            Ok(file.slice(start as usize..end))
        }
    }
}
