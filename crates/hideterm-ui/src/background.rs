//! Background pictures: decoded once, shared by every pane showing them,
//! and placed in a pane as the config asks.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use anyhow::{Context as _, Result};
use gpui::{Bounds, Pixels, RenderImage, point, px, size};
use hideterm_config::ImageFit;

/// The longest side a picture is kept at: larger ones are scaled down, to
/// spare GPU memory and stay within every GPU's texture size.
const MAX_SIDE: u32 = 4096;

/// Decoded pictures by path, with the file's modification time when read.
type Cache = HashMap<PathBuf, (Option<SystemTime>, Arc<RenderImage>)>;
static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// The picture at `path`, if it was decoded and the file has not changed.
pub fn cached(path: &Path) -> Option<Arc<RenderImage>> {
    let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let (when, image) = cache.as_ref()?.get(path)?;
    (*when == modified(path)).then(|| image.clone())
}

/// Reads and decodes the picture at `path`. Slow: call it off the main
/// thread.
pub fn load(path: &Path) -> Result<Arc<RenderImage>> {
    let when = modified(path);
    let picture = ::image::ImageReader::open(path)
        .with_context(|| format!("cannot open {}", path.display()))?
        .with_guessed_format()?
        .decode()
        .with_context(|| format!("cannot read {} as a picture", path.display()))?;
    let picture = if picture.width().max(picture.height()) > MAX_SIDE {
        picture.resize(MAX_SIDE, MAX_SIDE, ::image::imageops::FilterType::Triangle)
    } else {
        picture
    };
    let mut bgra = picture.into_rgba8();
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let image = Arc::new(RenderImage::new(vec![::image::Frame::new(bgra)]));
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cache.get_or_insert_with(HashMap::new);
    // Only the pictures in use matter; old ones go.
    cache.retain(|_, (_, image)| Arc::strong_count(image) > 1);
    cache.insert(path.to_owned(), (when, image.clone()));
    Ok(image)
}

/// Where a picture `width` by `height` pixels goes in `area`, for `fit`.
/// The result can spill out of `area`; draw it clipped.
pub fn place(fit: ImageFit, width: f32, height: f32, area: Bounds<Pixels>) -> Bounds<Pixels> {
    let (area_w, area_h) = (f32::from(area.size.width), f32::from(area.size.height));
    if width <= 0. || height <= 0. || area_w <= 0. || area_h <= 0. {
        return area;
    }
    let (w, h) = match fit {
        ImageFit::Stretch => return area,
        ImageFit::Center => (width, height),
        ImageFit::Cover | ImageFit::Contain => {
            let scale_w = area_w / width;
            let scale_h = area_h / height;
            let scale = if fit == ImageFit::Cover {
                scale_w.max(scale_h)
            } else {
                scale_w.min(scale_h)
            };
            (width * scale, height * scale)
        }
    };
    Bounds {
        origin: point(
            area.origin.x + px((area_w - w) / 2.),
            area.origin.y + px((area_h - h) / 2.),
        ),
        size: size(px(w), px(h)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area() -> Bounds<Pixels> {
        Bounds {
            origin: point(px(10.), px(20.)),
            size: size(px(400.), px(200.)),
        }
    }

    #[test]
    fn pictures_cover_or_fit_the_pane_centered() {
        // A square picture in a wide pane.
        let cover = place(ImageFit::Cover, 100., 100., area());
        assert_eq!(cover.size, size(px(400.), px(400.)));
        assert_eq!(cover.origin, point(px(10.), px(-80.)));
        let contain = place(ImageFit::Contain, 100., 100., area());
        assert_eq!(contain.size, size(px(200.), px(200.)));
        assert_eq!(contain.origin, point(px(110.), px(20.)));
        assert_eq!(place(ImageFit::Stretch, 100., 100., area()), area());
        let center = place(ImageFit::Center, 100., 100., area());
        assert_eq!(center.origin, point(px(160.), px(70.)));
    }
}
