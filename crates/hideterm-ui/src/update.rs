//! Updates: hideTerm looks for a newer release on GitHub at start, every
//! hour and when the computer wakes, and offers to install it. Installing replaces the app in place; the
//! new version runs from the next start.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use gpui::{App, AsyncApp, BorrowAppContext, Global};
use semver::Version;
use serde::Deserialize;

use crate::app_state::AppState;

/// Where releases are published.
pub const RELEASES_PAGE: &str = "https://github.com/youhide/hideTerm/releases";
const LATEST_RELEASE: &str = "https://api.github.com/repos/youhide/hideTerm/releases/latest";
/// The first look waits for the app to settle; then one an hour, a single
/// request, well inside GitHub's 60 an hour.
const FIRST_CHECK: Duration = Duration::from_secs(10);
const CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);
/// After a wake, time for the network to come back.
const AFTER_WAKE: Duration = Duration::from_secs(30);
/// Releases are tens of megabytes; nothing should be much bigger.
const MAX_DOWNLOAD: u64 = 300 * 1024 * 1024;

/// A newer release, and the package for this system if it has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub page: String,
    pub package: Option<Package>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub url: String,
    /// Its checksum, as GitHub gives it: `sha256:<hex>`.
    pub digest: Option<String>,
}

/// Where updating stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Installing(Release),
    /// Installed: runs from the next start.
    Installed(Release),
    Failed(Release, String),
}

#[derive(Default)]
pub struct Updater {
    pub state: UpdateState,
    /// The version the user said not now to.
    pub dismissed: Option<Version>,
}

impl Global for Updater {}

pub fn current_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("the crate version is semver")
}

/// Starts looking for updates, if the settings allow.
pub fn init(cx: &mut App) {
    cx.set_global(Updater::default());
    // ureq's rustls needs a crypto provider. ring's builds everywhere with
    // no tools beyond Rust's; it lacks post-quantum key exchange, which
    // fetching public releases does not need.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    cx.spawn(async move |cx: &mut AsyncApp| {
        cx.background_executor().timer(FIRST_CHECK).await;
        loop {
            check_if_wanted(cx).await;
            cx.background_executor().timer(CHECK_INTERVAL).await;
        }
    })
    .detach();
    // A computer asleep through a release hears of it on waking, not up to
    // an hour later.
    cx.on_system_wake(|cx| {
        cx.spawn(async move |cx: &mut AsyncApp| {
            cx.background_executor().timer(AFTER_WAKE).await;
            check_if_wanted(cx).await;
        })
        .detach();
    })
    .detach();
}

/// Looks, unless the settings say not to.
async fn check_if_wanted(cx: &mut AsyncApp) {
    let wanted = cx.update(|cx| cx.global::<AppState>().config.updates.check);
    if wanted {
        check(false, cx).await;
    }
}

/// Looks now, as asked from the command palette or a menu: the answer
/// shows even when there is no update.
pub fn check_now(cx: &mut App) {
    cx.spawn(async move |cx: &mut AsyncApp| check(true, cx).await)
        .detach();
}

async fn check(asked: bool, cx: &mut AsyncApp) {
    let busy = cx.update(|cx| {
        let updater = cx.global::<Updater>();
        matches!(
            updater.state,
            UpdateState::Installing(_) | UpdateState::Installed(_)
        )
    });
    if busy {
        return;
    }
    if asked {
        set_state(UpdateState::Checking, cx);
    }
    let result = cx
        .background_executor()
        .spawn(async { latest_release() })
        .await;
    // A look of its own says nothing unless there is an update, and leaves
    // whatever the notice shows alone.
    let state = match result {
        Ok(Some(release)) => UpdateState::Available(release),
        Ok(None) if asked => UpdateState::UpToDate,
        Err(error) => {
            log::warn!("could not look for updates: {error:#}");
            if !asked {
                return;
            }
            let release = Release {
                version: current_version(),
                page: RELEASES_PAGE.to_owned(),
                package: None,
            };
            UpdateState::Failed(release, format!("{error:#}"))
        }
        Ok(None) => return,
    };
    cx.update(|cx| {
        cx.update_global::<Updater, _>(|updater, _| {
            if asked {
                updater.dismissed = None;
            }
            updater.state = state;
        });
        cx.refresh_windows();
    });
}

fn set_state(state: UpdateState, cx: &mut AsyncApp) {
    cx.update(|cx| {
        cx.update_global::<Updater, _>(|updater, _| updater.state = state);
        cx.refresh_windows();
    });
}

/// Downloads and installs `release`.
pub fn install(release: Release, cx: &mut App) {
    cx.update_global::<Updater, _>(|updater, _| {
        updater.state = UpdateState::Installing(release.clone());
    });
    cx.refresh_windows();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let package = release.package.clone();
        let version = release.version.clone();
        let result = cx
            .background_executor()
            .spawn(async move {
                let package = package.context("this release has no package for this system")?;
                download_and_install(&package, &version)
            })
            .await;
        let state = match result {
            Ok(()) => UpdateState::Installed(release),
            Err(error) => {
                log::error!("could not install the update: {error:#}");
                UpdateState::Failed(release, format!("{error:#}"))
            }
        };
        set_state(state, cx);
    })
    .detach();
}

/// Starts the installed version and quits this one.
pub fn restart(cx: &mut App) {
    // The shells stay with the session server, for the new version to show.
    crate::sessions::leave(cx);
    match relaunch() {
        Ok(()) => cx.quit(),
        Err(error) => log::error!("could not start the new version: {error:#}"),
    }
}

/// Whether this copy of hideTerm can replace itself: a macOS app bundle, or
/// an executable in a folder the user can write, outside the system's.
pub fn can_install_in_place() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    if cfg!(debug_assertions) {
        return false;
    }
    if cfg!(target_os = "macos") {
        return app_bundle(&exe).is_some();
    }
    // An AppImage runs from a read-only mount: the image itself is replaced.
    if let Some(image) = appimage() {
        return image.parent().is_some_and(writable);
    }
    let Some(dir) = exe.parent() else {
        return false;
    };
    let system = ["/usr/bin", "/usr/local/bin", "/bin", "/opt"];
    !system.iter().any(|prefix| dir.starts_with(prefix)) && writable(dir)
}

fn writable(dir: &Path) -> bool {
    let probe = dir.join(".hideterm-update-probe");
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// The AppImage this copy runs from, if it runs from one: its runtime names
/// it in `APPIMAGE`.
fn appimage() -> Option<PathBuf> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|path| path.is_file())
}

/// The `.app` an executable is in.
fn app_bundle(exe: &Path) -> Option<PathBuf> {
    exe.ancestors()
        .find(|path| path.extension().is_some_and(|ext| ext == "app"))
        .map(Path::to_path_buf)
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .https_only(true)
        .user_agent(format!("hideTerm/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// The latest release, if newer than this version.
fn latest_release() -> Result<Option<Release>> {
    let json = agent()
        .get(LATEST_RELEASE)
        .header("Accept", "application/vnd.github+json")
        .call()
        .context("asking GitHub for the latest release")?
        .body_mut()
        .read_to_string()?;
    newer_release(&json, &current_version())
}

/// Reads GitHub's answer: the release, if it is newer than `current`.
fn newer_release(json: &str, current: &Version) -> Result<Option<Release>> {
    let release: GithubRelease = serde_json::from_str(json).context("reading GitHub's answer")?;
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let version = Version::parse(release.tag_name.trim_start_matches('v'))
        .with_context(|| format!("the release tag {:?} is not a version", release.tag_name))?;
    if version <= *current {
        return Ok(None);
    }
    let package = release
        .assets
        .into_iter()
        .find(|asset| is_package_for_this_system(&asset.name))
        .map(|asset| Package {
            name: asset.name,
            url: asset.browser_download_url,
            digest: asset.digest,
        });
    Ok(Some(Release {
        version,
        page: release.html_url,
        package,
    }))
}

/// The package the release workflow makes for this system.
fn is_package_for_this_system(name: &str) -> bool {
    let arch = std::env::consts::ARCH;
    // It names the file the download is kept in: no folders.
    if name.contains(['/', '\\']) {
        return false;
    }
    if cfg!(target_os = "macos") {
        name.ends_with("-macos-universal.dmg")
    } else if cfg!(target_os = "windows") {
        name.ends_with(&format!("-windows-{arch}.zip"))
    } else if appimage().is_some() {
        name.ends_with(&format!("-{arch}.AppImage"))
    } else {
        name.ends_with(&format!("-linux-{arch}.tar.gz"))
    }
}

fn download_and_install(package: &Package, version: &Version) -> Result<()> {
    let dir = std::env::temp_dir().join(format!("hideterm-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // Of this user alone, and not there before: in a temporary directory
    // others write to, one of them could swap the download for their own.
    #[cfg_attr(windows, allow(unused_mut))]
    let mut private = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        private.mode(0o700);
    }
    private
        .create(&dir)
        .with_context(|| format!("creating {}", dir.display()))?;
    let result = (|| {
        let file = dir.join(&package.name);
        let bytes = agent()
            .get(&package.url)
            .call()
            .with_context(|| format!("downloading {}", package.name))?
            .body_mut()
            .with_config()
            .limit(MAX_DOWNLOAD)
            .read_to_vec()?;
        check_digest(&bytes, package.digest.as_deref())?;
        std::fs::write(&file, bytes)?;
        install_package(&file, &dir)?;
        record_installed_version(version);
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// Fails unless `bytes` are what GitHub says the release has.
fn check_digest(bytes: &[u8], digest: Option<&str>) -> Result<()> {
    use sha2::Digest as _;
    let expected = digest
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .context("GitHub gave no checksum for the download")?;
    let found: String = sha2::Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if !found.eq_ignore_ascii_case(expected) {
        bail!("the download does not match its checksum");
    }
    Ok(())
}

/// What the signature of a new macOS app must say: hideTerm, signed with the
/// owner's Developer ID, whoever put it in the release.
const MACOS_SIGNATURE: &str = "=identifier \"io.github.youhide.hideterm\" and anchor apple generic \
     and certificate 1[field.1.2.840.113635.100.6.2.6] exists \
     and certificate leaf[field.1.2.840.113635.100.6.1.13] exists \
     and certificate leaf[subject.OU] = \"637ZH9X5Q3\"";

fn check_signature(app: &Path) -> Result<()> {
    run(Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict", "-R", MACOS_SIGNATURE])
        .arg(app))
    .context("the new version is not signed by hideTerm's author")
}

/// Puts the new version where this one is.
fn install_package(file: &Path, dir: &Path) -> Result<()> {
    let exe = std::env::current_exe()?;
    if cfg!(target_os = "macos") {
        let bundle = app_bundle(&exe).context("hideTerm is not running from an app")?;
        let mount = dir.join("mount");
        run(Command::new("hdiutil")
            .args(["attach", "-nobrowse", "-readonly", "-mountpoint"])
            .arg(&mount)
            .arg(file))?;
        let copied = (|| {
            let new = bundle.with_extension("app.new");
            let _ = std::fs::remove_dir_all(&new);
            run(Command::new("ditto")
                .arg(mount.join("hideTerm.app"))
                .arg(&new))?;
            if let Err(error) = check_signature(&new) {
                let _ = std::fs::remove_dir_all(&new);
                return Err(error);
            }
            // Swap the bundles; the running app keeps its files open.
            let old = bundle.with_extension("app.old");
            let _ = std::fs::remove_dir_all(&old);
            std::fs::rename(&bundle, &old)?;
            if let Err(error) = std::fs::rename(&new, &bundle) {
                let _ = std::fs::rename(&old, &bundle);
                return Err(error.into());
            }
            let _ = std::fs::remove_dir_all(&old);
            Ok(())
        })();
        let _ = Command::new("hdiutil").arg("detach").arg(&mount).status();
        return copied;
    }

    if let Some(image) = appimage() {
        let name = image
            .file_name()
            .context("the AppImage has no file name")?
            .to_string_lossy()
            .into_owned();
        let new = image.with_file_name(format!("{name}.new"));
        std::fs::copy(file, &new)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755))?;
        }
        // The running image stays open under its old inode.
        if let Err(error) = std::fs::rename(&new, &image) {
            let _ = std::fs::remove_file(&new);
            return Err(error.into());
        }
        return Ok(());
    }

    let unpacked = dir.join("unpacked");
    std::fs::create_dir_all(&unpacked)?;
    if cfg!(target_os = "windows") {
        run(Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command"])
            .arg(format!(
                "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
                quoted(file),
                quoted(&unpacked)
            )))?;
    } else {
        run(Command::new("tar")
            .arg("-xzf")
            .arg(file)
            .arg("-C")
            .arg(&unpacked))?;
    }
    let name = if cfg!(target_os = "windows") {
        "hideterm.exe"
    } else {
        "hideterm"
    };
    let new = find_file(&unpacked, name).context("the package has no hideTerm in it")?;
    self_replace::self_replace(&new).context("replacing the executable")?;
    Ok(())
}

/// `path` as it goes between single quotes in PowerShell.
fn quoted(path: &Path) -> String {
    path.display().to_string().replace('\'', "''")
}

fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_file(&path, name) {
                return Some(found);
            }
        } else if path.file_name().is_some_and(|file| file == name) {
            return Some(path);
        }
    }
    None
}

/// The key the Windows installer records hideTerm under, for Settings →
/// Apps; its `AppId` in `assets/windows/hideterm.iss`.
const WINDOWS_UNINSTALL_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\{CA12B98E-CCC3-4D6F-B6C3-B1A2CD0146C2}_is1";

/// A copy the Windows installer put in place keeps the version Settings →
/// Apps shows in step with the one now installed.
fn record_installed_version(version: &Version) {
    if !cfg!(target_os = "windows") {
        return;
    }
    let installed = run(Command::new("reg").args(["query", WINDOWS_UNINSTALL_KEY])).is_ok();
    if !installed {
        return;
    }
    let version = version.to_string();
    if let Err(error) = run(Command::new("reg").args([
        "add",
        WINDOWS_UNINSTALL_KEY,
        "/v",
        "DisplayVersion",
        "/t",
        "REG_SZ",
        "/d",
        &version,
        "/f",
    ])) {
        log::warn!("could not record the installed version: {error:#}");
    }
}

fn run(command: &mut Command) -> Result<()> {
    // A console program started from a window would flash a console.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command
        .output()
        .with_context(|| format!("running {:?}", command.get_program()))?;
    if !output.status.success() {
        bail!(
            "{:?} failed: {}",
            command.get_program(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

fn relaunch() -> Result<()> {
    if let Some(image) = appimage() {
        Command::new(image).spawn()?;
        return Ok(());
    }
    let exe = std::env::current_exe()?;
    if cfg!(target_os = "macos")
        && let Some(bundle) = app_bundle(&exe)
    {
        Command::new("open").arg("-n").arg(bundle).spawn()?;
    } else {
        Command::new(exe).spawn()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(tag: &str, assets: &[&str]) -> String {
        let assets: Vec<String> = assets
            .iter()
            .map(|name| {
                format!(
                    r#"{{"name": "{name}", "browser_download_url": "https://example.com/{name}"}}"#
                )
            })
            .collect();
        format!(
            r#"{{"tag_name": "{tag}", "html_url": "https://example.com/{tag}", "assets": [{}]}}"#,
            assets.join(",")
        )
    }

    #[test]
    fn only_a_newer_release_counts() {
        let current = Version::parse("0.2.0").unwrap();
        assert_eq!(
            newer_release(&answer("v0.2.0", &[]), &current).unwrap(),
            None
        );
        assert_eq!(
            newer_release(&answer("v0.1.9", &[]), &current).unwrap(),
            None
        );
        let release = newer_release(&answer("v0.10.0", &[]), &current)
            .unwrap()
            .unwrap();
        assert_eq!(release.version, Version::parse("0.10.0").unwrap());
        assert_eq!(release.page, "https://example.com/v0.10.0");
        assert!(newer_release("not json", &current).is_err());
        assert!(newer_release(&answer("latest", &[]), &current).is_err());
    }

    #[test]
    fn only_the_release_itself_installs() {
        let abc = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(check_digest(b"abc", Some(abc)).is_ok());
        assert!(check_digest(b"abd", Some(abc)).is_err());
        assert!(check_digest(b"abc", None).is_err());
        assert!(check_digest(b"abc", Some("md5:900150983cd24fb0")).is_err());
        assert!(!is_package_for_this_system("../x-macos-universal.dmg"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn another_authors_app_does_not_install() {
        // Signed by Apple, and well: only not hideTerm.
        let app = Path::new("/System/Applications/Calculator.app");
        let error = format!("{:#}", check_signature(app).unwrap_err());
        // Refused for who signed it, not for a mistake in what is asked.
        assert!(error.contains("satisfy"), "{error}");
    }

    #[test]
    fn picks_this_systems_package() {
        let arch = std::env::consts::ARCH;
        let names = [
            "hideTerm-1.0.0-macos-universal.dmg".to_owned(),
            format!("hideterm-1.0.0-windows-{arch}.zip"),
            format!("hideterm-1.0.0-linux-{arch}.tar.gz"),
            "hideterm_1.0.0_amd64.deb".to_owned(),
            format!("hideTerm-1.0.0-windows-{arch}-setup.exe"),
            format!("hideTerm-1.0.0-{arch}.AppImage"),
            format!("hideterm-1.0.0-1.{arch}.rpm"),
            "SHA256SUMS".to_owned(),
        ];
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let current = Version::parse("0.1.0").unwrap();
        let release = newer_release(&answer("v1.0.0", &names), &current)
            .unwrap()
            .unwrap();
        let package = release.package.unwrap();
        let expected = if cfg!(target_os = "macos") {
            names[0]
        } else if cfg!(target_os = "windows") {
            names[1]
        } else {
            names[2]
        };
        assert_eq!(package.name, expected);
    }
}
