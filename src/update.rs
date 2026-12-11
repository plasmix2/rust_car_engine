//! Auto-update from GitHub Releases (Windows only).
//!
//! Every push to `main` is built by CI and published as release `build-N`,
//! a zip holding `apex.exe` and `assets/`. At startup the game:
//!   1. applies an update staged by a previous run (swap exe, copy assets, relaunch), then
//!   2. checks for a newer release in the background and stages it in `update/`.
//! Builds made locally have no build number and never update.

pub const BUILD: Option<&str> = option_env!("APEX_BUILD");

#[cfg(windows)]
mod imp {
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    const NO_WINDOW: u32 = 0x0800_0000;
    const REPO: &str = "plasmix2/rust_car_engine";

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

    /// Install a staged update. Returns true if the new exe was launched and this process should exit.
    pub fn apply_staged() -> bool {
        let Ok(exe) = std::env::current_exe() else { return false };
        let Some(dir) = exe.parent() else { return false };
        let _ = std::fs::remove_file(dir.join("apex.old.exe"));
        let stage: PathBuf = dir.join("update");
        let new_exe = stage.join("apex.exe");
        if !new_exe.exists() {
            return false;
        }
        // A running exe can be renamed but not overwritten.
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

    /// Look for a newer release and stage it. Runs on a background thread; all failures are ignored.
    pub fn check_in_background() {
        let Some(build) = super::BUILD.and_then(|b| b.parse::<u64>().ok()) else { return };
        let Ok(exe) = std::env::current_exe() else { return };
        let Some(dir) = exe.parent().map(|d| d.to_path_buf()) else { return };
        std::thread::spawn(move || {
            let script = format!(
                r#"$ErrorActionPreference='Stop'; $ProgressPreference='SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12
$r=Invoke-RestMethod -Headers @{{'User-Agent'='apex-updater'}} 'https://api.github.com/repos/{REPO}/releases/latest'
$n=[int64]($r.tag_name -replace '\D','')
if($n -le {build}){{exit 0}}
$a=$r.assets|Where-Object{{$_.name -eq 'apex-windows.zip'}}|Select-Object -First 1
if(-not $a){{exit 0}}
$zip=Join-Path $env:TEMP 'apex-update.zip'; $tmp=Join-Path $env:TEMP 'apex-update'
Invoke-WebRequest -Headers @{{'User-Agent'='apex-updater'}} $a.browser_download_url -OutFile $zip
if(Test-Path $tmp){{Remove-Item $tmp -Recurse -Force}}
Expand-Archive $zip $tmp -Force
if(-not (Test-Path (Join-Path $tmp 'apex.exe'))){{exit 1}}
$u=Join-Path '{dir}' 'update'
if(Test-Path $u){{Remove-Item $u -Recurse -Force}}
Move-Item $tmp $u
Remove-Item $zip -Force"#,
                dir = dir.display().to_string().replace('\'', "''")
            );
            let _ = Command::new("powershell")
                .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &script])
                .creation_flags(NO_WINDOW)
                .status();
        });
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn apply_staged() -> bool { false }
    pub fn check_in_background() {}
}

pub use imp::{apply_staged, check_in_background};
