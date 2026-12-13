//! Updates from GitHub Releases (Windows and Linux builds).
//!
//! Every push to `main` is built by CI and published as release `build-N`, holding
//! `apex-windows.zip` (`apex.exe` + `assets/`) and `apex-linux.tar.gz` (`apex` + `assets/`). The game checks for a newer build in the background at start-up and,
//! when it finds one, shows an "update needed" card. Pressing U downloads it (still in the
//! background) and pressing U again swaps in the new exe and assets and restarts. An update that
//! was downloaded but not installed is put in place at the next start.
//! Builds made locally have no build number and never check.
//! `APEX_FAKE_UPDATE=1` pretends an update exists, to try the screens on any machine.
//! Settings > Updates shows the build, checks again on demand and lists the newest release's notes.

use std::sync::Mutex;
use std::time::Instant;

pub const BUILD: Option<&str> = option_env!("APEX_BUILD");

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Idle,
    Checking,
    UpToDate,
    Available(u64),
    Downloading(u64),
    Ready(u64),
    Failed(String),
    /// built locally (no build number), so there is nothing to update to
    Local,
}

static STATE: Mutex<Status> = Mutex::new(Status::Idle);

/// What the last finished check learned: the newest build, its notes and when.
#[derive(Clone, Debug, Default)]
pub struct Latest {
    pub build: Option<u64>,
    pub notes: Vec<String>,
    pub checked: Option<Instant>,
}
static LATEST: Mutex<Option<Latest>> = Mutex::new(None);

pub fn latest() -> Latest {
    LATEST.lock().ok().and_then(|l| l.clone()).unwrap_or_default()
}
fn found(build: u64, body: &str) {
    if let Ok(mut l) = LATEST.lock() {
        *l = Some(Latest { build: Some(build), notes: note_lines(body), checked: Some(Instant::now()) });
    }
}

/// Turns a release body into short lines for the menu. Release notes that GitHub writes list
/// one pull request per line ("* Add bridges by @someone in https://.../pull/28"); keep the titles.
pub fn note_lines(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut skip = false;
    for line in body.lines().map(str::trim) {
        if let Some(h) = line.strip_prefix('#') {
            // "New Contributors" lists people, not changes
            skip = h.to_lowercase().contains("contributor");
            continue;
        }
        if skip || line.is_empty() || line.starts_with("**Full Changelog") {
            continue;
        }
        let mut t = line.trim_start_matches(['*', '-', ' ']).trim().to_string();
        if let Some(i) = t.rfind(" by @") {
            t.truncate(i);
        } else if let Some(i) = t.rfind(" in https://") {
            t.truncate(i);
        }
        let t = t.trim().trim_end_matches('.').trim();
        if !t.is_empty() {
            out.push(t.to_string());
        }
    }
    out
}

pub fn status() -> Status {
    STATE.lock().map(|s| s.clone()).unwrap_or(Status::Idle)
}
fn set(s: Status) {
    if let Ok(mut g) = STATE.lock() {
        *g = s;
    }
}
fn fake() -> bool {
    std::env::var_os("APEX_FAKE_UPDATE").is_some()
}
pub fn current() -> u64 {
    BUILD.and_then(|b| b.parse().ok()).unwrap_or(0)
}

const FAKE_NOTES: &str = "## What's Changed\n* Check for updates from Settings by @dev in https://example/pull/29\n* Bridges and guardrails by @dev in https://example/pull/28\n* Smoother Ultra on mid-range GPUs by @dev in https://example/pull/26\n";

/// Look for a newer release on a background thread (at start-up; local builds stay quiet).
pub fn check_in_background() {
    if fake() {
        found(current() + 1, FAKE_NOTES);
        set(Status::Available(current() + 1));
        return;
    }
    if BUILD.is_none() {
        return;
    }
    spawn_check();
}

/// The "Check now" button: like the start-up check, but it always answers.
pub fn check_now() {
    if matches!(status(), Status::Checking | Status::Downloading(_)) {
        return;
    }
    if fake() {
        set(Status::Checking);
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            found(current() + 1, FAKE_NOTES);
            set(Status::Available(current() + 1));
        });
        return;
    }
    if BUILD.is_none() {
        return set(Status::Local);
    }
    spawn_check();
}

fn spawn_check() {
    set(Status::Checking);
    std::thread::spawn(|| {
        set(match imp::check() {
            Ok((st, n, body)) => {
                found(n, &body);
                st
            }
            Err(e) => Status::Failed(e),
        })
    });
}

/// Start downloading the update found by the check.
pub fn download() {
    let Status::Available(n) = status() else { return };
    set(Status::Downloading(n));
    std::thread::spawn(move || {
        if fake() {
            std::thread::sleep(std::time::Duration::from_secs(3));
            return set(Status::Ready(n));
        }
        set(match imp::download() {
            Ok(()) => Status::Ready(n),
            Err(e) => Status::Failed(e),
        });
    });
}

/// Install the downloaded update and launch it. True if the new game started and this one should quit.
pub fn restart_into_update() -> bool {
    if fake() {
        set(Status::UpToDate);
        return false;
    }
    imp::apply_staged()
}

/// `apex --update` from a terminal: check, download and install right away, printing what happens.
pub fn update_now() {
    println!("Apex Rally build {}", BUILD.unwrap_or("(local, no build number)"));
    match imp::check().map(|r| r.0) {
        Ok(Status::Available(n)) => {
            println!("Downloading build {n}...");
            match imp::download() {
                Ok(()) if imp::apply_staged() => println!("Installed build {n} and started it."),
                Ok(()) => println!("Downloaded build {n}; it will be installed next time the game starts."),
                Err(e) => println!("Download failed: {e}"),
            }
        }
        Ok(_) => println!("Already up to date."),
        Err(e) => println!("Could not check for updates: {e}"),
    }
}

/// At start-up: put a previously downloaded update in place. True if the new exe was launched.
pub fn apply_staged() -> bool {
    imp::apply_staged()
}

#[cfg(windows)]
mod imp {
    use super::Status;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    const NO_WINDOW: u32 = 0x0800_0000;
    const API: &str = "https://api.github.com/repos/plasmix2/rust_car_engine/releases/latest";

    fn ps(script: &str) -> Result<String, String> {
        let out = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
            .creation_flags(NO_WINDOW)
            .output()
            .map_err(|e| format!("could not run PowerShell: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        } else {
            let err = String::from_utf8_lossy(&out.stderr);
            Err(err.lines().find(|l| !l.trim().is_empty()).unwrap_or("download failed").chars().take(70).collect())
        }
    }

    fn dir() -> Option<PathBuf> {
        Some(std::env::current_exe().ok()?.parent()?.to_path_buf())
    }

    /// The newest release: status, its build number and its notes.
    pub fn check() -> Result<(Status, u64, String), String> {
        // tag on the first line, the release notes after it
        let out = ps(&format!(
            "$ErrorActionPreference='Stop'; [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; [Console]::OutputEncoding=[Text.Encoding]::UTF8; $r=Invoke-RestMethod -Headers @{{'User-Agent'='apex-updater'}} '{API}'; $r.tag_name; $r.body"
        ))?;
        let (tag, body) = out.split_once('\n').unwrap_or((&out, ""));
        let tag = tag.trim();
        let n: u64 = tag.chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse().map_err(|_| format!("odd release tag '{tag}'"))?;
        Ok((if n > super::current() { Status::Available(n) } else { Status::UpToDate }, n, body.to_string()))
    }

    pub fn download() -> Result<(), String> {
        let dir = dir().ok_or("cannot find the game folder")?;
        ps(&format!(
            r#"$ErrorActionPreference='Stop'; $ProgressPreference='SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12
$r=Invoke-RestMethod -Headers @{{'User-Agent'='apex-updater'}} '{API}'
$a=$r.assets|Where-Object{{$_.name -eq 'apex-windows.zip'}}|Select-Object -First 1
if(-not $a){{throw 'the release has no apex-windows.zip'}}
$zip=Join-Path $env:TEMP 'apex-update.zip'; $tmp=Join-Path $env:TEMP 'apex-update'
Invoke-WebRequest -Headers @{{'User-Agent'='apex-updater'}} $a.browser_download_url -OutFile $zip
if(Test-Path $tmp){{Remove-Item $tmp -Recurse -Force}}
Expand-Archive $zip $tmp -Force
if(-not (Test-Path (Join-Path $tmp 'apex.exe'))){{throw 'the download has no apex.exe'}}
$u=Join-Path '{d}' 'update'
if(Test-Path $u){{Remove-Item $u -Recurse -Force}}
Move-Item $tmp $u
Remove-Item $zip -Force"#,
            d = dir.display().to_string().replace('\'', "''")
        ))
        .map(|_| ())
    }

    fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            let dest = to.join(e.file_name());
            if e.file_type()?.is_dir() {
                copy_dir(&e.path(), &dest)?;
            } else {
                std::fs::copy(e.path(), dest)?;
            }
        }
        Ok(())
    }

    pub fn apply_staged() -> bool {
        let Ok(exe) = std::env::current_exe() else { return false };
        let Some(dir) = exe.parent() else { return false };
        let _ = std::fs::remove_file(dir.join("apex.old.exe"));
        let stage = dir.join("update");
        let new_exe = stage.join("apex.exe");
        if !new_exe.exists() {
            return false;
        }
        // a running exe can be renamed but not overwritten
        let old = dir.join("apex.old.exe");
        if std::fs::rename(&exe, &old).is_err() {
            return false;
        }
        if std::fs::copy(&new_exe, &exe).is_err() {
            let _ = std::fs::rename(&old, &exe);
            return false;
        }
        if stage.join("assets").is_dir() {
            let _ = copy_dir(&stage.join("assets"), &dir.join("assets"));
        }
        let _ = std::fs::remove_dir_all(&stage);
        Command::new(&exe).args(std::env::args().skip(1)).spawn().is_ok()
    }
}

#[cfg(target_os = "linux")]
mod imp {
    //! Same flow as on Windows, with curl (or wget) and tar, which every Linux Mint install has.
    use super::Status;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    const API: &str = "https://api.github.com/repos/plasmix2/rust_car_engine/releases/latest";
    const ASSET: &str = "apex-linux.tar.gz";

    fn run(cmd: &mut Command) -> Result<Vec<u8>, String> {
        let out = cmd.output().map_err(|e| format!("could not run {}: {e}", cmd.get_program().to_string_lossy()))?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            let err = String::from_utf8_lossy(&out.stderr);
            Err(err.lines().find(|l| !l.trim().is_empty()).unwrap_or("download failed").chars().take(70).collect())
        }
    }

    /// Fetch a URL to stdout (`to` None) or to a file.
    fn fetch(url: &str, to: Option<&Path>) -> Result<Vec<u8>, String> {
        let mut curl = Command::new("curl");
        curl.args(["-fsSL", "--retry", "2", "-A", "apex-updater", url]);
        if let Some(p) = to {
            curl.arg("-o").arg(p);
        }
        match run(&mut curl) {
            Err(e) if e.starts_with("could not run") => {
                let mut wget = Command::new("wget");
                wget.args(["-q", "-U", "apex-updater", "-O"]).arg(to.map(|p| p.as_os_str().to_owned()).unwrap_or_else(|| "-".into())).arg(url);
                run(&mut wget)
            }
            r => r,
        }
    }

    /// The string value after `"key":` at or after `from`, with the position where it ends.
    fn json_str(text: &str, key: &str, from: usize) -> Option<(String, usize)> {
        let k = format!("\"{key}\"");
        let at = from + text[from..].find(&k)? + k.len();
        let rest = &text[at..];
        let open = rest.find('"')? + 1;
        let close = open + rest[open..].find('"')?;
        Some((rest[open..close].to_string(), at + close))
    }

    fn latest() -> Result<String, String> {
        // APEX_UPDATE_API points at another release (used to test the updater)
        let api = std::env::var("APEX_UPDATE_API").unwrap_or_else(|_| API.to_string());
        String::from_utf8(fetch(&api, None)?).map_err(|_| "odd reply from GitHub".to_string())
    }

    fn dir() -> Option<PathBuf> {
        Some(std::env::current_exe().ok()?.parent()?.to_path_buf())
    }

    /// The newest release: status, its build number and its notes.
    pub fn check() -> Result<(Status, u64, String), String> {
        let text = latest()?;
        let (tag, _) = json_str(&text, "tag_name", 0).ok_or("no release found")?;
        let n: u64 = tag.chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse().map_err(|_| format!("odd release tag '{tag}'"))?;
        let body = serde_json::from_str::<serde_json::Value>(&text).ok().and_then(|v| v["body"].as_str().map(String::from)).unwrap_or_default();
        // a release made before the Linux build existed has nothing for us
        if !text.contains(ASSET) {
            return Ok((Status::UpToDate, n, body));
        }
        Ok((if n > super::current() { Status::Available(n) } else { Status::UpToDate }, n, body))
    }

    pub fn download() -> Result<(), String> {
        let dir = dir().ok_or("cannot find the game folder")?;
        let text = latest()?;
        let mut pos = 0;
        let url = loop {
            let (u, end) = json_str(&text, "browser_download_url", pos).ok_or(format!("the release has no {ASSET}"))?;
            if u.ends_with(ASSET) {
                break u;
            }
            pos = end;
        };
        let tmp = dir.join("update.part");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).map_err(|e| format!("cannot write to the game folder: {e}"))?;
        let tgz = tmp.join(ASSET);
        fetch(&url, Some(&tgz))?;
        run(Command::new("tar").arg("-xzf").arg(&tgz).arg("-C").arg(&tmp))?;
        let _ = std::fs::remove_file(&tgz);
        // the archive holds a single apex/ folder
        let inner = tmp.join("apex");
        let src = if inner.join("apex").is_file() { inner } else { tmp.clone() };
        if !src.join("apex").is_file() {
            return Err("the download has no game in it".into());
        }
        let stage = dir.join("update");
        let _ = std::fs::remove_dir_all(&stage);
        std::fs::rename(&src, &stage).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_dir_all(&tmp);
        Ok(())
    }

    fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            let dest = to.join(e.file_name());
            if e.file_type()?.is_dir() {
                copy_dir(&e.path(), &dest)?;
            } else {
                std::fs::copy(e.path(), dest)?;
            }
        }
        Ok(())
    }

    pub fn apply_staged() -> bool {
        use std::os::unix::fs::PermissionsExt;
        let Ok(exe) = std::env::current_exe() else { return false };
        let Some(dir) = exe.parent() else { return false };
        let stage = dir.join("update");
        let new_exe = stage.join("apex");
        if !new_exe.is_file() {
            return false;
        }
        // copy next to the old one, then rename over it: the running program keeps its old file
        let next = dir.join(".apex.new");
        if std::fs::copy(&new_exe, &next).is_err() {
            return false;
        }
        let _ = std::fs::set_permissions(&next, std::fs::Permissions::from_mode(0o755));
        if std::fs::rename(&next, &exe).is_err() {
            let _ = std::fs::remove_file(&next);
            return false;
        }
        if stage.join("assets").is_dir() {
            let _ = copy_dir(&stage.join("assets"), &dir.join("assets"));
        }
        let _ = std::fs::remove_dir_all(&stage);
        Command::new(&exe).args(std::env::args().skip(1)).spawn().is_ok()
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn reads_release_json() {
            let j = r#"{"tag_name": "build-12", "assets": [{"name":"apex-windows.zip","browser_download_url":"https://x/apex-windows.zip"},{"browser_download_url": "https://x/apex-linux.tar.gz"}]}"#;
            assert_eq!(super::json_str(j, "tag_name", 0).unwrap().0, "build-12");
            let (a, end) = super::json_str(j, "browser_download_url", 0).unwrap();
            assert_eq!(a, "https://x/apex-windows.zip");
            assert_eq!(super::json_str(j, "browser_download_url", end).unwrap().0, "https://x/apex-linux.tar.gz");
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    use super::Status;
    pub fn check() -> Result<(Status, u64, String), String> {
        Ok((Status::UpToDate, super::current(), String::new()))
    }
    pub fn download() -> Result<(), String> {
        Err("updates are only for the Windows and Linux builds".into())
    }
    pub fn apply_staged() -> bool {
        false
    }
}

#[cfg(test)]
mod note_tests {
    #[test]
    fn release_notes_become_short_lines() {
        let body = "## What's Changed\r\n* Add bridges and guardrails by @plasmix2 in https://github.com/plasmix2/rust_car_engine/pull/28\r\n* Faster Ultra in https://github.com/x/y/pull/26\r\n\r\n## New Contributors\r\n* @someone made their first contribution in https://x\r\n\r\n**Full Changelog**: https://github.com/x/compare/build-20...build-21";
        assert_eq!(super::note_lines(body), vec!["Add bridges and guardrails", "Faster Ultra"]);
        assert!(super::note_lines("").is_empty());
        assert_eq!(super::note_lines("Fixed the clutch.\nNew car."), vec!["Fixed the clutch", "New car"]);
    }
}
