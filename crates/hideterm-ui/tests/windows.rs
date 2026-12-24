//! The caption buttons on Windows, pressed with the pointer. The system acts
//! on them itself, so only a real window tells whether they work.

#![cfg(target_os = "windows")]

use std::process::Command;

/// It takes the pointer and the keyboard and writes hideTerm's settings, so
/// it is for a machine nobody is working at.
#[test]
fn caption_buttons_minimize_maximize_and_close() {
    if std::env::var_os("CI").is_none() {
        eprintln!("not run: it needs a machine of its own, and CI set");
        return;
    }
    // The shells end with the app, so no session server outlives the test.
    let dir = hideterm_config::config_dir().unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.toml"), "[sessions]\npersistent = false\n").unwrap();

    let mut app = Command::new(env!("CARGO_BIN_EXE_hideterm"))
        .spawn()
        .unwrap();
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/press-captions.ps1");
    let pressed = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy"])
        .args(["Bypass", "-File", script, "-Id", &app.id().to_string()])
        .output()
        .unwrap();
    // It has closed by now if all is well.
    let _ = app.kill();
    let _ = app.wait();
    let said = String::from_utf8_lossy(&pressed.stdout);
    let wrong = String::from_utf8_lossy(&pressed.stderr);
    assert!(pressed.status.success(), "{said}\n{wrong}");
}
