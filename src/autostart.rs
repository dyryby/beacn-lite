//! Optional start-on-login.
//!
//! Windows writes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
//! Linux writes an XDG autostart desktop entry, which GNOME and KDE on
//! Fedora both honor. Neither path needs an installer.

use std::path::PathBuf;

#[derive(Debug)]
pub struct AutostartError(pub String);

impl std::fmt::Display for AutostartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for AutostartError {}

pub fn is_enabled() -> bool {
    #[cfg(windows)]
    {
        return windows_enabled();
    }
    #[cfg(not(windows))]
    {
        autostart_desktop_path()
            .map(|path| path.exists())
            .unwrap_or(false)
    }
}

pub fn set_enabled(enabled: bool) -> Result<(), AutostartError> {
    #[cfg(windows)]
    {
        return set_windows(enabled);
    }
    #[cfg(not(windows))]
    {
        set_xdg(enabled)
    }
}

fn current_exe() -> Result<PathBuf, AutostartError> {
    std::env::current_exe()
        .map_err(|err| AutostartError(format!("cannot locate this executable: {err}")))
}

#[cfg(windows)]
fn run_key() -> Result<winreg::RegKey, AutostartError> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")
        .map(|(key, _)| key)
        .map_err(|err| AutostartError(err.to_string()))
}

#[cfg(windows)]
fn windows_enabled() -> bool {
    let Ok(key) = run_key() else {
        return false;
    };
    key.get_value::<String, _>("BeacnLite").is_ok()
}

#[cfg(windows)]
fn set_windows(enabled: bool) -> Result<(), AutostartError> {
    let key = run_key()?;
    if enabled {
        let exe = current_exe()?;
        let quoted = format!("\"{}\"", exe.display());
        key.set_value("BeacnLite", &quoted)
            .map_err(|err| AutostartError(err.to_string()))?;
    } else if let Err(err) = key.delete_value("BeacnLite") {
        if err.kind() != std::io::ErrorKind::NotFound {
            return Err(AutostartError(err.to_string()));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn autostart_desktop_path() -> Result<PathBuf, AutostartError> {
    let home = std::env::var_os("HOME").ok_or_else(|| AutostartError("HOME is not set".into()))?;
    Ok(PathBuf::from(home)
        .join(".config")
        .join("autostart")
        .join("beacn-lite.desktop"))
}

#[cfg(not(windows))]
fn set_xdg(enabled: bool) -> Result<(), AutostartError> {
    let path = autostart_desktop_path()?;
    if enabled {
        let exe = current_exe()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| AutostartError(err.to_string()))?;
        }
        let body = format!(
            "[Desktop Entry]\nType=Application\nVersion=1.0\nName=Beacn Lite\nComment=Beacn Mix volume controller\nExec=\"{}\"\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
            exe.display()
        );
        std::fs::write(&path, body).map_err(|err| AutostartError(err.to_string()))?;
    } else if path.exists() {
        std::fs::remove_file(&path).map_err(|err| AutostartError(err.to_string()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn error_display_includes_message() {
        let err = super::AutostartError("nope".into());
        assert_eq!(err.to_string(), "nope");
    }
}
