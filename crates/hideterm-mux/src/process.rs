//! What runs in a pane: the program in front of its shell, found from the
//! system's process list, the same way on every system.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// What runs in a pane.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Running {
    /// The pane's shell, as named on the system: `zsh`, `pwsh`.
    pub shell: Option<String>,
    /// The program the shell runs now, `None` at the prompt.
    pub program: Option<String>,
    /// The directory the program, or else the shell, is in.
    pub directory: Option<PathBuf>,
}

/// Shells, by name. Anything else in a shell's place (a profile that runs
/// `htop`, a shell that ran `exec vim`) is what runs.
pub const SHELLS: &[&str] = &[
    "zsh",
    "bash",
    "fish",
    "sh",
    "dash",
    "ksh",
    "mksh",
    "tcsh",
    "csh",
    "nu",
    "pwsh",
    "powershell",
    "cmd",
    "elvish",
    "xonsh",
    "ion",
    "osh",
    "yash",
];

/// Programs that run another one: the one they run is shown instead.
const LAUNCHERS: &[&str] = &[
    "login",
    "sudo",
    "doas",
    "env",
    "time",
    "nohup",
    "nice",
    "caffeinate",
    "exec",
    "command",
];

/// Interpreters running a script: the script's name is shown instead, as
/// the user typed it (`claude`, not `node`).
const INTERPRETERS: &[&str] = &[
    "node", "bun", "deno", "python", "python3", "ruby", "perl", "php",
];

/// A process started by another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Child {
    pub pid: u32,
    /// When it started, in any unit that grows with time.
    pub start: u64,
    /// Its name, maybe cut short (16 characters on macOS, 15 on Linux).
    pub name: String,
}

/// Lists the processes `pid` started. On macOS, hideTerm's own code does
/// it with the system's `proc_listchildpids`.
pub type ListChildren = fn(u32) -> Vec<Child>;

/// The system's processes, kept between looks so each look is cheap.
pub struct Processes {
    /// Paths, arguments and directories of the few processes shown.
    system: Option<System>,
    list_children: Option<ListChildren>,
    /// On Windows, each process's children, from one look at them all,
    /// which costs little there.
    #[cfg_attr(not(windows), allow(dead_code))]
    children: HashMap<u32, Vec<Child>>,
}

impl Default for Processes {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Processes {
    /// `list_children` lists a process's children; `None` reads them from
    /// `/proc` on Linux, and from the list of all processes on Windows.
    pub fn new(list_children: Option<ListChildren>) -> Self {
        Self {
            system: System::new().ok(),
            list_children,
            children: HashMap::new(),
        }
    }

    /// Reads what changed since the last look. Call once before looking
    /// at several panes.
    pub fn refresh(&mut self) {
        #[cfg(windows)]
        if self.list_children.is_none()
            && let Some(system) = &mut self.system
        {
            system.refresh_processes_specifics(
                ProcessesToUpdate::All,
                true,
                ProcessRefreshKind::nothing(),
            );
            self.children.clear();
            for (pid, process) in system.processes() {
                if let Some(parent) = process.parent() {
                    self.children
                        .entry(parent.as_u32())
                        .or_default()
                        .push(Child {
                            pid: pid.as_u32(),
                            start: process.start_time(),
                            name: process.name().to_string_lossy().into_owned(),
                        });
                }
            }
        }
    }

    fn children_of(&self, pid: u32) -> Vec<Child> {
        if let Some(list) = self.list_children {
            return list(pid);
        }
        #[cfg(windows)]
        return self.children.get(&pid).cloned().unwrap_or_default();
        #[cfg(not(windows))]
        proc_children(pid)
    }

    /// What runs under process `pid`, a pane's process.
    pub fn running(&mut self, pid: u32) -> Running {
        // The pane's own process may be `login`, which starts the shell.
        let own_name = self.system.as_mut().and_then(|system| {
            let pid = Pid::from_u32(pid);
            system.refresh_processes_specifics(
                ProcessesToUpdate::Some(&[pid]),
                true,
                ProcessRefreshKind::nothing(),
            );
            Some(system.process(pid)?.name().to_string_lossy().into_owned())
        });
        // The newest child: the job started last.
        let newest = |pid: u32| {
            self.children_of(pid)
                .into_iter()
                .max_by_key(|child| (child.start, child.pid))
        };
        let past_launchers = |mut pid: u32, mut name: Option<String>| {
            while let Some(current) = &name
                && LAUNCHERS.contains(&bare(current).as_str())
                && let Some(next) = newest(pid)
            {
                pid = next.pid;
                name = Some(next.name);
            }
            pid
        };
        let shell = past_launchers(pid, own_name);
        let program = newest(shell).map(|job| past_launchers(job.pid, Some(job.name)));

        let Some(system) = &mut self.system else {
            return Running::default();
        };
        // The few processes shown are read in full: a program that
        // replaced the shell (`exec`) has the shell's pid, and a new path.
        let shown: Vec<Pid> = [Some(shell), program]
            .into_iter()
            .flatten()
            .map(Pid::from_u32)
            .collect();
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&shown),
            true,
            ProcessRefreshKind::nothing()
                .with_exe(UpdateKind::Always)
                .with_cmd(UpdateKind::Always)
                .with_cwd(UpdateKind::Always),
        );
        let name = |pid: u32| {
            system.process(Pid::from_u32(pid)).map(|process| {
                let name = program_name(process.name(), process.exe());
                if INTERPRETERS.contains(&name.as_str()) {
                    script_name(process.cmd()).unwrap_or(name)
                } else {
                    name
                }
            })
        };
        let place = program.unwrap_or(shell);
        let directory = system
            .process(Pid::from_u32(place))
            .and_then(|p| p.cwd())
            .map(Path::to_path_buf);
        let shell = name(shell);
        let program = program.and_then(name).or_else(|| {
            shell
                .clone()
                .filter(|shell| !SHELLS.contains(&shell.to_ascii_lowercase().as_str()))
        });
        Running {
            shell,
            program,
            directory,
        }
    }
}

/// A name as compared with the lists above: no path, `.exe` or dash.
fn bare(name: &str) -> String {
    program_name(OsStr::new(name), None)
}

/// The children of `pid`, from `/proc` (Linux).
#[cfg(not(windows))]
fn proc_children(pid: u32) -> Vec<Child> {
    // Each thread lists the children it started.
    let Ok(threads) = std::fs::read_dir(format!("/proc/{pid}/task")) else {
        return Vec::new();
    };
    let mut pids: Vec<u32> = threads
        .flatten()
        .filter_map(|thread| std::fs::read_to_string(thread.path().join("children")).ok())
        .flat_map(|list| {
            list.split_whitespace()
                .filter_map(|child| child.parse::<u32>().ok())
                .collect::<Vec<_>>()
        })
        .collect();
    pids.sort_unstable();
    pids.dedup();
    pids.into_iter()
        .filter_map(|child| {
            let stat = std::fs::read_to_string(format!("/proc/{child}/stat")).ok()?;
            let (name, start) = parse_stat(&stat)?;
            Some(Child {
                pid: child,
                start,
                name,
            })
        })
        .collect()
}

/// A process's name and start time from its `/proc/<pid>/stat`. The name
/// is in parentheses and may hold spaces and parentheses itself.
#[cfg(not(windows))]
fn parse_stat(stat: &str) -> Option<(String, u64)> {
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    let name = stat.get(open + 1..close)?.to_owned();
    // After the name: state, ppid, ... starttime is the 20th field.
    let start = stat
        .get(close + 1..)?
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()?;
    Some((name, start))
}

/// This machine's name, without its domain: `studio`, not
/// `studio.local`.
pub fn host_name() -> Option<String> {
    let name = System::host_name().ok()?;
    let short = name.split('.').next().unwrap_or(&name);
    (!short.is_empty()).then(|| short.to_owned())
}

/// A program's name without its path or `.exe`, as people say it.
fn program_name(name: &OsStr, exe: Option<&Path>) -> String {
    let name = exe
        .and_then(Path::file_name)
        .unwrap_or(name)
        .to_string_lossy();
    // Windows names end in `.exe`, or `.EXE`.
    let name = match name.len().checked_sub(4) {
        Some(cut)
            if name
                .get(cut..)
                .is_some_and(|end| end.eq_ignore_ascii_case(".exe")) =>
        {
            &name[..cut]
        }
        _ => &name,
    };
    // A login shell's name starts with a dash.
    name.trim_start_matches('-').to_owned()
}

/// The script an interpreter runs: the first argument that is not an
/// option, by its file name (`/usr/local/bin/claude` is `claude`).
fn script_name(cmd: &[std::ffi::OsString]) -> Option<String> {
    let script = cmd.iter().skip(1).find(|arg| {
        let arg = arg.to_string_lossy();
        !arg.starts_with('-')
    })?;
    let script = Path::new(script).file_stem()?.to_string_lossy();
    // `python -m http.server`, `node index.js`: the interpreter says more.
    (!matches!(
        &*script,
        "index" | "main" | "__main__" | "app" | "server" | "cli"
    ))
    .then(|| script.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn names_are_bare() {
        assert_eq!(program_name(OsStr::new("-zsh"), None), "zsh");
        assert_eq!(program_name(OsStr::new("nvim.exe"), None), "nvim");
        assert_eq!(program_name(OsStr::new("PING.EXE"), None), "PING");
        assert_eq!(
            program_name(OsStr::new("vim"), Some(Path::new("/usr/bin/vim"))),
            "vim"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn stat_lines_give_name_and_start() {
        let stat =
            "4242 (tmux: server) S 1 4242 4242 0 -1 4194560 1 0 0 0 0 0 0 0 20 0 1 0 98765 1 2";
        assert_eq!(parse_stat(stat), Some(("tmux: server".into(), 98765)));
    }

    #[test]
    fn scripts_are_named_by_their_file() {
        let cmd = |args: &[&str]| args.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(
            script_name(&cmd(&["node", "--no-warnings", "/usr/local/bin/claude"])),
            Some("claude".into())
        );
        assert_eq!(script_name(&cmd(&["node", "index.js"])), None);
        assert_eq!(script_name(&cmd(&["python3"])), None);
    }

    /// macOS lists children with hideTerm's own code, tested there.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn finds_what_a_shell_runs() {
        // A shell of its own: other tests start shells of theirs at once.
        let mut shell = if cfg!(windows) {
            std::process::Command::new("cmd")
                .args(["/C", "ping -n 6 127.0.0.1 > NUL"])
                .spawn()
                .unwrap()
        } else {
            std::process::Command::new("sh")
                .args(["-c", "sleep 6; :"])
                .spawn()
                .unwrap()
        };
        let mut processes = Processes::new(None);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let running = loop {
            processes.refresh();
            let running = processes.running(shell.id());
            if running.program.is_some() || std::time::Instant::now() > deadline {
                break running;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        shell.kill().unwrap();
        let _ = shell.wait();
        // `sh` is `dash` on Debian and Ubuntu.
        let (shells, program) = if cfg!(windows) {
            (&["cmd"][..], "ping")
        } else {
            (&["sh", "dash", "bash"][..], "sleep")
        };
        let lower = |name: Option<String>| name.map(|name| name.to_lowercase());
        let found = lower(running.shell).unwrap_or_default();
        assert!(shells.contains(&found.as_str()), "{found}");
        assert_eq!(lower(running.program).as_deref(), Some(program));
        assert!(running.directory.is_some());
    }
}
