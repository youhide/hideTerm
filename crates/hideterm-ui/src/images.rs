//! GPU-ready copies of the images panes show.

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use gpui::{RenderImage, Window};
use hideterm_core::Image;

/// The images a pane has drawn, by the terminal image's id, converted once
/// to what GPUI draws (BGRA).
#[derive(Default)]
pub struct ImageCache {
    entries: HashMap<u64, (Weak<Image>, Arc<RenderImage>)>,
}

impl ImageCache {
    /// The drawable copy of `image`, made the first time it is asked for.
    pub fn get(&mut self, image: &Arc<Image>) -> Arc<RenderImage> {
        self.entries
            .entry(image.id())
            .or_insert_with(|| (Arc::downgrade(image), Arc::new(to_render_image(image))))
            .1
            .clone()
    }

    /// Forgets the images no line shows any more, freeing their GPU memory.
    pub fn prune(&mut self, window: &mut Window) {
        let gone: Vec<u64> = self
            .entries
            .iter()
            .filter(|(_, (image, _))| image.strong_count() == 0)
            .map(|(&id, _)| id)
            .collect();
        for id in gone {
            if let Some((_, render)) = self.entries.remove(&id) {
                let _ = window.drop_image(render);
            }
        }
    }
}

fn to_render_image(image: &Image) -> RenderImage {
    let mut bgra = image.rgba().to_vec();
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let buffer = ::image::RgbaImage::from_raw(image.width(), image.height(), bgra)
        .expect("the terminal's images have the size they say");
    RenderImage::new(vec![::image::Frame::new(buffer)])
}
