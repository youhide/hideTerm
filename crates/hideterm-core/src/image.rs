//! Images programs show in the terminal, and iTerm2's way of sending them
//! (OSC 1337 `File=`). Sixel and kitty's protocol have modules of their own.
//!
//! An image is placed over a block of cells. Each line of the block keeps a
//! [`ImageSlice`]: which image, from which column, and which of its rows of
//! cells the line shows. Slices travel with their lines, so images scroll,
//! go into the scrollback and get erased like text does.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine;

/// The most pixels an image may have, about a 8K screen's worth. Programs
/// can send anything; this keeps one from taking all memory.
pub(crate) const MAX_PIXELS: u64 = 40_000_000;

/// The longest side an image may have, in pixels. Larger ones are scaled
/// down, which also keeps them within what a GPU texture holds.
pub(crate) const MAX_SIDE: u32 = 8192;

/// The largest image file a program may send, in bytes.
pub(crate) const MAX_FILE: usize = 128 << 20;

/// A decoded image, as RGBA pixels.
#[derive(Debug)]
pub struct Image {
    id: u64,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Image {
    /// An image from RGBA pixels, `width * height * 4` bytes. None if the
    /// sizes do not match or it is too large.
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let pixels = u64::from(width) * u64::from(height);
        if width == 0 || height == 0 || pixels > MAX_PIXELS || rgba.len() as u64 != pixels * 4 {
            return None;
        }
        let image = image::RgbaImage::from_raw(width, height, rgba)?;
        Some(Self::from_buffer(fit_within(image)))
    }

    /// Decodes a PNG, JPEG, GIF (its first frame), BMP or WebP file.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .ok()?;
        let (width, height) = reader.into_dimensions().ok()?;
        if u64::from(width) * u64::from(height) > MAX_PIXELS {
            return None;
        }
        let decoded = image::load_from_memory(bytes).ok()?;
        Some(Self::from_buffer(fit_within(decoded.into_rgba8())))
    }

    fn from_buffer(image: image::RgbaImage) -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            width: image.width(),
            height: image.height(),
            rgba: image.into_raw(),
        }
    }

    /// Different for every image made, for front ends to cache by.
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Its pixels, four bytes each (red, green, blue, alpha), row by row.
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }
}

/// Scales `image` down if a side is longer than [`MAX_SIDE`].
fn fit_within(image: image::RgbaImage) -> image::RgbaImage {
    let (width, height) = image.dimensions();
    if width <= MAX_SIDE && height <= MAX_SIDE {
        return image;
    }
    let scale = f64::from(MAX_SIDE) / f64::from(width.max(height));
    let to = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
    image::imageops::resize(
        &image,
        to(width),
        to(height),
        image::imageops::FilterType::Triangle,
    )
}

/// The part of an image one line shows.
#[derive(Clone, Debug)]
pub struct ImageSlice {
    pub image: Arc<Image>,
    /// The column the image starts at.
    pub col: usize,
    /// Which of the image's rows of cells this line shows; 0 is its top.
    pub row: usize,
    /// The size the image is drawn at, in cells. Fractions of a cell are
    /// left empty.
    pub width: f32,
    pub height: f32,
    /// Kitty's image and placement ids, to delete it by.
    pub(crate) kitty: Option<(u32, u32)>,
}

impl ImageSlice {
    /// How many columns it covers.
    pub fn columns(&self) -> usize {
        (self.width.ceil() as usize).max(1)
    }
}

/// Where the cursor goes after an image is placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CursorAfter {
    /// After the image's last column, on its last line (iTerm2, kitty).
    Right,
    /// To the start column of the line below the image (sixel).
    NextLine,
    /// Back where it was (kitty's `C=1`).
    Stay,
}

/// The size of a cell in pixels, and of the screen in cells: what image
/// sizes are worked out from.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Geometry {
    pub cell_width: f32,
    pub cell_height: f32,
    pub cols: usize,
    pub rows: usize,
}

impl Geometry {
    /// The size, in cells, of an image `width` by `height` pixels drawn at
    /// its own size, scaled down to fit the screen's width.
    pub fn native(&self, width: u32, height: u32) -> (f32, f32) {
        self.fit_width(width as f32, height as f32)
    }

    /// Pixels to cells, shrinking to the screen's width.
    fn fit_width(&self, width: f32, height: f32) -> (f32, f32) {
        let max = self.cols as f32 * self.cell_width;
        let scale = if width > max { max / width } else { 1. };
        (
            width * scale / self.cell_width,
            height * scale / self.cell_height,
        )
    }
}

/// An iTerm2 `File=` request: its arguments and contents.
#[derive(Debug, Default)]
pub(crate) struct ItermFile {
    inline: bool,
    width: Option<String>,
    height: Option<String>,
    preserve_aspect_ratio: bool,
    data: Vec<u8>,
}

impl ItermFile {
    /// Reads `key=value;key=value` arguments.
    pub fn parse_args(args: &str) -> Self {
        let mut file = Self {
            preserve_aspect_ratio: true,
            ..Self::default()
        };
        for arg in args.split(';') {
            let Some((key, value)) = arg.split_once('=') else {
                continue;
            };
            match key {
                "inline" => file.inline = value == "1",
                "width" => file.width = Some(value.to_owned()),
                "height" => file.height = Some(value.to_owned()),
                "preserveAspectRatio" => file.preserve_aspect_ratio = value != "0",
                _ => {}
            }
        }
        file
    }

    /// Adds base64 contents. False if they do not decode, or are too much.
    pub fn push_base64(&mut self, text: &[u8]) -> bool {
        let text: Vec<u8> = text
            .iter()
            .copied()
            .filter(|b| !b.is_ascii_whitespace())
            .collect();
        match base64::engine::general_purpose::STANDARD.decode(text) {
            Ok(bytes) if self.data.len() + bytes.len() <= MAX_FILE => {
                self.data.extend(bytes);
                true
            }
            _ => false,
        }
    }

    /// The image to show and its size in cells, if it is one to show:
    /// files sent without `inline=1` are downloads, which hideTerm does not
    /// take.
    pub fn into_image(self, geometry: &Geometry) -> Option<(Image, f32, f32)> {
        if !self.inline {
            return None;
        }
        let image = Image::decode(&self.data)?;
        let (width, height) = iterm_size(
            self.width.as_deref(),
            self.height.as_deref(),
            self.preserve_aspect_ratio,
            (image.width as f32, image.height as f32),
            geometry,
        );
        Some((image, width, height))
    }
}

/// iTerm2's sizing: `width` and `height` are `N` cells, `Npx` pixels, `N%`
/// of the screen or `auto`.
fn iterm_size(
    width: Option<&str>,
    height: Option<&str>,
    preserve: bool,
    natural: (f32, f32),
    geometry: &Geometry,
) -> (f32, f32) {
    let in_pixels = |spec: Option<&str>, cell: f32, cells: usize| -> Option<f32> {
        let spec = spec?.trim();
        let pixels = if let Some(px) = spec.strip_suffix("px") {
            px.parse::<f32>().ok()?
        } else if let Some(percent) = spec.strip_suffix('%') {
            percent.parse::<f32>().ok()? / 100. * cells as f32 * cell
        } else if spec == "auto" {
            return None;
        } else {
            spec.parse::<f32>().ok()? * cell
        };
        (pixels > 0.).then_some(pixels)
    };
    let w = in_pixels(width, geometry.cell_width, geometry.cols);
    let h = in_pixels(height, geometry.cell_height, geometry.rows);
    let (nw, nh) = natural;
    let (w, h) = match (w, h) {
        (None, None) => (nw, nh),
        (Some(w), None) => (w, if preserve { nh * w / nw } else { nh }),
        (None, Some(h)) => (if preserve { nw * h / nh } else { nw }, h),
        (Some(w), Some(h)) if preserve => {
            let scale = (w / nw).min(h / nh);
            (nw * scale, nh * scale)
        }
        (Some(w), Some(h)) => (w, h),
    };
    geometry.fit_width(w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GEOMETRY: Geometry = Geometry {
        cell_width: 10.,
        cell_height: 20.,
        cols: 80,
        rows: 24,
    };

    #[test]
    fn sizes_follow_iterm2s_rules() {
        let size = |w, h, preserve| iterm_size(w, h, preserve, (200., 100.), &GEOMETRY);
        assert_eq!(size(None, None, true), (20., 5.));
        assert_eq!(size(Some("10"), None, true), (10., 2.5));
        assert_eq!(size(None, Some("100px"), true), (20., 5.));
        assert_eq!(size(Some("50%"), None, true), (40., 10.));
        assert_eq!(size(Some("10"), Some("10"), true), (10., 2.5));
        assert_eq!(size(Some("10"), Some("10"), false), (10., 10.));
        // Wider than the screen: scaled down to fit.
        assert_eq!(size(Some("1600px"), None, true), (80., 20.));
    }

    #[test]
    fn huge_images_are_refused_and_wide_ones_scaled_down() {
        assert!(Image::from_rgba(10_000, 10_000, vec![0; 400_000_000]).is_none());
        let image = Image::from_rgba(MAX_SIDE * 2, 2, vec![255; MAX_SIDE as usize * 16]).unwrap();
        assert_eq!((image.width(), image.height()), (MAX_SIDE, 1));
        assert!(Image::from_rgba(2, 2, vec![0; 3]).is_none());
    }
}
