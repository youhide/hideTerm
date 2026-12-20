//! Sixel images: `DCS P1 ; P2 ; P3 q <data> ST`, DEC's format, which many
//! image tools still write.
//!
//! The data paints bands six pixels tall, left to right: each byte from `?`
//! to `~` is a column of six pixels (its value minus 63, low bit on top) in
//! the current color. `#` picks or defines a color, `!n` repeats the next
//! byte `n` times, `$` goes back to the start of the band, `-` to the next
//! band, and `"` gives the image's size.

use crate::image::{Image, MAX_SIDE};

/// What the decoder is reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    /// Sixels and single-byte commands.
    Data,
    /// `#` and its numbers.
    Color,
    /// `!` and its count.
    Repeat,
    /// `"` and its numbers.
    Raster,
}

pub(crate) struct SixelDecoder {
    palette: [[u8; 4]; 256],
    color: usize,
    x: usize,
    /// The top of the current band.
    y: usize,
    /// The painted extent.
    width: usize,
    height: usize,
    /// The size `"` asked for.
    declared: (usize, usize),
    /// RGBA, `stride` pixels a row; grows as the image does.
    pixels: Vec<[u8; 4]>,
    stride: usize,
    command: Command,
    params: Vec<u32>,
    repeat: usize,
}

impl SixelDecoder {
    pub fn new() -> Self {
        let mut palette = [[0, 0, 0, 255]; 256];
        for (slot, (r, g, b)) in palette.iter_mut().zip(VT340_COLORS) {
            *slot = [percent(r), percent(g), percent(b), 255];
        }
        Self {
            palette,
            color: 0,
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            declared: (0, 0),
            pixels: Vec::new(),
            stride: 0,
            command: Command::Data,
            params: Vec::new(),
            repeat: 1,
        }
    }

    pub fn put(&mut self, byte: u8) {
        if self.command != Command::Data {
            match byte {
                b'0'..=b'9' => {
                    let digit = u32::from(byte - b'0');
                    match self.params.last_mut() {
                        Some(value) => *value = value.saturating_mul(10).saturating_add(digit),
                        None => self.params.push(digit),
                    }
                    return;
                }
                b';' => {
                    if self.params.is_empty() {
                        self.params.push(0);
                    }
                    self.params.push(0);
                    return;
                }
                _ => self.end_command(),
            }
        }
        match byte {
            b'?'..=b'~' => {
                let bits = byte - b'?';
                let count = std::mem::replace(&mut self.repeat, 1);
                self.paint(bits, count);
            }
            b'#' => self.command = Command::Color,
            b'!' => self.command = Command::Repeat,
            b'"' => self.command = Command::Raster,
            b'$' => self.x = 0,
            b'-' => {
                self.x = 0;
                self.y += 6;
            }
            _ => {}
        }
    }

    /// Applies the `#`, `!` or `"` whose numbers were just read.
    fn end_command(&mut self) {
        let params = std::mem::take(&mut self.params);
        let param = |i: usize| params.get(i).copied().unwrap_or(0);
        match self.command {
            Command::Color => {
                let index = (param(0) as usize).min(255);
                self.color = index;
                if params.len() >= 5 {
                    let (x, y, z) = (param(2), param(3), param(4));
                    self.palette[index] = match param(1) {
                        1 => hls(x, y, z),
                        _ => [percent(x), percent(y), percent(z), 255],
                    };
                }
            }
            Command::Repeat => self.repeat = (param(0) as usize).clamp(1, MAX_SIDE as usize),
            Command::Raster => {
                let (width, height) = (param(2) as usize, param(3) as usize);
                self.declared = (width.min(MAX_SIDE as usize), height.min(MAX_SIDE as usize));
            }
            Command::Data => {}
        }
        self.command = Command::Data;
    }

    /// Paints `count` columns of the six pixels set in `bits`.
    fn paint(&mut self, bits: u8, count: usize) {
        let max = MAX_SIDE as usize;
        let end = (self.x + count).min(max);
        if bits != 0 && self.y < max {
            let bottom = (self.y + 6).min(max);
            self.grow(end, bottom);
            let color = self.palette[self.color];
            for dy in 0..bottom - self.y {
                if bits & (1 << dy) != 0 {
                    let start = (self.y + dy) * self.stride;
                    self.pixels[start + self.x..start + end].fill(color);
                }
            }
            // Down to the lowest pixel set.
            let lowest = 8 - bits.leading_zeros() as usize;
            self.height = self.height.max((self.y + lowest).min(max));
        }
        self.x = end;
        self.width = self.width.max(self.x);
    }

    /// Makes room for `width` by `height` pixels.
    fn grow(&mut self, width: usize, height: usize) {
        let rows = self.pixels.len().checked_div(self.stride).unwrap_or(0);
        if width > self.stride {
            let stride = width.max(self.stride * 2).min(MAX_SIDE as usize);
            let mut pixels = vec![[0; 4]; stride * rows];
            for y in 0..rows {
                pixels[y * stride..y * stride + self.stride]
                    .copy_from_slice(&self.pixels[y * self.stride..(y + 1) * self.stride]);
            }
            self.pixels = pixels;
            self.stride = stride;
        }
        if height > rows {
            let rows = height.max(rows * 2).min(MAX_SIDE as usize);
            self.pixels.resize(self.stride * rows, [0; 4]);
        }
    }

    /// The image, unpainted pixels left transparent.
    pub fn finish(mut self) -> Option<Image> {
        if self.command != Command::Data {
            self.end_command();
        }
        let width = self.width.max(self.declared.0);
        let height = self.height.max(self.declared.1);
        if width == 0 || height == 0 {
            return None;
        }
        self.grow(width, height);
        let mut rgba = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            for pixel in &self.pixels[y * self.stride..y * self.stride + width] {
                rgba.extend_from_slice(pixel);
            }
        }
        Image::from_rgba(width as u32, height as u32, rgba)
    }
}

/// 0..=100 to 0..=255.
fn percent(value: u32) -> u8 {
    (value.min(100) * 255 / 100) as u8
}

/// DEC's hue, lightness and saturation: hue 0 is blue, 120 red, 240 green.
fn hls(hue: u32, lightness: u32, saturation: u32) -> [u8; 4] {
    let h = ((hue + 240) % 360) as f32 / 360.;
    let l = lightness.min(100) as f32 / 100.;
    let s = saturation.min(100) as f32 / 100.;
    if s == 0. {
        let v = (l * 255.).round() as u8;
        return [v, v, v, 255];
    }
    let q = if l < 0.5 { l * (1. + s) } else { l + s - l * s };
    let p = 2. * l - q;
    let channel = |t: f32| {
        let t = t.rem_euclid(1.);
        let v = if t < 1. / 6. {
            p + (q - p) * 6. * t
        } else if t < 0.5 {
            q
        } else if t < 2. / 3. {
            p + (q - p) * (2. / 3. - t) * 6.
        } else {
            p
        };
        (v * 255.).round() as u8
    };
    [channel(h + 1. / 3.), channel(h), channel(h - 1. / 3.), 255]
}

/// The VT340's first 16 colors, in percent, which images may use without
/// defining them.
const VT340_COLORS: [(u32, u32, u32); 16] = [
    (0, 0, 0),
    (20, 20, 80),
    (80, 13, 13),
    (20, 80, 20),
    (80, 20, 80),
    (20, 80, 80),
    (80, 80, 20),
    (53, 53, 53),
    (26, 26, 26),
    (33, 33, 60),
    (60, 26, 26),
    (33, 60, 33),
    (60, 33, 60),
    (33, 60, 60),
    (60, 60, 33),
    (80, 80, 80),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(data: &str) -> Image {
        let mut decoder = SixelDecoder::new();
        for byte in data.bytes() {
            decoder.put(byte);
        }
        decoder.finish().expect("an image")
    }

    fn pixel(image: &Image, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * image.width() + x) * 4) as usize;
        image.rgba()[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn paints_bands_in_defined_colors() {
        // Red, 2 columns of the full six pixels, then a green band below.
        let image = decode("#1;2;100;0;0#1!2~-#2;2;0;100;0#2~");
        assert_eq!((image.width(), image.height()), (2, 12));
        assert_eq!(pixel(&image, 0, 0), [255, 0, 0, 255]);
        assert_eq!(pixel(&image, 1, 5), [255, 0, 0, 255]);
        assert_eq!(pixel(&image, 0, 6), [0, 255, 0, 255]);
        // Not painted: transparent.
        assert_eq!(pixel(&image, 1, 6), [0, 0, 0, 0]);
    }

    #[test]
    fn overlays_colors_in_one_band_and_takes_the_declared_size() {
        // Top pixel red, then back with `$` and the second pixel blue.
        let image = decode("\"1;1;4;3#1;2;100;0;0#1@$#2;2;0;0;100#2A");
        assert_eq!((image.width(), image.height()), (4, 3));
        assert_eq!(pixel(&image, 0, 0), [255, 0, 0, 255]);
        assert_eq!(pixel(&image, 0, 1), [0, 0, 255, 255]);
    }

    #[test]
    fn reads_hls_colors() {
        // DEC hue 120 is red.
        assert_eq!(hls(120, 50, 100), [255, 0, 0, 255]);
        assert_eq!(hls(0, 50, 100), [0, 0, 255, 255]);
        assert_eq!(hls(0, 100, 0), [255, 255, 255, 255]);
    }

    #[test]
    fn nothing_painted_is_no_image() {
        let decoder = SixelDecoder::new();
        assert!(decoder.finish().is_none());
    }
}
