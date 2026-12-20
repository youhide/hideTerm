//! The platform hideTerm is built with can draw text: it has a real text
//! system, which finds fonts and the default monospace one. macOS's needs a
//! feature of `gpui_platform`; without it every window is blank.

use gpui::font;

fn main() {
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
}
