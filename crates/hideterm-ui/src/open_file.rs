//! Semantic history: opening the file a path in the terminal names, at the
//! line it names, in the editor the profile chooses.

use std::path::{Path, PathBuf};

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

/// The file `path` names, relative to `directory`, if it is there.
pub fn resolve(path: &str, directory: Option<&Path>) -> Option<PathBuf> {
    let path = match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            dirs::home_dir()?.join(rest.trim_start_matches(['/', '\\']))
        }
        _ => PathBuf::from(path),
    };
    let path = if path.is_absolute() {
        path
    } else {
        directory?.join(path)
    };
    path.exists().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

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
