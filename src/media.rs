//! Bounded, static previews. Decoding only happens after an explicit user choice.
//! No HTML, scripts, external resources or system fonts are loaded.
use image::{ImageFormat, ImageReader, Limits};
use resvg::{tiny_skia, usvg};
use std::{
    io::{Cursor, Read},
    path::Path,
};

pub struct Preview {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub caption: String,
}
const MAX_FILE: u64 = 16 << 20;
const MAX_EDGE: u32 = 2048;
pub const SVG_BYTES: usize = 512 << 10;
fn raster(bytes: &[u8]) -> Result<Preview, String> {
    let format = image::guess_format(bytes).map_err(|_| "Unknown image format.")?;
    let kind = match format {
        ImageFormat::Png => "PNG",
        ImageFormat::Jpeg => "JPEG",
        ImageFormat::Gif => "GIF · First frame",
        ImageFormat::WebP => "WebP · First frame",
        _ => return Err("Unsupported image type.".into()),
    };
    let reader = || {
        let mut r = ImageReader::with_format(Cursor::new(bytes), format);
        let mut limits = Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(64 << 20);
        r.limits(limits);
        r
    };
    let (w, h) = reader()
        .into_dimensions()
        .map_err(|_| "Invalid or oversized image header.")?;
    if w == 0 || h == 0 || w as u64 * h as u64 > 12_000_000 {
        return Err("Preview supports up to 12 megapixels.".into());
    }
    let img = reader()
        .decode()
        .map_err(|_| "Image cannot be decoded within the preview limits.")?;
    let thumb = if w.max(h) > MAX_EDGE {
        img.thumbnail(MAX_EDGE, MAX_EDGE)
    } else {
        img
    };
    Ok(Preview {
        width: thumb.width(),
        height: thumb.height(),
        pixels: thumb.into_rgba8().into_raw(),
        caption: format!("{kind}   ·   {w} × {h} px   ·   {} bytes", bytes.len()),
    })
}

// A local waveform is useful even without a codec, speaker or external player.
// Inspect interleaved integer PCM, with one min/max envelope per display column.
fn waveform(bytes: &[u8]) -> Option<Preview> {
    let mut chunks = bytes.get(12..)?;
    let mut format = None;
    for _ in 0..128 {
        let tag = chunks.get(..4)?;
        let n = u32::from_le_bytes(chunks.get(4..8)?.try_into().ok()?) as usize;
        let payload = chunks.get(8..8usize.checked_add(n)?)?;
        if tag == b"fmt " {
            if payload.len() < 16 || payload[..2] != [1, 0] {
                return None;
            }
            let channels = u16::from_le_bytes([payload[2], payload[3]]) as usize;
            let rate = u32::from_le_bytes(payload[4..8].try_into().ok()?);
            let bits = u16::from_le_bytes([payload[14], payload[15]]);
            if !(1..=32).contains(&channels) || rate == 0 || !matches!(bits, 8 | 16 | 24 | 32) {
                return None;
            }
            format = Some((channels, rate, bits));
        } else if tag == b"data" {
            let (channels, rate, bits) = format?;
            let sample = bits as usize / 8;
            let stride = sample * channels;
            let frames = n / stride;
            if frames == 0 || !n.is_multiple_of(stride) {
                return None;
            }
            const WIDTH: usize = 960;
            const HEIGHT: usize = 256;
            let mut pixels = vec![0; WIDTH * HEIGHT * 4];
            for x in 0..WIDTH {
                let start = x * frames / WIDTH;
                let end = ((x + 1) * frames / WIDTH).max(start + 1);
                let mut low = 128;
                let mut high = 128;
                for value in payload[start * stride..end * stride].chunks_exact(sample) {
                    let msb = value[sample - 1];
                    let amplitude = if bits == 8 { msb } else { msb ^ 128 };
                    let y = 255 - amplitude as usize;
                    low = low.min(y);
                    high = high.max(y);
                }
                for y in low..=high {
                    let i = 4 * (y * WIDTH + x);
                    pixels[i..i + 4].copy_from_slice(&[40, 126, 233, 255]);
                }
            }
            return Some(Preview {
                pixels,
                width: WIDTH as u32,
                height: HEIGHT as u32,
                caption: format!(
                    "PCM WAV   ·   {:.2} s   ·   {rate} Hz   ·   {bits} bit   ·   {channels} ch",
                    frames as f64 / rate as f64
                ),
            });
        }
        chunks = chunks.get(8 + n + (n % 2)..)?;
    }
    None
}

#[test]
fn waveform_is_read_only_bounded_and_rejects_truncated_audio() {
    let mut file = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
    for value in [16u32, 0x00010001, 44100, 88200, 0x00100002] {
        file.extend(value.to_le_bytes());
    }
    file.extend(b"data");
    file.extend(4u32.to_le_bytes());
    file.extend([0, 128, 255, 127]);
    let p = waveform(&file).unwrap();
    assert!(p.caption.contains("44100 Hz"));
    assert_eq!(p.pixels[3 + 4 * 960 * 255], 255);
    for n in 0..file.len() {
        assert!(waveform(&file[..n]).is_none());
    }
    file[22] = 0;
    assert!(waveform(&file).is_none());
}

pub fn load(path: &Path) -> Result<Preview, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let info = file.metadata().map_err(|e| e.to_string())?;
    if !info.is_file() || info.len() > MAX_FILE {
        return Err("Choose a file up to 16 MiB or use an external viewer.".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 != info.len() {
        return Err("File changed. Reopen to preview.".into());
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE") {
        return waveform(&bytes)
            .ok_or_else(|| "Waveform preview requires integer PCM WAV audio.".into());
    }
    raster(&bytes)
}

fn static_only(text: &str) -> Result<(), String> {
    use quick_xml::events::Event;
    if text.len() > SVG_BYTES {
        return Err("Choose an SVG up to 512 KiB.".into());
    }
    let mut xml = quick_xml::Reader::from_str(text);
    let mut depth = 0;
    let mut elements = 0;
    loop {
        let event = xml.read_event().map_err(|_| "Invalid SVG markup.")?;
        match &event {
            Event::Start(tag) | Event::Empty(tag) => {
                if matches!(event, Event::Start(_)) {
                    depth += 1;
                }
                elements += 1;
                if depth > 48 || elements > 4096 {
                    return Err("SVG is too complex for static preview.".into());
                }
                if !matches!(
                    tag.local_name().as_ref(),
                    "svg"
                        | "g"
                        | "path"
                        | "rect"
                        | "circle"
                        | "ellipse"
                        | "polygon"
                        | "polyline"
                        | "line"
                        | "defs"
                        | "linearGradient"
                        | "radialGradient"
                        | "stop"
                        | "title"
                        | "desc"
                        | "clipPath"
                ) {
                    return Err("Static preview supports shapes and gradients. Text, effects, scripts and embedded assets are unavailable.".into());
                }
                for a in tag.attributes() {
                    let a = a.map_err(|_| "Invalid SVG attribute.")?;
                    let name = a.key.local_name();
                    if name.as_ref().starts_with("on") || name.as_ref() == "href" {
                        return Err("SVG links and events are unavailable in preview.".into());
                    }
                }
            }
            Event::End(_) => depth -= 1,
            Event::DocType(_) | Event::PI(_) => {
                return Err("SVG declarations with external content are unsupported.".into());
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(())
}

pub fn svg(text: &str) -> Result<Preview, String> {
    static_only(text)?;
    let options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(text, &options).map_err(|_| "Could not parse this SVG.")?;
    let size = tree.size();
    let scale = (MAX_EDGE as f32 / size.width().max(size.height())).min(2.);
    let width = (size.width() * scale).round().max(1.) as u32;
    let height = (size.height() * scale).round().max(1.) as u32;
    let mut pix = tiny_skia::Pixmap::new(width, height).ok_or("Unsupported SVG dimensions.")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pix.as_mut(),
    );
    let mut pixels = pix.take();
    for p in pixels.as_chunks_mut::<4>().0 {
        let alpha = p[3];
        if alpha != 0 && alpha != 255 {
            for c in &mut p[..3] {
                *c = ((*c as u16 * 255) / alpha as u16).min(255) as u8;
            }
        }
    }
    Ok(Preview {
        pixels,
        width,
        height,
        caption: format!(
            "SVG   ·   {} × {}   ·   Static snapshot",
            size.width(),
            size.height()
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn svg_keeps_shape_color_and_rejects_external_assets() {
        let p=svg(r##"<svg width="10" height="20" xmlns="http://www.w3.org/2000/svg"><rect width="10" height="20" fill="#ff0000"/></svg>"##).unwrap();
        assert_eq!((p.width, p.height), (20, 40));
        assert_eq!(&p.pixels[..4], &[255, 0, 0, 255]);
        for bad in [
            "<svg><image href='file:///secret'/></svg>",
            "<svg><script/></svg>",
            "<svg onload='run()'/>",
            "<!DOCTYPE svg><svg/>",
            "<svg><use/></svg>",
        ] {
            assert!(svg(bad).is_err());
        }
    }
    #[test]
    fn decodes_static_images_only_and_bounds_files() {
        for fmt in [
            ImageFormat::Png,
            ImageFormat::Jpeg,
            ImageFormat::Gif,
            ImageFormat::WebP,
        ] {
            let mut bytes = Cursor::new(Vec::new());
            image::DynamicImage::new_rgb8(17, 5)
                .write_to(&mut bytes, fmt)
                .unwrap();
            let p = raster(bytes.get_ref()).unwrap();
            assert_eq!((p.width, p.height, p.pixels.len()), (17, 5, 340));
        }
        assert!(raster(b"GIF89a\xff\xff\xff\xff").is_err());
        let file = tempfile::NamedTempFile::new().unwrap();
        file.as_file().set_len(MAX_FILE + 1).unwrap();
        assert!(load(file.path()).is_err());
    }
}
