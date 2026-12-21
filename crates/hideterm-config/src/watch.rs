//! Reloading the configuration when its files change.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Context, Result};
use notify::{RecursiveMode, Watcher};

use crate::{CONFIG_FILE, Config, THEMES_DIR};

/// Editors save in several steps (write a temporary file, rename it...):
/// wait this long after the last change before reloading.
const SETTLE: Duration = Duration::from_millis(150);

/// Keeps watching while it lives.
pub struct ConfigWatcher {
    _watcher: notify::RecommendedWatcher,
}

/// Calls `on_change` with the reloaded configuration (or why it could not be
/// read) whenever `config.toml` or a theme file in `dir` changes. Creates
/// `dir` if needed, so the file can be created later and still be noticed.
///
/// The directory is watched rather than the file: editors often replace the
/// file instead of writing to it, which ends a watch on the file itself.
pub fn watch(
    dir: &Path,
    on_change: impl Fn(Result<Config>) + Send + 'static,
) -> Result<ConfigWatcher> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let (tx, rx) = mpsc::channel::<notify::Result<notify::Event>>();
    let mut watcher = notify::recommended_watcher(tx).context("watching the config directory")?;
    watcher
        .watch(dir, RecursiveMode::Recursive)
        .with_context(|| format!("watching {}", dir.display()))?;
    let watched = Watched::new(dir);
    // A config.toml linked from elsewhere (dotfiles) changes where it
    // points, so watch that folder too.
    if let Some(target) = &watched.linked_config
        && let Some(parent) = target.parent()
        && !parent.starts_with(&watched.real_dir)
    {
        watcher
            .watch(parent, RecursiveMode::NonRecursive)
            .with_context(|| format!("watching {}", parent.display()))?;
    }

    let dir = dir.to_owned();
    std::thread::Builder::new()
        .name("config-watcher".into())
        .spawn(move || {
            // Ends when the watcher, and with it the sender, is dropped.
            while let Ok(event) = rx.recv() {
                if !watched.is_relevant(&event) {
                    continue;
                }
                while rx.recv_timeout(SETTLE).is_ok() {}
                on_change(Config::load(&dir));
            }
        })
        .context("starting the config watcher")?;
    Ok(ConfigWatcher { _watcher: watcher })
}

/// The paths whose changes reload the configuration. Events can name the
/// config directory as given or, through symlinks, as it really is (macOS
/// reports real paths), so both are kept.
struct Watched {
    dirs: Vec<PathBuf>,
    real_dir: PathBuf,
    linked_config: Option<PathBuf>,
}

impl Watched {
    fn new(dir: &Path) -> Self {
        let real_dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_owned());
        let config = dir.join(CONFIG_FILE);
        let linked_config = std::fs::symlink_metadata(&config)
            .is_ok_and(|meta| meta.file_type().is_symlink())
            .then(|| std::fs::canonicalize(&config).ok())
            .flatten();
        let mut dirs = vec![dir.to_owned()];
        if real_dir != dir {
            dirs.push(real_dir.clone());
        }
        Self {
            dirs,
            real_dir,
            linked_config,
        }
    }

    fn is_relevant(&self, event: &notify::Result<notify::Event>) -> bool {
        let Ok(event) = event else {
            return false;
        };
        if event.kind.is_access() {
            return false;
        }
        event.paths.iter().any(|path: &PathBuf| {
            self.linked_config.as_ref() == Some(path)
                || self.dirs.iter().any(|dir| {
                    path == &dir.join(CONFIG_FILE)
                        || (path.starts_with(dir.join(THEMES_DIR))
                            && matches!(
                                path.extension().and_then(|ext| ext.to_str()),
                                Some("toml" | "itermcolors")
                            ))
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Waits for a reload that `wanted` accepts. A system can report one
    /// write more than once, so an earlier reload may come first.
    fn reload_until<T: std::fmt::Debug>(rx: &mpsc::Receiver<T>, wanted: impl Fn(&T) -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut seen = Vec::new();
        while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
            match rx.recv_timeout(left) {
                Ok(reload) if wanted(&reload) => return,
                Ok(reload) => seen.push(reload),
                Err(_) => break,
            }
        }
        panic!("the reload never came; saw {seen:?}");
    }

    #[test]
    fn reloads_when_the_file_changes() {
        let dir = std::env::temp_dir().join(format!("hideterm-watch-test-{}", std::process::id()));
        let (tx, rx) = mpsc::channel();
        let _watcher = watch(&dir, move |config| {
            let _ = tx.send(config.map(|c| c.settings().font.size));
        })
        .unwrap();

        std::fs::write(dir.join(CONFIG_FILE), "font.size = 20").unwrap();
        reload_until(&rx, |size| size.as_ref().is_ok_and(|size| *size == 20.));

        std::fs::write(dir.join(CONFIG_FILE), "font.size = \"big\"").unwrap();
        reload_until(&rx, Result::is_err);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Dotfiles link the config, as a folder or as the file itself; edits
    /// made where the link points still reload it.
    #[cfg(unix)]
    #[test]
    fn reloads_through_symlinks() {
        let root = std::env::temp_dir().join(format!("hideterm-link-test-{}", std::process::id()));
        let dotfiles = root.join("dotfiles");
        std::fs::create_dir_all(&dotfiles).unwrap();
        std::fs::write(dotfiles.join(CONFIG_FILE), "font.size = 11").unwrap();

        let linked_dir = root.join("linked-dir");
        std::os::unix::fs::symlink(&dotfiles, &linked_dir).unwrap();
        let file_dir = root.join("file-link");
        std::fs::create_dir_all(&file_dir).unwrap();
        std::os::unix::fs::symlink(dotfiles.join(CONFIG_FILE), file_dir.join(CONFIG_FILE)).unwrap();

        for dir in [&linked_dir, &file_dir] {
            let (tx, rx) = mpsc::channel();
            let _watcher = watch(dir, move |config| {
                let _ = tx.send(config.map(|c| c.settings().font.size));
            })
            .unwrap();
            let size = 20. + rx.try_iter().count() as f32;
            std::fs::write(dotfiles.join(CONFIG_FILE), format!("font.size = {size}")).unwrap();
            reload_until(&rx, |reloaded| {
                reloaded.as_ref().is_ok_and(|reloaded| *reloaded == size)
            });
        }

        std::fs::remove_dir_all(&root).unwrap();
    }
}
