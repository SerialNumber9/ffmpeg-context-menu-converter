//! HKCU-only registry work: PATH, COM class registration and shell verb.
//!
//! Nothing here touches HKLM or requires elevation. All deletions are guarded
//! by our own ownership markers so uninstall cannot remove another app's
//! entries or a user's unrelated ffmpeg.

use crate::config;
use anyhow::{bail, Context, Result};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[cfg(windows)]
use winreg::enums::{HKEY_CURRENT_USER, REG_EXPAND_SZ, REG_SZ};
#[cfg(windows)]
use winreg::RegKey;

/// Status of ffmpeg/ffprobe on PATH at install time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolStatus {
    pub ffmpeg: Option<PathBuf>,
    pub ffprobe: Option<PathBuf>,
}

impl ToolStatus {
    pub fn complete(&self) -> bool {
        self.ffmpeg.is_some() && self.ffprobe.is_some()
    }
}

/// Scan PATH for executable ffmpeg/ffprobe (the same logic `where` uses).
/// We do not accept the hard-coded common locations here: the install decision
/// must be based on PATH only.
pub fn detect_tools() -> ToolStatus {
    ToolStatus {
        ffmpeg: find_on_path(config::FFMPEG_EXE),
        ffprobe: find_on_path(config::FFPROBE_EXE),
    }
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            // On Windows a file named ffmpeg.exe is executable; other
            // extensions are not. On other platforms check the exec bit.
            #[cfg(windows)]
            {
                if candidate.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe")) {
                    return Some(candidate);
                }
            }
            #[cfg(not(windows))]
            {
                use std::os::unix::fs::PermissionsExt;
                if fs::metadata(&candidate)
                    .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
                {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

fn managed_entry_text(install_dir: &Path) -> String {
    config::path_entry_for(install_dir)
        .to_string_lossy()
        .into_owned()
}

fn split_semicolon(value: &str) -> impl Iterator<Item = &str> {
    value.split(';').map(str::trim).filter(|part| !part.is_empty())
}

fn same_path(left: &str, right: &str) -> bool {
    fn normalize(value: &str) -> String {
        value.trim().trim_end_matches(['\\', '/']).replace('/', "\\").to_lowercase()
    }
    normalize(left) == normalize(right)
}

/// Add `<install_dir>\ffmpeg\bin` to HKCU\Environment\Path exactly once.
/// Preserves REG_EXPAND_SZ and the raw other entries (no rewriting of %VAR%).
pub fn add_user_path(install_dir: &Path) -> Result<bool> {
    #[cfg(windows)]
    {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let env = hkcu
            .open_subkey_with_flags("Environment", winreg::enums::KEY_ALL_ACCESS)
            .context("opening HKCU\\Environment")?;
        let raw = env
            .get_raw_value("Path")
            .context("reading user PATH (HKCU\\Environment\\Path)")?;
        let kind = raw.vtype.clone();
        let original = match kind {
            REG_EXPAND_SZ | REG_SZ => raw_to_string(&raw),
            other => bail!("unexpected user PATH registry type: {other:?}"),
        };
        let entry = managed_entry_text(install_dir);
        if split_semicolon(&original).any(|part| same_path(part, &entry)) {
            return Ok(false);
        }
        let mut updated = original;
        if !updated.is_empty() && !updated.ends_with(';') {
            updated.push(';');
        }
        updated.push_str(&entry);
        let value = if kind == REG_EXPAND_SZ {
            winreg::RegValue {
                bytes: encode_utf16_le(&updated).into(),
                vtype: REG_EXPAND_SZ,
            }
        } else {
            winreg::RegValue {
                bytes: encode_utf16_le(&updated).into(),
                vtype: REG_SZ,
            }
        };
        env.set_raw_value("Path", &value).context("writing user PATH")?;
        Ok(true)
    }
    #[cfg(not(windows))]
    {
        let _ = install_dir;
        bail!("HKCU PATH changes are only supported on Windows")
    }
}

/// Remove only our managed entries from HKCU\Environment\Path.
pub fn remove_user_path(install_dir: &Path) -> Result<usize> {
    #[cfg(windows)]
    {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let Ok(env) = hkcu.open_subkey_with_flags("Environment", winreg::enums::KEY_ALL_ACCESS) else {
            return Ok(0);
        };
        let Ok(raw) = env.get_raw_value("Path") else { return Ok(0) };
        let kind = raw.vtype.clone();
        let original = match kind {
            REG_EXPAND_SZ | REG_SZ => raw_to_string(&raw),
            _ => return Ok(0),
        };
        let entry = managed_entry_text(install_dir);
        let kept: Vec<&str> = split_semicolon(&original)
            .filter(|part| !same_path(part, &entry))
            .collect();
        let removed = split_semicolon(&original).count() - kept.len();
        if removed == 0 {
            return Ok(0);
        }
        let updated = kept.join(";");
        let value = if kind == REG_EXPAND_SZ {
            winreg::RegValue {
                bytes: encode_utf16_le(&updated).into(),
                vtype: REG_EXPAND_SZ,
            }
        } else {
            winreg::RegValue {
                bytes: encode_utf16_le(&updated).into(),
                vtype: REG_SZ,
            }
        };
        env.set_raw_value("Path", &value)?;
        Ok(removed)
    }
    #[cfg(not(windows))]
    {
        let _ = install_dir;
        Ok(0)
    }
}

#[cfg(windows)]
fn encode_utf16_le(value: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(value.len() * 2);
    for unit in value.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

#[cfg(windows)]
fn raw_to_string(raw: &winreg::RegValue) -> String {
    String::from_utf16_lossy(
        &raw.bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect::<Vec<_>>(),
    )
}

/// Register the COM class, the ExplorerCommandHandler verb, and write the
/// marker that tells our DLL which CLI executable to launch.
#[cfg(windows)]
pub fn register_menu(install_dir: &Path, cli: &Path, dll: &Path) -> Result<()> {
    if !cli.is_file() {
        bail!("CLI executable missing: {}", cli.display());
    }
    if !dll.is_file() {
        bail!("shell DLL missing: {}", dll.display());
    }
    std::fs::write(
        install_dir.join(config::EXE_MARKER),
        format!("{}\r\n", cli.to_string_lossy()),
    )
    .context("writing ffctx executable marker")?;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let clsid_path = format!(r"Software\Classes\CLSID\{}", config::CLSID);
    let (clsid, _) = hkcu.create_subkey(&clsid_path).context("creating CLSID key")?;
    clsid.set_value("", &"ffctx 转换菜单").ok();
    clsid.set_value(config::MENU_MARKER_VALUE, &config::MENU_MARKER_DATA)?;
    drop(clsid);

    let (server, _) = hkcu
        .create_subkey(&format!(r"{clsid_path}\InprocServer32"))
        .context("creating InprocServer32 key")?;
    server.set_value("", &dll.to_string_lossy().as_ref())?;
    server.set_value("ThreadingModel", &"Apartment")?;
    server.set_value(config::MENU_MARKER_VALUE, &config::MENU_MARKER_DATA)?;
    drop(server);

    for base in [
        r"Software\Classes\*\shell",
        r"Software\Classes\Directory\Background\shell",
    ] {
        let path = format!(r"{base}\{}", config::VERB_KEY);
        let (verb, _) = hkcu.create_subkey(&path).context("creating shell verb key")?;
        let _ = verb.delete_value("");
        verb.set_value("MUIVerb", &"转换为(&C)")?;
        verb.set_value(config::MENU_MARKER_VALUE, &config::MENU_MARKER_DATA)?;
        verb.set_value("MultiSelectModel", &"Single").ok();
        verb.set_value("ExplorerCommandHandler", &config::CLSID)?;
        drop(verb);
    }
    // Remove stale static menu trees from older releases (marker-guarded).
    cleanup_legacy_static_keys(&hkcu);
    Ok(())
}

#[cfg(windows)]
fn cleanup_legacy_static_keys(hkcu: &RegKey) {
    let root = format!(r"Software\Classes\{}.", config::MENU_MARKER_VALUE);
    let Ok(classes) = hkcu.open_subkey("Software\\Classes") else { return };
    for entry in classes.enum_keys().flatten() {
        if entry.starts_with(&root) {
            let _ = classes.delete_subkey_all(&entry);
        }
    }
}

/// Delete only keys that carry our ownership marker. Idempotent.
#[cfg(windows)]
pub fn uninstall_menu() -> Result<usize> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let mut removed = 0;
    let paths = [
        format!(r"Software\Classes\*\shell\{}", config::VERB_KEY),
        format!(r"Software\Classes\Directory\Background\shell\{}", config::VERB_KEY),
        format!(r"Software\Classes\CLSID\{}", config::CLSID),
    ];
    for path in paths {
        let Ok(key) = hkcu.open_subkey(&path) else { continue };
        let marker: String = key
            .get_value(config::MENU_MARKER_VALUE)
            .unwrap_or_default();
        drop(key);
        if marker == config::MENU_MARKER_DATA {
            hkcu.delete_subkey_all(&path)
                .with_context(|| format!("deleting {path}"))?;
            removed += 1;
        }
    }
    cleanup_legacy_static_keys(&hkcu);
    Ok(removed)
}

#[cfg(not(windows))]
pub fn register_menu(install_dir: &Path, cli: &Path, dll: &Path) -> Result<()> {
    let _ = (install_dir, cli, dll);
    bail!("menu registration is only supported on Windows")
}

#[cfg(not(windows))]
pub fn uninstall_menu() -> Result<usize> {
    Ok(0)
}

/// Optional, user-confirmed Explorer refresh. Uses shell notify — never kills
/// explorer.exe behind the user's back.
#[cfg(windows)]
pub fn refresh_explorer() {
    use windows_shim::SHChangeNotify;
    SHChangeNotify();
}

#[cfg(not(windows))]
pub fn refresh_explorer() {}

#[cfg(windows)]
mod windows_shim {
    // Declare the shell API directly to avoid adding the `windows` crate to
    // the installer. SHCNE_ASSOCCHANGED = 0x08000000, SHCNF_IDLIST = 0.
    #[link(name = "shell32")]
    extern "system" {
        #[link_name = "SHChangeNotify"]
        fn raw_sh_change_notify(event: i32, flags: u32, item1: *const u8, item2: *const u8);
    }

    #[allow(non_snake_case)]
    pub fn SHChangeNotify() {
        unsafe {
            raw_sh_change_notify(0x0800_0000, 0, std::ptr::null(), std::ptr::null());
        }
    }
}

/// Parse an install directory argument (relative paths resolve against CWD).
pub fn resolve_install_dir(value: &OsString) -> PathBuf {
    let path = PathBuf::from(value);
    if path.is_absolute() {
        path
    } else {
        std::env::current_dir()
            .unwrap_or_default()
            .join(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managed_entry_uses_install_dir() {
        let path = Path::new(r"C:\Users\me\AppData\Local\Programs\ffctx");
        assert_eq!(
            managed_entry_text(path),
            r"C:\Users\me\AppData\Local\Programs\ffctx\ffmpeg\bin"
        );
    }

    #[test]
    fn path_comparison_is_case_and_separator_insensitive() {
        assert!(same_path(
            r"C:\Apps\ffctx\ffmpeg\bin\",
            "c:/apps/ffctx/ffmpeg/bin"
        ));
        assert!(!same_path(r"C:\Apps\ffctx\ffmpeg\bin", r"C:\Apps\other\ffmpeg\bin"));
    }

    #[test]
    fn split_ignores_empty_components() {
        let parts: Vec<_> = split_semicolon("C:\\a;; D:\\b ;").collect();
        assert_eq!(parts, vec![r"C:\a", r"D:\b"]);
    }

    #[test]
    fn relative_install_dir_resolves() {
        let path = resolve_install_dir(&OsString::from("some/ffctx"));
        assert!(path.is_absolute());
        assert!(path.ends_with("some/ffctx"));
    }
}
