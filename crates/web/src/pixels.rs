//! Pictures the server draws (thumbnails, previews), read into pixels. The server says what each one is by its
//! content type (PNG, or JPEG), not by the address. In the browser its own decoder reads them, away from the
//! page's thread where it can (`net::browser_decode`); where it can't, and outside the browser, they are read here.

use crate::net::{self, Body};

/// A picture's pixels: RGBA, not premultiplied.
pub struct Pixels {
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
}

impl Pixels {
    pub fn texture(&self, ctx: &egui::Context, name: impl Into<String>) -> egui::TextureHandle {
        ctx.load_texture(name, egui::ColorImage::from_rgba_unmultiplied(self.size, &self.rgba), egui::TextureOptions::LINEAR)
    }
}

/// Asks for a picture: Ok(None) when the server has none (or it can't be read); Err with the status and the
/// server's words when it refused.
pub async fn fetch(url: &str) -> Result<Option<Pixels>, (u16, Vec<u8>)> {
    match net::fetch_typed("GET", url, Body::Empty).await {
        Ok((200, kind, bytes)) => Ok(read(bytes, &kind).await),
        Ok((status, _, bytes)) => Err((status, bytes)),
        Err(e) => Err((0, e.into_bytes())),
    }
}

/// The pixels of a picture of the kind `kind` (a content type).
pub async fn read(bytes: Vec<u8>, kind: &str) -> Option<Pixels> {
    #[cfg(target_arch = "wasm32")]
    if let Some((w, h, rgba)) = net::browser_decode(&bytes, kind).await {
        return Some(Pixels { size: [w, h], rgba });
    }
    read_here(&bytes, kind)
}

/// Read by Fileflop's own code: PNG, or JPEG outside the browser (the page itself is built without a JPEG
/// reader: the browser has one). Without a content type it is taken for a PNG, as all of them were.
pub fn read_here(bytes: &[u8], kind: &str) -> Option<Pixels> {
    let kind = kind.split(';').next().unwrap_or_default().trim();
    let format = image::ImageFormat::from_mime_type(kind).unwrap_or(image::ImageFormat::Png);
    let img = image::load_from_memory_with_format(bytes, format).ok()?.to_rgba8();
    Some(Pixels { size: [img.width() as usize, img.height() as usize], rgba: img.into_raw() })
}

#[cfg(test)]
mod tests {
    use super::read_here;

    fn made(format: image::ImageFormat) -> Vec<u8> {
        let img = image::RgbImage::from_fn(8, 6, |x, y| image::Rgb([(x * 30) as u8, (y * 40) as u8, 90]));
        let mut out = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut out), format).unwrap();
        out
    }

    #[test]
    fn pictures_are_read_by_what_the_server_says_they_are() {
        let png = made(image::ImageFormat::Png);
        let jpeg = made(image::ImageFormat::Jpeg);
        for (bytes, kind) in [(&png, "image/png"), (&png, ""), (&jpeg, "image/jpeg"), (&jpeg, "image/jpeg; charset=binary")] {
            let p = read_here(bytes, kind).unwrap_or_else(|| panic!("{kind}"));
            assert_eq!((p.size, p.rgba.len()), ([8, 6], 8 * 6 * 4), "{kind}");
        }
        // (A JPEG said to be a PNG isn't read as one.)
        assert!(read_here(&jpeg, "image/png").is_none());
        assert!(read_here(b"not a picture", "image/png").is_none());
    }
}
