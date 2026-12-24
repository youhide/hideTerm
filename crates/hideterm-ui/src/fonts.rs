//! Fonts for a Linux machine that lacks the ones hideTerm is drawn with.
//!
//! GPUI panics when it finds neither the font it was asked for nor any of
//! those it falls back on, and gives no say in that list. A missing default
//! monospace font is quieter but no better: the terminal is drawn in a
//! proportional one. What is missing is lent from the binary: DejaVu, cut
//! down to Latin, arrows, lines and blocks (hideGit's
//! `scripts/subset-fonts.sh`). Other characters still come from the fonts
//! the machine has. macOS and Windows always have theirs.

use std::borrow::Cow;

/// What GPUI falls back on, under the names it looks for. Any one will do.
const INTERFACE: [&str; 10] = [
    "Lilex",
    "IBM Plex Sans",
    "Helvetica",
    "Segoe UI",
    "Ubuntu",
    "Adwaita Sans",
    "Cantarell",
    "Noto Sans",
    "DejaVu Sans",
    "Arial",
];
/// `hideterm_config::default_font_family` on Linux.
const MONOSPACE: &str = "DejaVu Sans Mono";

const SANS: [&[u8]; 2] = [
    include_bytes!("../../../assets/fonts/DejaVuSans.ttf"),
    include_bytes!("../../../assets/fonts/DejaVuSans-Bold.ttf"),
];
const MONO: [&[u8]; 2] = [
    include_bytes!("../../../assets/fonts/DejaVuSansMono.ttf"),
    include_bytes!("../../../assets/fonts/DejaVuSansMono-Bold.ttf"),
];

/// Lends what is missing. To be called before the first window, which
/// cannot open without.
#[cfg(target_os = "linux")]
pub fn lend(text: &gpui::TextSystem) {
    let fonts = missing(&text.all_font_names());
    if fonts.is_empty() {
        return;
    }
    log::info!("lending {} font files the system lacks", fonts.len());
    if let Err(error) = text.add_fonts(fonts) {
        log::error!("hideTerm's own fonts could not be read: {error:#}");
    }
}

fn missing(installed: &[String]) -> Vec<Cow<'static, [u8]>> {
    let has = |family: &str| installed.iter().any(|name| name == family);
    let sans = (!INTERFACE.into_iter().any(has)).then_some(SANS);
    let mono = (!has(MONOSPACE)).then_some(MONO);
    let files = sans.into_iter().chain(mono).flatten();
    files.map(Cow::Borrowed).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_machine_lacks_is_lent() {
        let lent = |installed: &[&str]| {
            let installed: Vec<_> = installed.iter().map(|name| (*name).to_owned()).collect();
            missing(&installed)
        };
        assert_eq!(lent(&[]).len(), 4);
        // GPUI does not look for this one.
        assert_eq!(lent(&["Open Sans"]).len(), 4);
        assert_eq!(lent(&["Cantarell"]), MONO.map(Cow::Borrowed));
        assert_eq!(lent(&[MONOSPACE]), SANS.map(Cow::Borrowed));
        assert!(lent(&["Noto Sans", MONOSPACE]).is_empty());
    }
}
