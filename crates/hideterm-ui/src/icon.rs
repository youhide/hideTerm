//! hideTerm's icon, for the windows that show one.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use image::RgbaImage;

/// The 256 px icon, as a PNG.
pub const PNG: &[u8] = include_bytes!("../../../assets/icons/hideterm.png");

/// The icon, decoded once. X11 shows it in title bars and task switchers;
/// the other systems take it from the application bundle or executable.
pub fn window_icon() -> Option<Arc<RgbaImage>> {
    static ICON: OnceLock<Option<Arc<RgbaImage>>> = OnceLock::new();
    ICON.get_or_init(|| {
        image::load_from_memory_with_format(PNG, image::ImageFormat::Png)
            .inspect_err(|error| log::warn!("could not decode the icon: {error}"))
            .ok()
            .map(|icon| Arc::new(icon.into_rgba8()))
    })
    .clone()
}

/// The icon as a file, for notifications on Linux and Windows, which take a
/// path. Written to hideTerm's data directory the first time it is asked
/// for.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn icon_file() -> Option<PathBuf> {
    static FILE: OnceLock<Option<PathBuf>> = OnceLock::new();
    FILE.get_or_init(|| {
        let path = dirs::data_local_dir()?
            .join("hideterm")
            .join("hideterm.png");
        if std::fs::read(&path).ok().as_deref() != Some(PNG) {
            std::fs::create_dir_all(path.parent()?)
                .and_then(|()| std::fs::write(&path, PNG))
                .inspect_err(|error| log::warn!("could not write the icon: {error}"))
                .ok()?;
        }
        Some(path)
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
