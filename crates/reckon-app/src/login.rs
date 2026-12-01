//! "Start Reckon at login" on macOS: a launch agent in
//! `~/Library/LaunchAgents` that starts Reckon in the background (no window,
//! just the menu bar icon), so the quick calc shortcut works from the moment
//! you log in. Turning it off deletes the file.
//!
//! A launch agent needs no signed app, unlike `SMAppService`. macOS lists it
//! in System Settings › General › Login Items › Allow in the Background.

use std::path::{Path, PathBuf};

const LABEL: &str = "io.appliedsyntax.reckon.login";

/// Command-line flag: start without opening the main window.
pub const BACKGROUND_FLAG: &str = "--background";

/// Where the launch agent lives. With RECKON_HOME set (test runs) it goes in
/// that folder instead, so tests never touch the real login items.
fn agent_path() -> Option<PathBuf> {
    let dir = match std::env::var_os("RECKON_HOME") {
        Some(home) => PathBuf::from(home).join("LaunchAgents"),
        None => PathBuf::from(std::env::var_os("HOME")?).join("Library/LaunchAgents"),
    };
    Some(dir.join(format!("{LABEL}.plist")))
}

/// Whether Reckon starts at login.
pub fn enabled() -> bool {
    agent_path().is_some_and(|p| p.exists())
}

/// Turns starting at login on or off.
pub fn set(on: bool) -> Result<(), String> {
    let path = agent_path().ok_or("no home folder")?;
    if !on {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, plist(&command(&exe))).map_err(|e| e.to_string())
}

/// Rewrites the launch agent if it is on, so it follows the app when it
/// moves (a new install in another place).
pub fn refresh() {
    if enabled() {
        let _ = set(true);
    }
}

/// The command that starts Reckon. An installed app is opened through
/// `open -g`, as if double-clicked but staying in the background; a bare
/// binary (a development build) is run directly.
fn command(exe: &Path) -> Vec<String> {
    let bundle = exe
        .parent()
        .filter(|p| p.ends_with("Contents/MacOS"))
        .and_then(|p| p.parent()?.parent())
        .filter(|p| p.extension().is_some_and(|e| e == "app"));
    match bundle {
        Some(app) => vec![
            "/usr/bin/open".into(),
            "-g".into(),
            "-a".into(),
            app.display().to_string(),
            "--args".into(),
            BACKGROUND_FLAG.into(),
        ],
        None => vec![exe.display().to_string(), BACKGROUND_FLAG.into()],
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn plist(args: &[String]) -> String {
    let args: String = args
        .iter()
        .map(|a| format!("\t\t<string>{}</string>\n", xml_escape(a)))
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{LABEL}</string>
	<key>ProgramArguments</key>
	<array>
{args}	</array>
	<key>RunAtLoad</key>
	<true/>
</dict>
</plist>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_installed_app_is_opened_in_the_background() {
        let c = command(Path::new(
            "/Applications/Reckon.app/Contents/MacOS/reckon-app",
        ));
        assert_eq!(
            c,
            [
                "/usr/bin/open",
                "-g",
                "-a",
                "/Applications/Reckon.app",
                "--args",
                "--background"
            ]
        );
        let c = command(Path::new("/src/target/debug/reckon-app"));
        assert_eq!(c, ["/src/target/debug/reckon-app", "--background"]);
    }

    #[test]
    fn the_plist_escapes_paths() {
        let p = plist(&["/A & B/reckon-app".into()]);
        assert!(p.contains("<string>/A &amp; B/reckon-app</string>"));
        assert!(p.contains("<key>RunAtLoad</key>"));
    }
}
