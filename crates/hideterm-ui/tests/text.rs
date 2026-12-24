//! The platform hideTerm is built with can draw text: it has a real text
//! system, which finds fonts and the default monospace one. macOS's needs a
//! feature of `gpui_platform`; without it every window is blank.

use gpui::font;

#[cfg(target_os = "linux")]
#[path = "../src/fonts.rs"]
#[allow(dead_code, unused_imports)]
mod fonts;

/// Set in the run that sees no font installed.
#[cfg(target_os = "linux")]
const BARE: &str = "HIDETERM_TEST_NO_FONTS";

fn main() {
    #[cfg(target_os = "linux")]
    if std::env::var_os(BARE).is_some() {
        return draws_without_fonts();
    }
    // Windows makes its text system only for a platform that can open
    // windows; elsewhere, a headless platform has the same one.
    let platform = gpui_platform::current_platform(!cfg!(target_os = "windows"));
    let text = platform.text_system();

    let names = text.all_font_names();
    assert!(
        !names.is_empty(),
        "the platform finds no font: it cannot draw text"
    );

    let family = hideterm_config::default_font_family();
    let id = text
        .font_id(&font(family))
        .unwrap_or_else(|error| panic!("the default font {family:?} is missing: {error:#}"));
    let glyph = text.glyph_for_char(id, 'm');
    assert!(glyph.is_some(), "{family:?} has no glyph for 'm'");
    println!("text: ok ({} fonts, {family} found)", names.len());

    #[cfg(target_os = "linux")]
    run_without_fonts();
}

/// Runs this again with fontconfig pointed at an empty folder.
#[cfg(target_os = "linux")]
fn run_without_fonts() {
    let dir = std::env::temp_dir().join(format!("hideterm-no-fonts-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("empty")).unwrap();
    let config = dir.join("fonts.conf");
    let folder = dir.join("empty");
    let text = format!(
        "<?xml version=\"1.0\"?>\n<fontconfig><dir>{}</dir></fontconfig>\n",
        folder.display()
    );
    std::fs::write(&config, text).unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .env("FONTCONFIG_FILE", &config)
        .env(BARE, "1")
        .status()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(status.success(), "no text on a machine without fonts");
}

/// GPUI panics here if hideTerm lends it nothing it can use.
#[cfg(target_os = "linux")]
fn draws_without_fonts() {
    let platform = gpui_platform::current_platform(true);
    let text = gpui::TextSystem::new(platform.text_system());
    assert_eq!(text.all_font_names(), Vec::<String>::new());
    fonts::lend(&text);
    text.resolve_font(&font(".SystemUIFont"));
    // Its own, not another in its place.
    let mono = font(hideterm_config::default_font_family());
    let id = text.resolve_font(&mono);
    assert_eq!(text.get_font_for_id(id), Some(mono));
    println!("text: ok without fonts");
}
