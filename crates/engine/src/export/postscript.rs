//! Export a PDF ▸ PostScript or EPS, made from page images.
//!
//! Each page is drawn at a resolution, laid over white paper, compressed with Flate and written
//! as an ASCII85 `image` (PostScript language level 3), so the file opens in any level 3
//! interpreter with the page looking as it does on screen. Text is part of the picture, not
//! selectable or scalable. For vector output, Ghostscript can convert the saved PDF instead.

use std::io::Write;

use flate2::{Compression, write::ZlibEncoder};

use super::{Exporter, over_white};

/// Which file to write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostScriptKind {
    /// A print file: every page, each with its own page size.
    Ps,
    /// Encapsulated PostScript: one page, with a bounding box, for placing in another document.
    Eps,
}

impl PostScriptKind {
    pub fn extension(self) -> &'static str {
        match self {
            PostScriptKind::Ps => "ps",
            PostScriptKind::Eps => "eps",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PostScriptKind::Ps => "PostScript",
            PostScriptKind::Eps => "EPS",
        }
    }
}

/// The most one PostScript file may hold (1 GiB): it is built in memory before it is saved, so
/// a long document at a high resolution is refused with a way out rather than run the machine out.
pub const MAX_POSTSCRIPT_BYTES: usize = 1 << 30;

/// Characters of ASCII85 on a line.
const LINE: usize = 72;

/// `data` as ASCII85 ending in `~>`, in lines of about [`LINE`] characters. No line starts with
/// `%`, which a spooler would take for a comment.
pub fn ascii85(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 4 * 5 + data.len() / LINE + 16);
    let mut on_line = 0usize;
    let mut put = |out: &mut Vec<u8>, c: u8| {
        if on_line >= LINE && c != b'%' {
            out.push(b'\n');
            on_line = 0;
        }
        out.push(c);
        on_line += 1;
    };
    for chunk in data.chunks(4) {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        let mut value = u32::from_be_bytes(word);
        if chunk.len() == 4 && value == 0 {
            put(&mut out, b'z');
            continue;
        }
        let mut digits = [0u8; 5];
        for d in digits.iter_mut().rev() {
            *d = (value % 85) as u8 + b'!';
            value /= 85;
        }
        for &d in digits.iter().take(chunk.len() + 1) {
            put(&mut out, d);
        }
    }
    out.extend_from_slice(b"~>\n");
    out
}

/// A bounding-box size: the next whole point, ignoring the float noise a page size carries
/// (300.006 is a 300-point page).
fn whole(v: f64) -> u64 {
    if v.is_finite() { (v - 0.01).ceil().max(1.0) as u64 } else { 1 }
}

/// A length in points for a PostScript file: three decimals at most, no trailing zeros.
fn points(v: f64) -> String {
    let s = format!("{:.3}", if v.is_finite() { v.max(0.0) } else { 0.0 });
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// One page as PostScript: a `width × height` premultiplied RGBA raster drawn to fill
/// `pt_w × pt_h` points, the `number`th of the file. An EPS page has no `setpagedevice`.
pub fn page_postscript(width: u32, height: u32, rgba: &[u8], pt_w: f64, pt_h: f64, number: usize, kind: PostScriptKind) -> Result<Vec<u8>, String> {
    let expected = usize::try_from(width).ok().zip(usize::try_from(height).ok()).and_then(|(w, h)| w.checked_mul(h)?.checked_mul(4));
    if width == 0 || height == 0 || expected != Some(rgba.len()) {
        return Err(format!("page {number}: a {width}×{height} raster does not match its {} bytes", rgba.len()));
    }
    let mut z = ZlibEncoder::new(Vec::new(), Compression::new(6));
    z.write_all(&over_white(rgba)).map_err(|e| e.to_string())?;
    let packed = z.finish().map_err(|e| e.to_string())?;
    let (bw, bh) = (whole(pt_w), whole(pt_h));
    let mut out = Vec::with_capacity(packed.len() / 4 * 5 + 1024);
    let head = match kind {
        PostScriptKind::Ps => format!(
            "%%Page: {number} {number}\n%%PageBoundingBox: 0 0 {bw} {bh}\n%%BeginPageSetup\n<< /PageSize [{} {}] >> setpagedevice\n%%EndPageSetup\n",
            points(pt_w),
            points(pt_h)
        ),
        PostScriptKind::Eps => String::new(),
    };
    out.extend_from_slice(head.as_bytes());
    let body = format!(
        "gsave\n{} {} scale\n/DeviceRGB setcolorspace\n<< /ImageType 1 /Width {width} /Height {height} /BitsPerComponent 8\n   /Decode [0 1 0 1 0 1] /ImageMatrix [{width} 0 0 -{height} 0 {height}]\n   /Interpolate true\n   /DataSource currentfile /ASCII85Decode filter /FlateDecode filter >> image\n",
        points(pt_w),
        points(pt_h)
    );
    out.extend_from_slice(body.as_bytes());
    out.extend_from_slice(&ascii85(&packed));
    out.extend_from_slice(b"grestore\nshowpage\n");
    Ok(out)
}

/// The lines that begin a file whose pages are `sizes` points across and high.
pub fn header(kind: PostScriptKind, sizes: &[(f64, f64)]) -> Vec<u8> {
    let bw = whole(sizes.iter().map(|s| s.0).fold(1.0f64, f64::max));
    let bh = whole(sizes.iter().map(|s| s.1).fold(1.0f64, f64::max));
    let mut s = String::new();
    match kind {
        PostScriptKind::Ps => s.push_str("%!PS-Adobe-3.0\n"),
        PostScriptKind::Eps => s.push_str("%!PS-Adobe-3.0 EPSF-3.0\n"),
    }
    s.push_str("%%Creator: PdfXraft (page images)\n");
    s.push_str(&format!("%%BoundingBox: 0 0 {bw} {bh}\n"));
    if kind == PostScriptKind::Eps {
        let (w, h) = sizes.first().copied().unwrap_or((1.0, 1.0));
        s.push_str(&format!("%%HiResBoundingBox: 0 0 {} {}\n", points(w), points(h)));
    }
    s.push_str(&format!("%%Pages: {}\n%%DocumentData: Clean7Bit\n%%LanguageLevel: 3\n", sizes.len()));
    if kind == PostScriptKind::Ps {
        s.push_str("%%PageOrder: Ascend\n");
    }
    s.push_str("%%EndComments\n");
    s.into_bytes()
}

impl Exporter {
    /// `pages` (0-based, in order) written to `out` as PostScript, or as EPS when `kind` says so
    /// (exactly one page), each drawn at `dpi`, at most what the renderer's size limits allow.
    /// A page that fails to draw stops the export with its error.
    pub fn postscript(&mut self, out: &mut impl Write, pages: &[usize], dpi: f64, kind: PostScriptKind) -> Result<(), String> {
        if pages.is_empty() {
            return Err("no pages to export".into());
        }
        if kind == PostScriptKind::Eps && pages.len() != 1 {
            return Err(format!("an EPS file holds one page, {} were chosen", pages.len()));
        }
        let mut sizes = Vec::with_capacity(pages.len());
        for &p in pages {
            self.check(p)?;
            let (w, h) = self.sizes.get(p).copied().unwrap_or((612.0, 792.0));
            sizes.push((f64::from(w), f64::from(h)));
        }
        let io = |e: std::io::Error| e.to_string();
        let mut written = 0usize;
        let head = header(kind, &sizes);
        written += head.len();
        out.write_all(&head).map_err(io)?;
        out.write_all(b"%%BeginProlog\n%%EndProlog\n").map_err(io)?;
        for (n, (&p, &(w, h))) in pages.iter().zip(&sizes).enumerate() {
            let r = self.renderer.render(pdfcraft_render::RenderRequest {
                page: p,
                scale: (dpi.clamp(18.0, 1200.0) / 72.0) as f32,
                ..Default::default()
            });
            if let Some(e) = r.error {
                return Err(format!("page {}: {e}", p + 1));
            }
            let page = page_postscript(r.width, r.height, &r.rgba, w, h, n + 1, kind)?;
            written = written.saturating_add(page.len());
            if written > MAX_POSTSCRIPT_BYTES {
                return Err(format!(
                    "the file would pass {} MB at {dpi} dpi by page {}: export fewer pages or use a lower resolution",
                    MAX_POSTSCRIPT_BYTES >> 20,
                    p + 1
                ));
            }
            out.write_all(&page).map_err(io)?;
        }
        out.write_all(b"%%Trailer\n%%EOF\n").map_err(io)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode85(text: &[u8]) -> Vec<u8> {
        let body: Vec<u8> = text.iter().copied().take_while(|&c| c != b'~').filter(|c| !c.is_ascii_whitespace()).collect();
        let mut out = Vec::new();
        let mut group: Vec<u8> = Vec::new();
        let flush = |group: &mut Vec<u8>, out: &mut Vec<u8>| {
            let n = group.len();
            if n < 2 {
                return;
            }
            let mut value = 0u32;
            for i in 0..5 {
                value = value.wrapping_mul(85).wrapping_add(u32::from(group.get(i).map_or(84, |c| c - b'!')));
            }
            out.extend_from_slice(&value.to_be_bytes()[..n - 1]);
            group.clear();
        };
        for c in body {
            if c == b'z' {
                out.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            group.push(c);
            if group.len() == 5 {
                flush(&mut group, &mut out);
            }
        }
        flush(&mut group, &mut out);
        out
    }

    #[test]
    fn ascii85_matches_the_known_answers() {
        assert_eq!(ascii85(b"Man "), b"9jqo^~>\n");
        assert_eq!(ascii85(&[0, 0, 0, 0]), b"z~>\n");
        assert_eq!(ascii85(b""), b"~>\n");
        assert_eq!(ascii85(b"M"), b"9`~>\n");
    }

    #[test]
    fn ascii85_round_trips_every_length_and_never_starts_a_line_with_a_percent() {
        let data: Vec<u8> = (0..3000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
        for len in [0, 1, 2, 3, 4, 5, 71, 72, 73, 1000, 3000] {
            let text = ascii85(&data[..len]);
            assert_eq!(decode85(&text), &data[..len], "length {len}");
            assert!(text.split(|&c| c == b'\n').all(|line| !line.starts_with(b"%")), "a line starts with %");
        }
        let text = ascii85(&vec![0x12u8; 4000]);
        assert!(text.split(|&c| c == b'\n').all(|line| !line.starts_with(b"%")));
    }

    #[test]
    fn a_page_is_a_flate_compressed_image_of_its_pixels_on_white() {
        // 2×1: opaque red and half-transparent black (premultiplied: 0,0,0,128 → grey over white).
        let rgba = [255u8, 0, 0, 255, 0, 0, 0, 128];
        let ps = page_postscript(2, 1, &rgba, 100.004, 50.5, 3, PostScriptKind::Ps).unwrap();
        let text = String::from_utf8_lossy(&ps).into_owned();
        assert!(text.starts_with("%%Page: 3 3\n%%PageBoundingBox: 0 0 100 51\n"), "{text}");
        assert!(text.contains("<< /PageSize [100.004 50.5] >> setpagedevice"));
        assert!(text.contains("100.004 50.5 scale"));
        assert!(text.ends_with("grestore\nshowpage\n"));
        let start = text.find(">> image\n").unwrap() + ">> image\n".len();
        let end = text.rfind("grestore").unwrap();
        let packed = decode85(&ps[start..end]);
        let mut raw = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::ZlibDecoder::new(&packed[..]), &mut raw).unwrap();
        assert_eq!(raw, [255, 0, 0, 127, 127, 127]);
    }

    #[test]
    fn eps_has_a_bounding_box_and_no_page_device() {
        let rgba = [255u8; 4];
        let page = page_postscript(1, 1, &rgba, 10.0, 20.0, 1, PostScriptKind::Eps).unwrap();
        assert!(!String::from_utf8_lossy(&page).contains("setpagedevice"));
        let head = String::from_utf8(header(PostScriptKind::Eps, &[(10.0, 20.0)])).unwrap();
        assert!(head.starts_with("%!PS-Adobe-3.0 EPSF-3.0\n"));
        assert!(head.contains("%%BoundingBox: 0 0 10 20\n"));
    }

    #[test]
    fn a_raster_that_does_not_match_its_size_is_an_error() {
        assert!(page_postscript(2, 2, &[0; 4], 10.0, 10.0, 1, PostScriptKind::Ps).is_err());
        assert!(page_postscript(0, 1, &[], 10.0, 10.0, 1, PostScriptKind::Ps).is_err());
    }
}
