//! Updates from GitHub Releases (Windows only).
//!
//! Every push to `main` is built by CI and published as release `build-N`, a zip holding
//! `apex.exe` and `assets/`. The game checks for a newer build in the background at start-up and,
//! when it finds one, shows an "update needed" card. Pressing U downloads it (still in the
//! background) and pressing U again swaps in the new exe and assets and restarts. An update that
//! was downloaded but not installed is put in place at the next start.
//! Builds made locally have no build number and never check.
//! `APEX_FAKE_UPDATE=1` pretends an update exists, to try the screens on any machine.

use std::sync::Mutex;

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
}

static STATE: Mutex<Status> = Mutex::new(Status::Idle);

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

/// Look for a newer release on a background thread.
pub fn check_in_background() {
    if fake() {
        set(Status::Available(current() + 1));
        return;
    }
    if BUILD.is_none() {
        return;
    }
    set(Status::Checking);
    std::thread::spawn(|| set(imp::check().unwrap_or_else(Status::Failed)));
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

    pub fn check() -> Result<Status, String> {
        let tag = ps(&format!(
            "$ErrorActionPreference='Stop'; [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; (Invoke-RestMethod -Headers @{{'User-Agent'='apex-updater'}} '{API}').tag_name"
        ))?;
        let n: u64 = tag.chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse().map_err(|_| format!("odd release tag '{tag}'"))?;
        Ok(if n > super::current() { Status::Available(n) } else { Status::UpToDate })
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

#[cfg(not(windows))]
mod imp {
    use super::Status;
    pub fn check() -> Result<Status, String> {
        Ok(Status::UpToDate)
    }
    pub fn download() -> Result<(), String> {
        Err("updates are only for the Windows build".into())
    }
    pub fn apply_staged() -> bool {
        false
    }
}
