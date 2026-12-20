//! hideTerm's icon, for the windows that show one.

use std::sync::{Arc, OnceLock};

use image::RgbaImage;

/// The icon, decoded once. X11 shows it in title bars and task switchers;
/// the other systems take it from the application bundle or executable.
pub fn window_icon() -> Option<Arc<RgbaImage>> {
    static ICON: OnceLock<Option<Arc<RgbaImage>>> = OnceLock::new();
    ICON.get_or_init(|| {
        let bytes = include_bytes!("../../../assets/icons/hideterm.png");
        image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .inspect_err(|error| log::warn!("could not decode the icon: {error}"))
            .ok()
            .map(|icon| Arc::new(icon.into_rgba8()))
    })
    .clone()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_icon_decodes() {
        let icon = super::window_icon().expect("icon");
        assert_eq!(icon.dimensions(), (256, 256));
    }
}
