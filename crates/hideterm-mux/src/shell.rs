//! Shell integration: scripts that make the shell report its prompts,
//! commands and directory (OSC 133 and OSC 7), and the tricks that load them
//! without the user editing their startup files.
//!
//! - zsh: `ZDOTDIR` points at a `.zshenv` of ours, which puts `ZDOTDIR` back,
//!   runs the user's `.zshenv` and loads the script.
//! - fish: a directory of ours is added to `XDG_DATA_DIRS`, so fish runs our
//!   `vendor_conf.d` file, which takes it back out and loads the script.
//! - bash: bash runs in POSIX mode with `ENV` set to the script, so it reads
//!   only that file; the script leaves POSIX mode and runs the usual startup
//!   files itself. Not with bash 3, such as the one macOS ships, which does
//!   not run the script this way.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};

use anyhow::{Context, Result};
use portable_pty::CommandBuilder;

/// The scripts, by their path in the integration directory.
const FILES: &[(&str, &str)] = &[
    (
        "hideterm.bash",
        include_str!("../../../shell-integration/hideterm.bash"),
    ),
    (
        "hideterm.zsh",
        include_str!("../../../shell-integration/hideterm.zsh"),
    ),
    (
        "hideterm.fish",
        include_str!("../../../shell-integration/hideterm.fish"),
    ),
    (
        "zsh/.zshenv",
        include_str!("../../../shell-integration/zsh/.zshenv"),
    ),
    (
        "fish/vendor_conf.d/hideterm-inject.fish",
        include_str!("../../../shell-integration/fish/vendor_conf.d/hideterm-inject.fish"),
    ),
];

/// Writes the scripts to `dir` (replacing older versions) and returns it.
pub fn install_shell_integration(dir: &Path) -> Result<PathBuf> {
    for (name, contents) in FILES {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }
        if fs::read_to_string(&path).ok().as_deref() != Some(*contents) {
            fs::write(&path, contents)
                .with_context(|| format!("failed to write {}", path.display()))?;
        }
    }
    Ok(dir.to_owned())
}

/// The shells we can load the integration into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shell {
    Bash,
    Zsh,
    Fish,
}

impl Shell {
    fn of(program: &str) -> Option<Self> {
        let name = Path::new(program).file_name()?.to_str()?;
        match name.trim_start_matches('-') {
            "bash" => Some(Self::Bash),
            "zsh" => Some(Self::Zsh),
            "fish" => Some(Self::Fish),
            _ => None,
        }
    }
}

#[cfg(unix)]
fn default_shell(default: &CommandBuilder) -> Option<String> {
    Some(default.get_shell())
}

#[cfg(not(unix))]
fn default_shell(_: &CommandBuilder) -> Option<String> {
    None
}

fn home(_: &CommandBuilder) -> Option<OsString> {
    std::env::var_os("HOME")
}

/// The major version of the bash at `program`, asked once per program.
pub fn bash_major_version(program: &str) -> Option<u32> {
    static VERSIONS: OnceLock<Mutex<HashMap<String, Option<u32>>>> = OnceLock::new();
    let versions = VERSIONS.get_or_init(Mutex::default);
    let mut versions = versions.lock().unwrap_or_else(|e| e.into_inner());
    *versions.entry(program.to_owned()).or_insert_with(|| {
        let output = Command::new(program)
            .args(["-c", "echo ${BASH_VERSINFO[0]}"])
            .output()
            .ok()?;
        String::from_utf8(output.stdout).ok()?.trim().parse().ok()
    })
}

/// The command to run instead of `argv` (the user's default shell when
/// `None`) so the shell loads the integration in `dir`, or `None` to leave
/// it alone: the program is not a shell we know, or bash with arguments we
/// cannot keep.
pub(crate) fn integrate(argv: Option<&[String]>, dir: &Path) -> Option<CommandBuilder> {
    let default = CommandBuilder::new_default_prog();
    let (program, args): (String, &[String]) = match argv {
        Some([program, args @ ..]) => (program.clone(), args),
        _ => (default_shell(&default)?, &[]),
    };
    let shell = Shell::of(&program)?;
    let argv_is_none = argv.is_none();
    let dir_value = dir.as_os_str().to_owned();
    // The default shell runs as a login shell, as terminals do.
    let login = argv.is_none() || args.iter().any(|arg| arg == "-l" || arg == "--login");

    let mut command = match shell {
        Shell::Bash => {
            // Only plain shells: other arguments may run a script or a
            // command, which POSIX mode could change.
            if args
                .iter()
                .any(|arg| arg != "-l" && arg != "--login" && arg != "-i")
            {
                return None;
            }
            if bash_major_version(&program).is_none_or(|major| major < 4) {
                return None;
            }
            let mut argv = vec![OsString::from(&program)];
            if login {
                argv.push("--login".into());
            }
            argv.push("--posix".into());
            let mut command = CommandBuilder::from_argv(argv);
            command.env("ENV", dir.join("hideterm.bash"));
            command.env("HIDETERM_BASH_INJECT", "1");
            // In POSIX mode bash keeps its history in ~/.sh_history.
            if std::env::var_os("HISTFILE").is_none()
                && let Some(home) = home(&default)
            {
                command.env("HISTFILE", Path::new(&home).join(".bash_history"));
                command.env("HIDETERM_BASH_HISTFILE", "1");
            }
            command
        }
        Shell::Zsh | Shell::Fish => {
            let mut argv = vec![OsString::from(&program)];
            if argv_is_none {
                argv.push("--login".into());
            }
            argv.extend(args.iter().map(OsString::from));
            let mut command = CommandBuilder::from_argv(argv);
            if shell == Shell::Zsh {
                if let Some(zdotdir) = std::env::var_os("ZDOTDIR") {
                    command.env("HIDETERM_ZDOTDIR", zdotdir);
                }
                command.env("ZDOTDIR", dir.join("zsh"));
            } else {
                let data_dirs = std::env::var_os("XDG_DATA_DIRS")
                    .filter(|dirs| !dirs.is_empty())
                    .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
                let mut value = dir_value.clone();
                value.push(":");
                value.push(data_dirs);
                command.env("XDG_DATA_DIRS", value);
            }
            command
        }
    };
    command.env("HIDETERM_SHELL_INTEGRATION", &dir_value);
    Some(command)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn argv(command: &CommandBuilder) -> Vec<String> {
        command
            .get_argv()
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn only_known_shells_are_changed() {
        let dir = Path::new("/integration");
        assert!(integrate(Some(&strings(&["vim"])), dir).is_none());
        assert!(integrate(Some(&strings(&["/usr/bin/python3", "-q"])), dir).is_none());
        // bash running a command or a script is left alone.
        assert!(integrate(Some(&strings(&["bash", "-c", "ls"])), dir).is_none());
        assert!(integrate(Some(&strings(&["bash", "script.sh"])), dir).is_none());
    }

    #[test]
    fn bash_reads_the_script_in_posix_mode() {
        let dir = Path::new("/integration");
        if bash_major_version("/bin/bash").is_none_or(|major| major < 4) {
            // macOS's bash 3 is left alone.
            assert!(integrate(Some(&strings(&["/bin/bash"])), dir).is_none());
            return;
        }
        let command = integrate(Some(&strings(&["/bin/bash", "-l"])), dir).unwrap();
        assert_eq!(argv(&command), ["/bin/bash", "--login", "--posix"]);
        assert_eq!(
            command.get_env("ENV").unwrap(),
            dir.join("hideterm.bash").as_os_str()
        );
        let command = integrate(Some(&strings(&["bash"])), dir).unwrap();
        assert_eq!(argv(&command), ["bash", "--posix"]);
    }

    #[test]
    fn zsh_and_fish_keep_their_arguments() {
        let dir = Path::new("/integration");
        let command = integrate(Some(&strings(&["zsh", "-o", "vi"])), dir).unwrap();
        assert_eq!(argv(&command), ["zsh", "-o", "vi"]);
        assert_eq!(
            command.get_env("ZDOTDIR").unwrap(),
            dir.join("zsh").as_os_str()
        );
        let command = integrate(Some(&strings(&["/usr/bin/fish"])), dir).unwrap();
        assert_eq!(argv(&command), ["/usr/bin/fish"]);
        let data_dirs = command.get_env("XDG_DATA_DIRS").unwrap().to_string_lossy();
        assert!(data_dirs.starts_with("/integration:"), "{data_dirs}");
    }
}
