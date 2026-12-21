//! What a tab shows: the program that runs in it, looked up every second,
//! that program's icon, and the tab's name from the `[tabs]` template.

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use gpui::{App, Entity, Global, WeakEntity};
use hideterm_mux::Processes;

use crate::icons::Icon;
use crate::terminal_view::TerminalView;

/// How often what runs in each pane is looked up, while hideTerm is in
/// front, and while it is not.
const LOOK_EVERY: Duration = Duration::from_secs(1);
const LOOK_EVERY_AWAY: Duration = Duration::from_secs(5);

/// Every terminal view, to look up what runs in it.
#[derive(Default)]
struct Tracked(Vec<WeakEntity<TerminalView>>);

impl Global for Tracked {}

/// Looks up what runs in `view` from now on.
pub fn track(view: &Entity<TerminalView>, cx: &mut App) {
    if !cx.has_global::<Tracked>() {
        cx.set_global(Tracked::default());
        start(cx);
    }
    cx.global_mut::<Tracked>().0.push(view.downgrade());
}

fn start(cx: &mut App) {
    #[cfg(target_os = "macos")]
    let list_children: Option<hideterm_mux::ListChildren> = Some(crate::macos::child_processes);
    #[cfg(not(target_os = "macos"))]
    let list_children = None;
    let processes = Arc::new(Mutex::new(Processes::new(list_children)));
    cx.spawn(async move |cx| {
        let mut last_look = std::time::Instant::now();
        loop {
            cx.background_executor().timer(LOOK_EVERY).await;
            let (views, pids) = cx.update(|cx| {
                // In the background, less often.
                if cx.active_window().is_none() && last_look.elapsed() < LOOK_EVERY_AWAY {
                    return (Vec::new(), Vec::new());
                }
                let tracked = &mut cx.global_mut::<Tracked>().0;
                tracked.retain(|view| view.upgrade().is_some());
                let tracked = tracked.clone();
                let mut views = Vec::new();
                let mut pids = Vec::new();
                for view in tracked {
                    let Some(entity) = view.upgrade() else {
                        continue;
                    };
                    if !entity.update(cx, |view, cx| view.needs_lookup(cx)) {
                        continue;
                    }
                    if let Some(pid) = entity.read(cx).process_id() {
                        views.push(view);
                        pids.push(pid);
                    }
                }
                (views, pids)
            });
            if pids.is_empty() {
                continue;
            }
            last_look = std::time::Instant::now();
            let processes = processes.clone();
            let found = cx
                .background_executor()
                .spawn(async move {
                    let mut processes = processes.lock().unwrap_or_else(|e| e.into_inner());
                    processes.refresh();
                    pids.into_iter()
                        .map(|pid| processes.running(pid))
                        .collect::<Vec<_>>()
                })
                .await;
            cx.update(|cx| {
                for (view, running) in views.into_iter().zip(found) {
                    let _ = view.update(cx, |view, cx| view.set_running(running, cx));
                }
            });
        }
    })
    .detach();
}

/// The icon of `program`, by what kind of program it is; the shell's at
/// the prompt.
pub fn program_icon(program: Option<&str>) -> Icon {
    let Some(program) = program else {
        return Icon::Terminal;
    };
    let name = program.to_ascii_lowercase();
    let name = name.as_str();
    let is = |names: &[&str]| names.contains(&name);
    if hideterm_mux::SHELLS.contains(&name) {
        Icon::Terminal
    } else if is(&[
        "vim", "nvim", "vi", "view", "emacs", "nano", "micro", "hx", "helix", "kak", "ne", "joe",
        "pico", "mg", "ed", "edit", "zed", "code",
    ]) {
        Icon::Editor
    } else if is(&[
        "ssh",
        "mosh",
        "mosh-client",
        "telnet",
        "et",
        "autossh",
        "sftp",
        "scp",
        "rsync",
        "ftp",
        "nc",
        "curl",
        "wget",
        "http",
        "xh",
    ]) {
        Icon::Remote
    } else if is(&[
        "git", "tig", "lazygit", "gitui", "gh", "glab", "jj", "hg", "svn",
    ]) {
        Icon::Git
    } else if is(&[
        "cargo",
        "rustc",
        "make",
        "gmake",
        "cmake",
        "ninja",
        "npm",
        "pnpm",
        "yarn",
        "go",
        "gradle",
        "gradlew",
        "mvn",
        "bazel",
        "swift",
        "xcodebuild",
        "dotnet",
        "msbuild",
        "gcc",
        "clang",
        "cc",
        "zig",
        "meson",
        "brew",
        "apt",
        "apt-get",
        "dnf",
        "yum",
        "pacman",
        "pip",
        "pip3",
        "uv",
        "poetry",
        "gem",
        "bundle",
        "composer",
        "mix",
        "just",
        "task",
        "winget",
        "choco",
        "scoop",
        "nix",
    ]) {
        Icon::Build
    } else if is(&[
        "python", "python3", "ipython", "node", "deno", "bun", "ruby", "irb", "perl", "php", "lua",
        "luajit", "ghci", "iex", "erl", "julia", "r", "scala", "clojure", "java", "jshell",
        "racket", "guile", "ocaml", "utop",
    ]) {
        Icon::Code
    } else if is(&[
        "top",
        "htop",
        "btop",
        "atop",
        "glances",
        "nvtop",
        "btm",
        "bottom",
        "gotop",
        "bpytop",
        "iotop",
        "nethogs",
        "bandwhich",
        "watch",
    ]) {
        Icon::Activity
    } else if is(&[
        "docker",
        "podman",
        "kubectl",
        "k9s",
        "lazydocker",
        "helm",
        "minikube",
        "kind",
        "nerdctl",
        "colima",
        "orb",
        "vagrant",
    ]) {
        Icon::Container
    } else if is(&[
        "psql",
        "mysql",
        "mariadb",
        "sqlite3",
        "sqlite",
        "redis-cli",
        "mongosh",
        "mongo",
        "pgcli",
        "mycli",
        "litecli",
        "duckdb",
        "usql",
        "clickhouse",
    ]) {
        Icon::Database
    } else if is(&["man", "less", "more", "most", "bat", "glow", "info", "tldr"]) {
        Icon::Book
    } else if is(&[
        "claude",
        "codex",
        "aider",
        "gemini",
        "goose",
        "opencode",
        "cursor-agent",
        "amp",
        "copilot",
        "ollama",
        "llm",
        "crush",
    ]) {
        Icon::Sparkle
    } else if is(&["tmux", "screen", "zellij", "byobu", "abduco", "dtach"]) {
        Icon::Multiplexer
    } else {
        Icon::Bolt
    }
}

/// What goes into a tab's name.
#[derive(Clone, Debug, Default)]
pub struct TitleParts {
    /// What the program set (OSC 0 or 2).
    pub title: String,
    /// What runs; `None` at the prompt.
    pub job: Option<String>,
    pub shell: Option<String>,
    pub directory: Option<PathBuf>,
    pub profile: String,
    /// The tab's place, from 1.
    pub number: usize,
}

static USER: LazyLock<Option<String>> = LazyLock::new(|| {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .ok()
        .filter(|user| !user.is_empty())
});

static HOST: LazyLock<Option<String>> = LazyLock::new(hideterm_mux::host_name);

/// The tab's name: `template` with its placeholders filled in, and those
/// with nothing to say left out along with the signs around them.
pub fn tab_name(template: &str, parts: &TitleParts) -> String {
    let directory = parts.directory.as_deref();
    let value = |name: &str| -> Option<String> {
        let text = match name {
            "title" => {
                if parts.title.trim().is_empty() {
                    let fallback = tab_name("{job} · {directory}", parts);
                    return Some(if fallback.is_empty() {
                        parts.profile.clone()
                    } else {
                        fallback
                    });
                }
                parts.title.clone()
            }
            "program" => parts.job.clone().or_else(|| parts.shell.clone())?,
            "job" => parts.job.clone()?,
            "shell" => parts.shell.clone()?,
            "directory" => folder_name(directory?),
            "path" => tilde(directory?),
            "profile" => parts.profile.clone(),
            "user" => USER.clone()?,
            "host" => HOST.clone()?,
            "number" => parts.number.to_string(),
            _ => return None,
        };
        Some(text)
    };
    fill(template, value)
}

/// A piece of a template, once filled.
enum Piece {
    Text(String),
    Value(String),
    /// A placeholder with nothing to say.
    Gap,
}

fn fill(template: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let mut pieces = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}').map(|close| open + close) else {
            break;
        };
        if open > 0 {
            pieces.push(Piece::Text(rest[..open].to_owned()));
        }
        let name = rest[open + 1..close].trim();
        let known = matches!(
            name,
            "title"
                | "program"
                | "job"
                | "shell"
                | "directory"
                | "path"
                | "profile"
                | "user"
                | "host"
                | "number"
        );
        pieces.push(match value(name) {
            Some(text) if !text.trim().is_empty() => Piece::Value(text),
            _ if known => Piece::Gap,
            // Not a placeholder: kept as typed.
            _ => Piece::Text(rest[open..=close].to_owned()),
        });
        rest = &rest[close + 1..];
    }
    if !rest.is_empty() {
        pieces.push(Piece::Text(rest.to_owned()));
    }

    // Each gap takes a separator with it: the one before it, or else the
    // one after; brackets around it go too.
    let signs = |text: &str| !text.chars().any(char::is_alphanumeric);
    for i in 0..pieces.len() {
        if !matches!(pieces[i], Piece::Gap) {
            continue;
        }
        let before = i.checked_sub(1);
        let after = (i + 1 < pieces.len()).then_some(i + 1);
        let text = |at: Option<usize>, pieces: &[Piece]| match at.map(|at| &pieces[at]) {
            Some(Piece::Text(text)) => Some(text.clone()),
            _ => None,
        };
        let (left, right) = (text(before, &pieces), text(after, &pieces));
        // `[{job}]`: the brackets go, the rest stays.
        if let (Some(left), Some(right)) = (&left, &right)
            && let (Some(open), Some(close)) = (left.chars().last(), right.chars().next())
            && matches!(
                (open, close),
                ('(', ')') | ('[', ']') | ('<', '>') | ('"', '"')
            )
        {
            pieces[i - 1] = Piece::Text(left[..left.len() - open.len_utf8()].to_owned());
            pieces[i + 1] = Piece::Text(right[close.len_utf8()..].to_owned());
            continue;
        }
        let first_value = !pieces[..i].iter().any(|p| matches!(p, Piece::Value(_)));
        match (left, right) {
            (Some(left), _) if signs(&left) && !first_value => {
                pieces[i - 1] = Piece::Text(String::new());
            }
            (_, Some(right)) if signs(&right) => {
                pieces[i + 1] = Piece::Text(String::new());
            }
            (Some(left), _) if signs(&left) => {
                pieces[i - 1] = Piece::Text(String::new());
            }
            _ => {}
        }
    }

    let mut out = String::new();
    for piece in &pieces {
        match piece {
            Piece::Text(text) | Piece::Value(text) => out.push_str(text),
            Piece::Gap => {}
        }
    }
    // Signs left dangling at either end, with no value next to them.
    let values: Vec<&String> = pieces
        .iter()
        .filter_map(|p| match p {
            Piece::Value(text) => Some(text),
            _ => None,
        })
        .collect();
    let out = out.trim();
    if values.is_empty() && signs(out) {
        return String::new();
    }
    out.to_owned()
}

/// A folder by its last name, or `~` for home.
fn folder_name(path: &Path) -> String {
    if dirs::home_dir().as_deref() == Some(path) {
        return "~".into();
    }
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// The path, with `~` for home.
fn tilde(path: &Path) -> String {
    match dirs::home_dir().and_then(|home| path.strip_prefix(home).ok().map(Path::to_owned)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        None => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts() -> TitleParts {
        TitleParts {
            title: String::new(),
            job: Some("cargo".into()),
            shell: Some("zsh".into()),
            directory: Some(PathBuf::from("/work/hideTerm")),
            profile: "Default".into(),
            number: 2,
        }
    }

    #[test]
    fn placeholders_are_filled() {
        assert_eq!(
            tab_name("{job} · {directory}", &parts()),
            "cargo · hideTerm"
        );
        assert_eq!(tab_name("{number}: {program}", &parts()), "2: cargo");
        assert_eq!(tab_name("{path}", &parts()), "/work/hideTerm");
        assert_eq!(tab_name("{profile} {nope}", &parts()), "Default {nope}");
    }

    #[test]
    fn empty_placeholders_take_their_signs_along() {
        let idle = TitleParts {
            job: None,
            ..parts()
        };
        assert_eq!(tab_name("{job} · {directory}", &idle), "hideTerm");
        assert_eq!(tab_name("{directory} — {job}", &idle), "hideTerm");
        assert_eq!(tab_name("[{job}] {directory}", &idle), "hideTerm");
        assert_eq!(tab_name("{program} · {directory}", &idle), "zsh · hideTerm");
        let nowhere = TitleParts {
            directory: None,
            ..parts()
        };
        assert_eq!(
            tab_name("{shell}@{directory}: {job}", &nowhere),
            "zsh: cargo"
        );
    }

    #[test]
    fn the_title_falls_back_to_what_runs_and_where() {
        assert_eq!(tab_name("{title}", &parts()), "cargo · hideTerm");
        let titled = TitleParts {
            title: "main.rs - NVIM".into(),
            ..parts()
        };
        assert_eq!(tab_name("{title}", &titled), "main.rs - NVIM");
        let bare = TitleParts {
            job: None,
            directory: None,
            ..parts()
        };
        assert_eq!(tab_name("{title}", &bare), "Default");
    }

    #[test]
    fn programs_get_the_icon_of_their_kind() {
        assert_eq!(program_icon(None), Icon::Terminal);
        assert_eq!(program_icon(Some("nvim")), Icon::Editor);
        assert_eq!(program_icon(Some("SSH")), Icon::Remote);
        assert_eq!(program_icon(Some("claude")), Icon::Sparkle);
        assert_eq!(program_icon(Some("pwsh")), Icon::Terminal);
        assert_eq!(program_icon(Some("my-script")), Icon::Bolt);
    }
}
