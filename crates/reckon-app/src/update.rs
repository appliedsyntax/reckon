//! Checking for a new version of Reckon, and installing it.
//!
//! Once a day (and from Settings › Updates › Check Now) Reckon asks GitHub
//! for the latest release. Only that request is made: nothing about the
//! user or their sheets is sent. Downloads use the system `curl`, as the
//! exchange rates do, so no HTTP or TLS library is needed.
//!
//! Installing:
//!
//! * macOS: the new disk image is downloaded and its Reckon.app copied
//!   next to the running one. A small shell script waits for Reckon to
//!   quit, swaps the two and opens the new one.
//! * Windows: the new installer runs silently (`/SILENT /RELAUNCH=1`) and
//!   starts Reckon again when it is done. Windows asks for permission first
//!   when Reckon is installed for all users.
//! * Linux, and copies that cannot update themselves (a development build,
//!   the Windows zip, an app macOS runs from a read-only place): the
//!   release page opens in the browser instead.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use gpui::{App, Global};
use reckon_core::json::{self, Json};

use crate::conf;

const LATEST_API: &str = "https://api.github.com/repos/appliedsyntax/reckon/releases/latest";
pub const RELEASES_URL: &str = "https://github.com/appliedsyntax/reckon/releases/latest";

/// How often the automatic check runs.
const CHECK_EVERY_SECS: u64 = 24 * 60 * 60;
/// How often the app looks at whether a check is due, and how long after
/// start-up the first look is (so the check never slows start-up).
const LOOK_EVERY: Duration = Duration::from_secs(60 * 60);
const FIRST_LOOK: Duration = Duration::from_secs(5);

/// A release newer than the running app.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    /// The release's page on GitHub (notes and every download).
    pub page: String,
    /// This platform's download, if the release has one.
    pub download: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    /// Not checked yet in this session.
    #[default]
    Idle,
    Checking,
    /// The last check found nothing newer.
    Latest,
    Available(Release),
    /// Downloading and preparing the new version.
    Installing(Release),
    Failed(String),
}

/// The update state shared by every window.
#[derive(Default)]
pub struct Updates {
    pub state: State,
}

impl Global for Updates {}

pub fn state(cx: &App) -> State {
    cx.try_global::<Updates>()
        .map(|u| u.state.clone())
        .unwrap_or_default()
}

fn set_state(state: State, cx: &mut App) {
    crate::trace(&format!("update: {state:?}"));
    cx.set_global(Updates { state });
}

/// Whether the daily check is on (it is unless turned off in Settings).
pub fn automatic() -> bool {
    conf::get("check_updates").as_deref() != Some("off")
}

pub fn set_automatic(on: bool, cx: &mut App) {
    conf::set(&[("check_updates", if on { "on" } else { "off" }.into())]);
    if on && due() {
        check(true, cx);
    }
}

/// Whether this copy of Reckon can install an update by itself.
pub fn can_install() -> bool {
    installer_target().is_ok()
}

/// Starts the daily check. Call once, when the app starts.
pub fn start(cx: &mut App) {
    set_state(State::Idle, cx);
    cx.spawn(async |cx| {
        let mut wait = FIRST_LOOK;
        loop {
            cx.background_executor().timer(wait).await;
            wait = LOOK_EVERY;
            let go = cx
                .update(|cx| {
                    let busy = matches!(
                        state(cx),
                        State::Checking | State::Installing(_) | State::Available(_)
                    );
                    automatic() && !busy && due()
                })
                .unwrap_or(false);
            if go && cx.update(|cx| check(true, cx)).is_err() {
                return;
            }
        }
    })
    .detach();
}

fn now() -> u64 {
    reckon_core::time::unix_now() as u64
}

/// Whether a day has passed since the last check.
fn due() -> bool {
    let last = conf::get("update_checked").and_then(|v| v.parse::<u64>().ok());
    last.is_none_or(|t| now().saturating_sub(t) >= CHECK_EVERY_SECS || t > now())
}

/// Asks GitHub for the latest release. `quiet` (the automatic check) shows
/// no error when it fails: the next one tries again.
pub fn check(quiet: bool, cx: &mut App) {
    if matches!(state(cx), State::Checking | State::Installing(_)) {
        return;
    }
    let before = state(cx);
    set_state(State::Checking, cx);
    cx.spawn(async move |cx| {
        let found = cx
            .background_executor()
            .spawn(async { fetch(LATEST_API, 1 << 20).and_then(|j| newer_release(&j, &current())) })
            .await;
        cx.update(|cx| {
            let state = match found {
                Ok(Some(r)) => State::Available(r),
                Ok(None) => State::Latest,
                Err(_) if quiet => before,
                Err(e) => State::Failed(format!("Could not check for updates: {e}")),
            };
            conf::set(&[("update_checked", now().to_string())]);
            set_state(state, cx);
        })
        .ok();
    })
    .detach();
}

/// The running version.
///
/// For testing, `RECKON_UPDATE_AS=0.5.0` makes the app check as that
/// version.
pub fn current() -> String {
    std::env::var("RECKON_UPDATE_AS").unwrap_or_else(|_| env!("CARGO_PKG_VERSION").to_string())
}

/// Installs the available update, or opens its page when this copy cannot
/// update itself. Reckon quits once the new version is ready to take over.
pub fn install(cx: &mut App) {
    let State::Available(release) = state(cx) else {
        return;
    };
    let (Some(url), true) = (release.download.clone(), can_install()) else {
        cx.open_url(&release.page);
        return;
    };
    set_state(State::Installing(release.clone()), cx);
    cx.spawn(async move |cx| {
        let prepared = cx
            .background_executor()
            .spawn(async move { prepare(&url) })
            .await;
        cx.update(|cx| match prepared.and_then(launch) {
            Ok(()) => cx.quit(),
            Err(e) => set_state(State::Failed(format!("Could not update: {e}")), cx),
        })
        .ok();
    })
    .detach();
}

// ------------------------------------------------------------ release info

/// `"v0.6.1"` or `"0.6.1"` as numbers. Pre-release suffixes are not used.
fn parse_version(v: &str) -> Option<(u32, u32, u32)> {
    let mut parts = v.trim().trim_start_matches('v').split('.');
    let mut next = || parts.next()?.parse::<u32>().ok();
    let version = (next()?, next()?, next()?);
    parts.next().is_none().then_some(version)
}

fn str_of<'a>(j: &'a Json, key: &str) -> Option<&'a str> {
    match j.get(key)? {
        Json::Str(s) => Some(s),
        _ => None,
    }
}

/// This platform's file in a release, by name.
fn asset_name(version: &str) -> Option<String> {
    if cfg!(target_os = "macos") {
        Some(format!("Reckon-{version}-macos-universal.dmg"))
    } else if cfg!(windows) {
        Some(format!("Reckon-{version}-windows-x64-setup.exe"))
    } else {
        None
    }
}

/// The release in GitHub's "latest release" reply, if it is newer than
/// `current`.
fn newer_release(reply: &str, current: &str) -> Result<Option<Release>, String> {
    let j = json::parse(reply)?;
    let tag = str_of(&j, "tag_name").ok_or("no version in the reply")?;
    let latest = parse_version(tag).ok_or("unrecognised version in the reply")?;
    let running = parse_version(current).ok_or("unrecognised running version")?;
    if latest <= running {
        return Ok(None);
    }
    let version = format!("{}.{}.{}", latest.0, latest.1, latest.2);
    let page = str_of(&j, "html_url")
        .filter(|u| u.starts_with("https://github.com/"))
        .unwrap_or(RELEASES_URL)
        .to_string();
    let wanted = asset_name(&version);
    let download = match (j.get("assets"), wanted) {
        (Some(Json::Arr(assets)), Some(wanted)) => assets
            .iter()
            .find(|a| str_of(a, "name") == Some(wanted.as_str()))
            .and_then(|a| str_of(a, "browser_download_url"))
            .filter(|u| u.starts_with("https://github.com/"))
            .map(str::to_string),
        _ => None,
    };
    Ok(Some(Release {
        version,
        page,
        download,
    }))
}

// ------------------------------------------------------------ downloads

fn curl() -> Command {
    let mut c = Command::new("curl");
    // HTTPS only, also after GitHub's redirect to its download server.
    c.args([
        "-fsSL",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-redirs",
        "5",
    ]);
    c.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

fn run(c: &mut Command, what: &str) -> Result<std::process::Output, String> {
    let out = c.output().map_err(|e| format!("could not run {what}: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let err = err.trim();
        return Err(if err.is_empty() {
            format!("{what} failed")
        } else {
            format!("{what} failed: {err}")
        });
    }
    Ok(out)
}

fn fetch(url: &str, max_bytes: u64) -> Result<String, String> {
    let out = run(
        curl().args([
            "-H",
            "Accept: application/vnd.github+json",
            "--max-filesize",
            &max_bytes.to_string(),
            "--max-time",
            "20",
            url,
        ]),
        "curl",
    )?;
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}

#[cfg(any(target_os = "macos", windows))]
fn download(url: &str, to: &std::path::Path) -> Result<(), String> {
    run(
        curl()
            .args(["--max-filesize", "300000000", "--max-time", "600", "-o"])
            .arg(to)
            .arg(url),
        "the download",
    )?;
    Ok(())
}

/// A fresh, empty folder for this update's files.
#[cfg(any(target_os = "macos", windows))]
fn work_dir() -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join("reckon-update");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

// ------------------------------------------------------------ macOS

/// The Reckon.app this process runs from, if it can be replaced.
#[cfg(target_os = "macos")]
fn installer_target() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let app = exe
        .parent()
        .filter(|p| p.ends_with("Contents/MacOS"))
        .and_then(|p| p.parent()?.parent())
        .filter(|p| p.extension().is_some_and(|e| e == "app"))
        .ok_or("not running from an app")?
        .to_path_buf();
    // macOS runs a downloaded app it has not approved from a read-only
    // copy ("translocation") until it is moved.
    if app.to_string_lossy().contains("/AppTranslocation/") {
        return Err("Reckon is running from a temporary copy; move it to Applications".into());
    }
    let parent = app.parent().ok_or("no folder")?;
    let probe = parent.join(".reckon-update-probe");
    std::fs::write(&probe, b"").map_err(|_| format!("{} is read-only", parent.display()))?;
    let _ = std::fs::remove_file(&probe);
    Ok(app)
}

/// Waits for Reckon (process `$1`) to quit, then puts the new app (`$3`) in
/// place of the old one (`$2`) and opens it. `$4` holds the old app while
/// they swap; if the new one cannot be moved in, the old one goes back.
#[cfg(target_os = "macos")]
const SWAP_SCRIPT: &str = r#"
i=0
while kill -0 "$1" 2>/dev/null; do
  i=$((i+1)); [ "$i" -gt 300 ] && exit 1
  sleep 0.2
done
rm -rf "$4"
if mv "$2" "$4"; then
  if mv "$3" "$2"; then rm -rf "$4"; else mv "$4" "$2"; fi
fi
open "$2"
"#;

/// The command to run once the app quits.
#[cfg(target_os = "macos")]
type Prepared = Command;

#[cfg(target_os = "macos")]
fn prepare(url: &str) -> Result<Prepared, String> {
    let app = installer_target()?;
    let parent = app.parent().ok_or("no folder")?;
    let work = work_dir()?;
    let dmg = work.join("Reckon.dmg");
    download(url, &dmg)?;

    let mount = work.join("mount");
    run(
        Command::new("/usr/bin/hdiutil")
            .args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"])
            .arg(&mount)
            .arg(&dmg),
        "opening the disk image",
    )?;
    // Next to the old app, so the final swap is a rename on one disk.
    let new_app = parent.join(".Reckon-update.app");
    let _ = std::fs::remove_dir_all(&new_app);
    let copied = run(
        Command::new("/usr/bin/ditto")
            .arg(mount.join("Reckon.app"))
            .arg(&new_app),
        "copying the new version",
    );
    let _ = Command::new("/usr/bin/hdiutil")
        .args(["detach", "-force"])
        .arg(&mount)
        .output();
    copied?;
    // A complete, intact copy, or nothing.
    if let Err(e) = run(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict"])
            .arg(&new_app),
        "checking the new version",
    ) {
        let _ = std::fs::remove_dir_all(&new_app);
        return Err(e);
    }
    let _ = std::fs::remove_dir_all(&work);

    let mut swap = Command::new("/bin/sh");
    swap.args(["-c", SWAP_SCRIPT, "reckon-update"])
        .arg(std::process::id().to_string())
        .arg(&app)
        .arg(&new_app)
        .arg(parent.join(".Reckon-old.app"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Ok(swap)
}

#[cfg(target_os = "macos")]
fn launch(mut swap: Prepared) -> Result<(), String> {
    swap.spawn()
        .map(drop)
        .map_err(|e| format!("could not start the update: {e}"))
}

// ------------------------------------------------------------ Windows

/// Where Reckon was installed by its installer (the zip has no uninstaller,
/// and is left to the user to replace).
#[cfg(windows)]
fn installer_target() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("no folder")?;
    if !dir.join("unins000.exe").exists() {
        return Err("Reckon was not installed with its installer".into());
    }
    Ok(dir.to_path_buf())
}

/// The downloaded installer and its arguments.
#[cfg(windows)]
type Prepared = (PathBuf, String);

#[cfg(windows)]
fn prepare(url: &str) -> Result<Prepared, String> {
    let dir = installer_target()?;
    let setup = work_dir()?.join("Reckon-setup.exe");
    download(url, &setup)?;
    // Install the same way as before: for this user only, or for everyone.
    let per_user = std::env::var_os("LOCALAPPDATA")
        .is_some_and(|local| dir.starts_with(PathBuf::from(local)));
    let scope = if per_user { "/CURRENTUSER" } else { "/ALLUSERS" };
    let args = format!(
        "/SILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS /RELAUNCH=1 {scope}"
    );
    Ok((setup, args))
}

/// Starts the installer through the shell, which shows the Windows
/// permission prompt when it needs one.
#[cfg(windows)]
fn launch((setup, args): Prepared) -> Result<(), String> {
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let wide = |s: &std::ffi::OsStr| -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        s.encode_wide().chain(Some(0)).collect()
    };
    let file = wide(setup.as_os_str());
    let params = wide(std::ffi::OsStr::new(&args));
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(file.as_ptr()),
            PCWSTR(params.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // Values above 32 mean it started.
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err("the installer did not start".into())
    }
}

// ------------------------------------------------------------ elsewhere

#[cfg(not(any(target_os = "macos", windows)))]
fn installer_target() -> Result<PathBuf, String> {
    Err("updates are installed from the release page".into())
}

#[cfg(not(any(target_os = "macos", windows)))]
type Prepared = ();

#[cfg(not(any(target_os = "macos", windows)))]
fn prepare(_: &str) -> Result<Prepared, String> {
    installer_target().map(drop)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn launch(_: Prepared) -> Result<(), String> {
    installer_target().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPLY: &str = r#"{
        "tag_name": "v0.7.0",
        "html_url": "https://github.com/appliedsyntax/reckon/releases/tag/v0.7.0",
        "assets": [
            {"name": "Reckon-0.7.0-macos-universal.dmg",
             "browser_download_url": "https://github.com/appliedsyntax/reckon/releases/download/v0.7.0/Reckon-0.7.0-macos-universal.dmg"},
            {"name": "Reckon-0.7.0-windows-x64-setup.exe",
             "browser_download_url": "https://github.com/appliedsyntax/reckon/releases/download/v0.7.0/Reckon-0.7.0-windows-x64-setup.exe"}
        ]
    }"#;

    #[test]
    fn versions_compare_as_numbers() {
        assert_eq!(parse_version("v0.10.2"), Some((0, 10, 2)));
        assert_eq!(parse_version("0.6.0"), Some((0, 6, 0)));
        assert_eq!(parse_version("0.6"), None);
        assert_eq!(parse_version("0.6.0.1"), None);
        assert_eq!(parse_version("0.6.0-beta"), None);
        assert!(parse_version("0.10.0") > parse_version("0.9.9"));
    }

    #[test]
    fn a_newer_release_is_found() {
        let r = newer_release(REPLY, "0.6.0").unwrap().unwrap();
        assert_eq!(r.version, "0.7.0");
        assert!(r.page.ends_with("/tag/v0.7.0"));
        match asset_name("0.7.0") {
            Some(name) => assert!(r.download.unwrap().ends_with(&name)),
            None => assert_eq!(r.download, None),
        }
    }

    #[test]
    fn the_same_or_an_older_release_is_not_offered() {
        assert_eq!(newer_release(REPLY, "0.7.0").unwrap(), None);
        assert_eq!(newer_release(REPLY, "0.8.0").unwrap(), None);
        assert!(newer_release("{}", "0.6.0").is_err());
        assert!(newer_release("not json", "0.6.0").is_err());
    }

    #[test]
    fn downloads_come_only_from_github() {
        let reply = REPLY.replace(
            "https://github.com/appliedsyntax/reckon/releases/download",
            "https://example.com",
        );
        let r = newer_release(&reply, "0.6.0").unwrap().unwrap();
        assert_eq!(r.download, None);
    }
}
