//! Pictures of the app for the website and the README: the app follows a
//! scene, as if someone used it, and takes the picture of its own window as
//! macOS draws it, title bar and all. Only with the feature `pictures`;
//! `scripts/pictures.sh` writes the scenes and runs them.
//!
//! A scene is a file with a command per line:
//!
//! - `size 900 560`: resizes the terminal window.
//! - `type git status`: types the text. `run git status` presses Enter too.
//! - `key cmd-d`: presses keys, as `[keys]` in the settings writes them.
//! - `move 300 120`: moves the mouse there; `move 300 120 cmd` with a
//!   modifier held. `click` and `rightclick` press a button as well.
//! - `wait 500`: lets that many milliseconds pass.
//! - `settings`: opens the settings window, which gets what follows.
//! - `shot /tmp/tabs.png`: takes the picture.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use gpui::{
    AnyWindowHandle, App, AsyncApp, Keystroke, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, OperatingSystem, Pixels, PlatformInput, Point, Window, point, px,
    size,
};

use crate::keys::OpenSettings;
use crate::macos;
use crate::workspace::Workspace;

/// The scene to follow. Without it the app is as always.
const SCENE: &str = "HIDETERM_SCENE";
/// After each command, for the window to draw what it did.
const PAUSE: Duration = Duration::from_millis(60);
/// Between two characters typed.
const TYPING: Duration = Duration::from_millis(8);

/// Follows the scene, if there is one, and quits.
pub fn start(cx: &mut App) {
    let Some(path) = std::env::var_os(SCENE) else {
        return;
    };
    cx.spawn(async move |cx| {
        let done = match std::fs::read_to_string(&path) {
            Ok(scene) => follow(&scene, cx).await,
            Err(error) => Err(error.into()),
        };
        if let Err(error) = done {
            eprintln!("{}: {error:#}", Path::new(&path).display());
            std::process::exit(1);
        }
        cx.update(|cx| cx.quit());
    })
    .detach();
}

async fn follow(scene: &str, cx: &mut AsyncApp) -> Result<()> {
    let mut settings = false;
    for line in scene.lines().filter(|line| !line.is_empty()) {
        let (command, rest) = line.split_once(' ').unwrap_or((line, ""));
        come_forward(settings, cx).await?;
        let step = async {
            match command {
                "wait" => wait(Duration::from_millis(rest.parse()?), cx).await,
                "type" | "run" => {
                    for character in rest.chars() {
                        press(character_key(character), settings, cx)?;
                        wait(TYPING, cx).await;
                    }
                    if command == "run" {
                        press(keys("enter")?, settings, cx)?;
                    }
                }
                "key" => press(keys(rest)?, settings, cx)?,
                "settings" => {
                    settings = true;
                    cx.update(|cx| cx.dispatch_action(&OpenSettings));
                    wait(Duration::from_secs(1), cx).await;
                }
                "size" => {
                    let (at, _) = place(rest)?;
                    in_window(settings, cx, |window, _| window.resize(size(at.x, at.y)))?;
                }
                "move" | "click" | "rightclick" => mouse(command, rest, settings, cx)?,
                "shot" => {
                    let picture = in_window(settings, cx, |window, _| macos::picture_of(window))?
                        .context("macOS gave no picture of the window")?;
                    picture.save(rest)?;
                }
                _ => bail!("there is no such command"),
            }
            wait(PAUSE, cx).await;
            Ok(())
        };
        step.await.with_context(|| line.to_owned())?;
    }
    Ok(())
}

/// Brings the window to the front if another app's took its place: only
/// there it draws its cursor and buttons as in use.
async fn come_forward(settings: bool, cx: &mut AsyncApp) -> Result<()> {
    for _ in 0..50 {
        let active = in_window(settings, cx, |window, cx| {
            if !window.is_window_active() {
                cx.activate(true);
                window.activate_window();
            }
            window.is_window_active()
        });
        if active.is_ok_and(|active| active) {
            return Ok(());
        }
        wait(Duration::from_millis(100), cx).await;
    }
    bail!("the window does not come to the front")
}

async fn wait(time: Duration, cx: &AsyncApp) {
    cx.background_executor().timer(time).await;
}

/// `"300 120 cmd"` as a place in the window and what follows it.
fn place(text: &str) -> Result<(Point<Pixels>, Option<&str>)> {
    let mut words = text.split(' ');
    let mut number = || -> Result<Pixels> { Ok(px(words.next().context("where?")?.parse()?)) };
    let at = point(number()?, number()?);
    Ok((at, words.next()))
}

/// Runs `act` in the terminal window, or in the one with the settings.
fn in_window<T>(
    settings: bool,
    cx: &mut AsyncApp,
    act: impl FnOnce(&mut Window, &mut App) -> T,
) -> Result<T> {
    let find = |window: &AnyWindowHandle| window.downcast::<Workspace>().is_none() == settings;
    let window = cx.update(|cx| cx.windows().into_iter().find(find));
    let window = window.context("the window is not open")?;
    window.update(cx, |_, window, cx| act(window, cx))
}

fn keys(text: &str) -> Result<Keystroke> {
    Ok(Keystroke::parse_with_os(text, OperatingSystem::Mac)?)
}

fn character_key(character: char) -> Keystroke {
    Keystroke {
        modifiers: Modifiers {
            shift: character.is_uppercase(),
            ..Default::default()
        },
        key: match character {
            ' ' => "space".to_owned(),
            _ => character.to_lowercase().collect(),
        },
        key_char: Some(character.to_string()),
    }
}

fn press(keys: Keystroke, settings: bool, cx: &mut AsyncApp) -> Result<()> {
    in_window(settings, cx, |window, cx| {
        window.dispatch_keystroke(keys, cx);
    })
}

fn mouse(command: &str, rest: &str, settings: bool, cx: &mut AsyncApp) -> Result<()> {
    let (position, held) = place(rest)?;
    let modifiers = Modifiers {
        platform: held == Some("cmd"),
        shift: held == Some("shift"),
        ..Default::default()
    };
    let button = match command {
        "click" => Some(MouseButton::Left),
        "rightclick" => Some(MouseButton::Right),
        _ => None,
    };
    in_window(settings, cx, |window, cx| {
        let moved = MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers,
        };
        window.dispatch_event(PlatformInput::MouseMove(moved), cx);
        let Some(button) = button else {
            return;
        };
        let down = MouseDownEvent {
            button,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        };
        window.dispatch_event(PlatformInput::MouseDown(down), cx);
        let up = MouseUpEvent {
            button,
            position,
            modifiers,
            click_count: 1,
        };
        window.dispatch_event(PlatformInput::MouseUp(up), cx);
    })
}
