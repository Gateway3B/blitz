//! YUV 4:2:0 (limited range) to RGBA, for decoders that give planes: any row
//! strides, chroma planar or interleaved.

/// Fixed-point (x 1024) factors from YUV to RGB: Cr to red, Cb and Cr to
/// green, Cb to blue
struct Matrix {
    rv: i32,
    gu: i32,
    gv: i32,
    bu: i32,
}

const BT709: Matrix = Matrix {
    rv: 1836,
    gu: 218,
    gv: 546,
    bu: 2163,
};

const BT601: Matrix = Matrix {
    rv: 1634,
    gu: 400,
    gv: 833,
    bu: 2066,
};

/// A picture's three planes. A chroma sample covers two columns and two rows;
/// `uv_step` is the distance between neighbouring ones (1 planar, 2 when the
/// U and V planes interleave).
pub(super) struct Planes<'a> {
    pub(super) y: &'a [u8],
    pub(super) u: &'a [u8],
    pub(super) v: &'a [u8],
    pub(super) y_row: usize,
    pub(super) uv_row: usize,
    pub(super) uv_step: usize,
}

/// The `(left, top, width, height)` rectangle of `planes` as opaque RGBA, or
/// `None` when the planes do not hold it.
pub(super) fn to_rgba(
    planes: &Planes<'_>,
    (left, top, width, height): (usize, usize, usize, usize),
    bt709: bool,
) -> Option<Vec<u8>> {
    let Planes {
        y,
        u,
        v,
        y_row,
        uv_row,
        uv_step,
    } = *planes;
    if width == 0 || height == 0 {
        return None;
    }
    // Every row the rectangle reads is in the planes: checked once here
    let last_row = top + height - 1;
    let chroma_end = (last_row / 2) * uv_row + (left + width - 1) / 2 * uv_step + 1;
    if y.len() < last_row * y_row + left + width || u.len() < chroma_end || v.len() < chroma_end {
        return None;
    }
    let m = if bt709 { BT709 } else { BT601 };
    let mut rgba = vec![255u8; width * height * 4];
    for (row, out) in rgba.chunks_exact_mut(width * 4).enumerate() {
        let y_line = &y[(top + row) * y_row + left..][..width];
        let chroma = (top + row) / 2 * uv_row;
        let (u_line, v_line) = (&u[chroma..], &v[chroma..]);
        for (col, (luma, pixel)) in y_line.iter().zip(out.as_chunks_mut::<4>().0).enumerate() {
            let at = (left + col) / 2 * uv_step;
            // 512 rounds the shift by 10 to the nearest
            let luma = (i32::from(*luma) - 16) * 1192 + 512;
            let (cb, cr) = (i32::from(u_line[at]) - 128, i32::from(v_line[at]) - 128);
            pixel[0] = ((luma + m.rv * cr) >> 10).clamp(0, 255) as u8;
            pixel[1] = ((luma - m.gu * cb - m.gv * cr) >> 10).clamp(0, 255) as u8;
            pixel[2] = ((luma + m.bu * cb) >> 10).clamp(0, 255) as u8;
        }
    }
    Some(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 4x2 picture: white, black, then limited-range BT.601 red and blue,
    /// in a 6-wide Y plane and interleaved chroma (as Android's NV12 is).
    #[test]
    fn colours_come_out_at_their_places_through_strides_and_a_crop() {
        // Y: 2 rows of 6 (stride 6), the picture in columns 0..4
        let y = [235, 16, 81, 41, 0, 0, 235, 16, 81, 41, 0, 0];
        // Chroma for columns (0,1) and (2,3): white/black share U=V=128;
        // red and blue each get their own column pair here, so use one row of
        // interleaved UV: [U0, V0, U1, V1, pad]. Red U=90 V=240; blue U=240 V=110.
        let uv = [128, 128, 90, 240, 0, 0];
        let planes = Planes {
            y: &y,
            u: &uv,
            v: &uv[1..],
            y_row: 6,
            uv_row: 6,
            uv_step: 2,
        };
        let rgba = to_rgba(&planes, (0, 0, 4, 2), false).unwrap();
        let px = |i: usize| &rgba[i * 4..i * 4 + 4];
        assert_eq!(px(0), [255, 255, 255, 255]);
        assert_eq!(px(1), [0, 0, 0, 255]);
        // Columns 2 and 3 share the red-ish chroma sample: 2 is Y=81 (red's luma)
        let red = px(2);
        assert!(red[0] > 240 && red[1] < 20 && red[2] < 20, "{red:?}");
        // The second row repeats the first
        assert_eq!(px(4), px(0));
        // A crop that runs past the planes is refused
        assert!(to_rgba(&planes, (3, 0, 4, 2), false).is_none());
    }
}
