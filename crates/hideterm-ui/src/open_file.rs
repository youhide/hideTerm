//! Semantic history: opening the file a path in the terminal names, at the
//! line it names, in the editor the profile chooses.

use std::path::{Path, PathBuf};

use hideterm_core::{leaves_this_computer, path_of_file_url};

use crate::settings_window::split_command;

/// How to open a file.
#[derive(Debug, PartialEq, Eq)]
pub enum Opener {
    /// With the app the system picks for it.
    System,
    /// By running this program, with these arguments.
    Program(Vec<String>),
    /// In a new tab running this command: for editors that live in a
    /// terminal.
    Tab(Vec<String>),
}

/// Editors that run in a terminal, so they open in a new tab.
const TERMINAL_EDITORS: &[&str] = &[
    "vim", "vi", "nvim", "nano", "micro", "hx", "helix", "kak", "mg", "joe", "ne",
];

/// Where a file opens in `editor`, as written in the config: a known
/// editor's name (with its own arguments, if any), or a command with
/// `{file}`, `{line}` and `{column}` in it. `$VAR` takes the editor from the
/// environment. None or empty means the system's choice.
pub fn opener(editor: Option<&str>, file: &Path, line: u32, column: u32) -> Opener {
    let editor = editor.map(str::trim).unwrap_or_default();
    let editor = match editor.strip_prefix('$') {
        Some(var) => std::env::var(var).unwrap_or_default(),
        None => editor.to_owned(),
    };
    let mut argv = split_command(&editor);
    if argv.is_empty() || file.is_dir() {
        return Opener::System;
    }
    let name = program_name(&argv[0]);
    let file = file.display().to_string();
    let fill = |arg: &str| {
        arg.replace("{file}", &file)
            .replace("{line}", &line.to_string())
            .replace("{column}", &column.to_string())
    };
    if argv.iter().any(|arg| arg.contains("{file}")) {
        argv = argv.iter().map(|arg| fill(arg)).collect();
    } else {
        let at = format!("{file}:{line}:{column}");
        let extra: Vec<String> = match name.as_str() {
            "code" | "code-insiders" | "codium" | "cursor" | "windsurf" => {
                vec!["--goto".into(), at]
            }
            "zed" | "subl" | "sublime_text" | "hx" | "helix" => vec![at],
            "idea" | "idea64" | "clion" | "pycharm" | "webstorm" | "goland" | "rustrover"
            | "phpstorm" | "rider" | "rubymine" => vec![
                "--line".into(),
                line.to_string(),
                "--column".into(),
                column.to_string(),
                file,
            ],
            "emacs" | "emacsclient" => vec![format!("+{line}:{column}"), file],
            "vim" | "vi" | "nvim" | "nano" | "micro" | "kak" | "mg" | "joe" | "ne" => {
                vec![format!("+{line}"), file]
            }
            _ => vec![file],
        };
        argv.extend(extra);
    }
    let in_terminal = TERMINAL_EDITORS.contains(&name.as_str())
        || (name == "emacs" && argv.iter().any(|arg| arg == "-nw"));
    if in_terminal {
        Opener::Tab(argv)
    } else {
        Opener::Program(argv)
    }
}

/// `/usr/bin/code` and `Code.exe` → `code`.
fn program_name(program: &str) -> String {
    let name = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(program);
    let name = name.strip_suffix(".exe").unwrap_or(name);
    name.to_lowercase()
}

/// What a URL in the terminal opens.
#[derive(Debug, PartialEq, Eq)]
pub enum Address {
    /// A page or an address to write to: opens at once.
    Web,
    /// A file on this computer, which is there.
    File(PathBuf),
    /// Another app, which the user is asked about first: a program can print
    /// any URL behind any text, and what the app does with it is unknown.
    App,
}

/// What `url` opens; `None` if nothing should.
pub fn address(url: &str) -> Option<Address> {
    let (scheme, rest) = url.split_once(':')?;
    // One letter is a Windows drive, not a scheme.
    let is_scheme = scheme.len() > 1
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !is_scheme || rest.is_empty() || url.contains(char::is_control) {
        return None;
    }
    match scheme.to_ascii_lowercase().as_str() {
        "http" | "https" | "ftp" | "mailto" => Some(Address::Web),
        "file" => {
            let path = PathBuf::from(path_of_file_url(url)?);
            path.exists().then_some(Address::File(path))
        }
        _ => Some(Address::App),
    }
}

/// Whether the system runs the file at `path`, or could, when asked to open
/// it: the user is asked first.
pub fn runs_when_opened(path: &Path) -> bool {
    let kinds: &[&str] = if cfg!(windows) {
        &[
            "appinstaller",
            "application",
            "appref-ms",
            "bat",
            "chm",
            "cmd",
            "com",
            "cpl",
            "diagcab",
            "exe",
            "gadget",
            "hta",
            "inf",
            "jar",
            "js",
            "jse",
            "library-ms",
            "lnk",
            "msc",
            "msi",
            "msix",
            "msp",
            "pif",
            "pl",
            "ps1",
            "py",
            "pyw",
            "rb",
            "reg",
            "scr",
            "search-ms",
            "searchconnector-ms",
            "settingcontent-ms",
            "url",
            "vbe",
            "vbs",
            "wsf",
            "wsh",
        ]
    } else if cfg!(target_os = "macos") {
        &[
            "action",
            "app",
            "applescript",
            "command",
            "fileloc",
            "inetloc",
            "jar",
            "mobileconfig",
            "mpkg",
            "pkg",
            "prefpane",
            "scpt",
            "scptd",
            "terminal",
            "tool",
            "workflow",
        ]
    } else {
        &["appimage", "desktop", "jar", "run", "sh"]
    };
    match path.extension() {
        Some(extension) => {
            let extension = extension.to_string_lossy().to_ascii_lowercase();
            // Windows drops dots and spaces at the end of a name.
            kinds.contains(&extension.trim_end_matches(['.', ' ']))
                || (cfg!(windows) && extension.is_empty())
        }
        None => is_program(path),
    }
}

/// Whether the file at `path` is marked to run and starts as programs do.
/// The mark alone says little: on some disks every file has it.
#[cfg(unix)]
fn is_program(path: &Path) -> bool {
    use std::io::Read as _;
    use std::os::unix::fs::PermissionsExt as _;

    let marked = path
        .metadata()
        .is_ok_and(|found| found.is_file() && found.permissions().mode() & 0o111 != 0);
    let mut start = [0; 4];
    marked
        && std::fs::File::open(path)
            .and_then(|mut file| file.read_exact(&mut start))
            .is_ok()
        && (start.starts_with(b"#!")
            || matches!(
                start,
                [0x7f, b'E', b'L', b'F']
                    | [0xcf | 0xce, 0xfa, 0xed, 0xfe]
                    | [0xca, 0xfe, 0xba, 0xbe]
            ))
}

#[cfg(not(unix))]
fn is_program(_: &Path) -> bool {
    false
}

/// The file `path` names, relative to `directory`, if it is there.
pub fn resolve(path: &str, directory: Option<&Path>) -> Option<PathBuf> {
    let path = match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            dirs::home_dir()?.join(rest.trim_start_matches(['/', '\\']))
        }
        _ => PathBuf::from(path),
    };
    // On Windows, `\\host\share` is absolute, and so is what `\x` leads to.
    let absolute = path.has_root();
    let path = if path.is_absolute() {
        path
    } else {
        directory?.join(path)
    };
    // Only a relative path may be on another computer, where the shell is.
    if absolute && leaves_this_computer(&path.to_string_lossy()) {
        return None;
    }
    path.exists().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_open_unasked() {
        for url in ["https://a.b/c?d", "HTTP://a.b", "mailto:me@x.y"] {
            assert_eq!(address(url), Some(Address::Web), "{url}");
        }
        for url in [
            "ssh://host",
            "vscode://file/a",
            "ms-msdt:/id x",
            "javascript:x",
        ] {
            assert_eq!(address(url), Some(Address::App), "{url}");
        }
        for url in [
            "calc.exe",
            r"C:\Windows\System32\calc.exe",
            "/usr/bin/true",
            "https:",
            "https://a\nb",
            "-a:b",
            "file:///not/there",
            "",
        ] {
            assert_eq!(address(url), None, "{url:?}");
        }
        let here = env!("CARGO_MANIFEST_DIR").replace('\\', "/");
        let url = format!(
            "file:///{}",
            here.trim_start_matches('/').replace(' ', "%20")
        );
        assert_eq!(address(&url), Some(Address::File(PathBuf::from(here))));
    }

    #[test]
    fn what_runs_is_told_from_what_only_opens() {
        for name in ["a.txt", "a.pdf", "a.png", "a.rs", "a.html", "folder"] {
            assert!(!runs_when_opened(Path::new(name)), "{name}");
        }
        let programs: &[&str] = if cfg!(windows) {
            &["a.exe", "a.BAT", "a.lnk", "a.js", "a.exe.", "a.exe "]
        } else if cfg!(target_os = "macos") {
            &["a.app", "a.command", "a.TERMINAL", "/bin/ls"]
        } else {
            &["a.desktop", "a.AppImage", "/bin/sh"]
        };
        for name in programs {
            assert!(runs_when_opened(Path::new(name)), "{name}");
        }
    }

    fn program(editor: &str) -> Opener {
        opener(Some(editor), Path::new("/src/main.rs"), 12, 5)
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn known_editors_open_at_the_line() {
        assert_eq!(
            program("code"),
            Opener::Program(args(&["code", "--goto", "/src/main.rs:12:5"]))
        );
        assert_eq!(
            program("/usr/local/bin/zed -n"),
            Opener::Program(args(&["/usr/local/bin/zed", "-n", "/src/main.rs:12:5"]))
        );
        assert_eq!(
            program("rustrover"),
            Opener::Program(args(&[
                "rustrover",
                "--line",
                "12",
                "--column",
                "5",
                "/src/main.rs"
            ]))
        );
        assert_eq!(
            program("unknown-app"),
            Opener::Program(args(&["unknown-app", "/src/main.rs"]))
        );
    }

    #[test]
    fn terminal_editors_open_in_a_tab() {
        assert_eq!(
            program("nvim"),
            Opener::Tab(args(&["nvim", "+12", "/src/main.rs"]))
        );
        assert_eq!(
            program("emacs -nw"),
            Opener::Tab(args(&["emacs", "-nw", "+12:5", "/src/main.rs"]))
        );
        assert_eq!(
            program("hx"),
            Opener::Tab(args(&["hx", "/src/main.rs:12:5"]))
        );
    }

    #[test]
    fn templates_say_where_things_go() {
        assert_eq!(
            program("my-editor --open \"{file}\" --at {line},{column}"),
            Opener::Program(args(&[
                "my-editor",
                "--open",
                "/src/main.rs",
                "--at",
                "12,5"
            ]))
        );
    }

    #[test]
    fn no_editor_means_the_systems_choice() {
        assert_eq!(opener(None, Path::new("/a.txt"), 1, 1), Opener::System);
        assert_eq!(
            opener(Some("  "), Path::new("/a.txt"), 1, 1),
            Opener::System
        );
    }

    #[test]
    fn paths_resolve_against_the_shells_directory() {
        let dir = std::env::temp_dir().join(format!("hideterm-open-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/lib.rs"), "").unwrap();
        assert_eq!(
            resolve("src/lib.rs", Some(&dir)),
            Some(dir.join("src/lib.rs"))
        );
        assert_eq!(resolve("src/nope.rs", Some(&dir)), None);
        assert_eq!(resolve("src/lib.rs", None), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
