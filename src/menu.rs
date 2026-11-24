//! Windows Explorer context-menu registration for `ffctx`.
//!
//! Only HKCU is touched, so installation never needs elevation.  The layout
//! follows Microsoft's `ExtendedSubCommandsKey` pattern: a parent verb with
//! an empty default value owns an `ExtendedSubCommandsKey\shell` tree of
//! child verbs.  We nest that pattern twice to get three levels:
//!
//! ```text
//! 转换为
//!   └─ MP4                      (direct command: closest quality)
//!        └─ ExtendedSubCommandsKey\shell
//!             ├─ 最接近原始质量
//!             ├─ 低质量
//!             ├─ 中等质量
//!             └─ 高质量
//! ```
//!
//! Some Explorer versions ignore nested cascades.  For that reason every
//! format verb also has its own `command` value, so clicking the format
//! item directly always converts with the default `closest` quality.

use anyhow::{anyhow, bail, Context, Result};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The single verb key we own under `*\shell` and `Directory\Background\shell`.
pub const VERB_KEY: &str = "FFContextConverter.ConvertTo";
/// Marker value storing the installer version, used to recognize our keys.
pub const MARKER_VALUE: &str = "FFContextConverter";
pub const MARKER_DATA: &str = "ffctx-menu-v1";

/// Formats exposed in the menu.  The first field is the CLI argument passed
/// to `ffctx convert`; the second is the display label.
pub const FORMATS: &[(&str, &str)] = &[
    ("mp4", "MP4"),
    ("mkv", "MKV"),
    ("webm", "WebM"),
    ("mp3", "MP3"),
    ("m4a", "M4A"),
    ("flac", "FLAC"),
    ("wav", "WAV"),
    ("ogg", "OGG"),
];

/// Qualities exposed in the nested menu.  `closest` is also the implicit
/// quality used when the format entry itself is clicked.
pub const QUALITIES: &[(&str, &str)] = &[
    ("closest", "最接近原始质量"),
    ("low", "低质量"),
    ("medium", "中等质量"),
    ("high", "高质量"),
];
pub const DEFAULT_QUALITY: &str = "closest";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    User,
}

impl Scope {
    fn parse(value: &str) -> Result<Self> {
        match value.to_ascii_lowercase().as_str() {
            "user" => Ok(Self::User),
            other => bail!("unsupported scope '{other}' (v1 supports only 'user')"),
        }
    }
}

/// Full HKCU subkey path for the file-right-click (`*\shell`) verb.
pub fn file_verb_path(scope: Scope) -> String {
    match scope {
        Scope::User => format!(r"Software\Classes\*\shell\{VERB_KEY}"),
    }
}

/// Full HKCU subkey path for the directory-background-right-click verb.
pub fn background_verb_path(scope: Scope) -> String {
    match scope {
        Scope::User => format!(r"Software\Classes\Directory\Background\shell\{VERB_KEY}"),
    }
}

/// Path of the nested verb tree that holds per-format subcommands.
pub fn format_subcommands_path(scope: Scope) -> String {
    format!(r"{}\ExtendedSubCommandsKey\shell", file_verb_path(scope))
}

/// Path of one format verb under the nested tree.
pub fn format_verb_path(scope: Scope, format: &str) -> String {
    format!(r"{}\{}", format_subcommands_path(scope), format)
}

/// Path of the second nested tree that holds per-quality subcommands.
pub fn quality_subcommands_path(scope: Scope, format: &str) -> String {
    format!(r"{}\ExtendedSubCommandsKey\shell", format_verb_path(scope, format))
}

/// Path of one quality verb under the second nested tree.
pub fn quality_verb_path(scope: Scope, format: &str, quality: &str) -> String {
    format!(r"{}\{}", quality_subcommands_path(scope, format), quality)
}

/// Build the command line Explorer will execute.
///
/// The executable is always quoted, and `%1` is passed through as a single
/// quoted argument.  `--%` stops the command-line parser from interpreting
/// anything in the remaining arguments.  Explorer substitutes `%1` with the
/// selected file path (and keeps our quotes); a path containing `"` cannot
/// occur on Windows, so this form is not injectable.
pub fn command_line(exe: &Path, format: &str, quality: &str) -> String {
    let exe = exe.to_string_lossy();
    format!("\"{exe}\" convert --% \"%1\" {format} {quality}")
}

/// Parse installer arguments.  Accepts `--exe <path>`, `--scope <scope>` and
/// `--directory-background`; unknown flags and missing values are errors.
fn parse_install_args(args: &[OsString]) -> Result<(Option<PathBuf>, Scope, bool)> {
    let mut exe = None;
    let mut scope = Scope::User;
    let mut background = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.to_string_lossy().as_ref() {
            "--exe" => {
                let value = iter.next().ok_or_else(|| anyhow!("--exe requires a path"))?;
                exe = Some(PathBuf::from(value));
            }
            "--scope" => {
                let value = iter.next().ok_or_else(|| anyhow!("--scope requires a value"))?;
                scope = Scope::parse(&value.to_string_lossy())?;
            }
            "--directory-background" => background = true,
            other => bail!("unknown install-menu option: {other}"),
        }
    }
    Ok((exe, scope, background))
}

fn parse_uninstall_args(args: &[OsString]) -> Result<Scope> {
    let mut scope = Scope::User;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.to_string_lossy().as_ref() {
            "--scope" => {
                let value = iter.next().ok_or_else(|| anyhow!("--scope requires a value"))?;
                scope = Scope::parse(&value.to_string_lossy())?;
            }
            other => bail!("unknown uninstall-menu option: {other}"),
        }
    }
    Ok(scope)
}

/// Resolve the executable to write into the registry.  `--exe` wins;
/// otherwise `std::env::current_exe()` gives us this binary's absolute path.
fn resolve_exe(override_path: Option<PathBuf>) -> Result<PathBuf> {
    let path = match override_path {
        Some(path) => path,
        None => std::env::current_exe().context("cannot determine current executable")?,
    };
    let path = if path.is_absolute() {
        path
    } else {
        std::env::current_dir()
            .context("cannot determine current directory")?
            .join(path)
    };
    Ok(path)
}

/// Entry point for `ffctx install-menu`.
pub fn run_install_command(args: &[OsString]) -> Result<()> {
    let (exe, scope, background) = parse_install_args(args)?;
    let exe = resolve_exe(exe)?;
    #[cfg(windows)]
    {
        registry::install(&exe, scope, background)?;
        println!("Installed ffctx context menu for {exe:?} (HKCU only).");
        if background {
            println!("Directory background menu enabled.");
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (exe, scope, background);
        bail!("install-menu is supported only on Windows")
    }
}

/// Entry point for `ffctx uninstall-menu`.
pub fn run_uninstall_command(args: &[OsString]) -> Result<()> {
    let scope = parse_uninstall_args(args)?;
    #[cfg(windows)]
    {
        registry::uninstall(scope)?;
        println!("Removed ffctx context menu (HKCU only).");
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = scope;
        bail!("uninstall-menu is supported only on Windows")
    }
}

/// Combined entry point used by the CLI dispatcher.
pub fn run_menu_command(args: &[OsString]) -> Result<()> {
    let subcommand = args
        .first()
        .ok_or_else(|| anyhow!("missing menu subcommand"))?
        .to_string_lossy();
    let rest = &args[1..];
    match subcommand.as_ref() {
        "install-menu" => run_install_command(rest),
        "uninstall-menu" => run_uninstall_command(rest),
        other => bail!("unknown menu subcommand: {other}"),
    }
}

#[cfg(windows)]
mod registry {
    use super::*;
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    /// Root for the full HKCU-relative paths returned by `file_verb_path`
    /// and `background_verb_path`.  These paths already include
    /// `Software\Classes`; opening `Software\Classes` here as well would
    /// create a doubled `Software\Classes\Software\Classes\...` key.
    fn classes_root() -> RegKey {
        RegKey::predef(HKEY_CURRENT_USER)
    }

    /// Create a verb key with a localized label and an empty default value.
    /// An empty default is required for cascading menus; giving the parent a
    /// command would turn it into a normal leaf verb.
    fn verb_key(root: &RegKey, path: &str, label: &str, command: Option<&str>) -> Result<()> {
        let (key, _) = root.create_subkey(path).with_context(|| format!("creating {path}"))?;
        key.set_value("MUIVerb", &label)
            .with_context(|| format!("setting MUIVerb on {path}"))?;
        key.set_value(MARKER_VALUE, &MARKER_DATA)
            .with_context(|| format!("marking {path} as ours"))?;
        key.set_value("MultiSelectModel", &"Single")
            .with_context(|| format!("setting MultiSelectModel on {path}"))?;
        if let Some(command) = command {
            let (cmd_key, _) = key
                .create_subkey("command")
                .with_context(|| format!("creating {path}\\command"))?;
            cmd_key
                .set_value("", &command)
                .with_context(|| format!("setting command on {path}"))?;
            drop(cmd_key);
        } else {
            let _ = key.delete_subkey("command");
        }
        // Drop the parent handle before the caller reopens this key; leaving
        // it open can make later writes fail with ERROR_ACCESS_DENIED.
        drop(key);
        Ok(())
    }

    /// Recursively remove a key only if it carries our marker value.
    /// This makes uninstall idempotent and prevents deleting keys owned by
    /// another application that happen to use the same name.
    fn remove_owned_key(root: &RegKey, path: &str) -> Result<bool> {
        let Ok(key) = root.open_subkey(path) else {
            return Ok(false);
        };
        let marker: String = key.get_value(MARKER_VALUE).unwrap_or_default();
        if marker != MARKER_DATA {
            return Ok(false);
        }
        for child in key.enum_keys().flatten() {
            let child_path = format!("{path}\\{child}");
            let _ = remove_owned_key(root, &child_path);
        }
        drop(key);
        match root.delete_subkey_all(path) {
            Ok(()) => Ok(true),
            Err(error) if error.raw_os_error() == Some(2) => Ok(false),
            Err(error) => Err(error).with_context(|| format!("deleting {path}")),
        }
    }

    /// Write the whole menu tree for one registration root (`*\shell` or
    /// `Directory\Background\shell`).
    fn install_at(root: &RegKey, parent_path: &str, exe: &Path) -> Result<()> {
        // Parent "转换为" menu: no default command, owns the format cascade.
        let (parent, _) = root
            .create_subkey(parent_path)
            .with_context(|| format!("creating {parent_path}"))?;
        // Cascade parents must have NO default value (not even an empty
        // REG_SZ).  Setting an empty default and then adding subkeys marks the
        // key for deletion on Windows (ERROR_KEY_DELETED / ERROR_ACCESS_DENIED).
        parent
            .set_value("MUIVerb", &"转换为(&C)")
            .with_context(|| format!("labeling {parent_path}"))?;
        parent
            .set_value(MARKER_VALUE, &MARKER_DATA)
            .with_context(|| format!("marking {parent_path}"))?;
        drop(parent);

        // First cascade level: formats.  Each format has a direct command so
        // clicking it (without expanding the quality submenu) converts with
        // the default `closest` quality, even where nested cascades fail.
        let formats_path = format!(r"{parent_path}\ExtendedSubCommandsKey\shell");
        let (formats_key, _) = root.create_subkey(&formats_path)?;
        drop(formats_key);

        for &(format, label) in FORMATS {
            let format_path = format!(r"{formats_path}\{format}");
            verb_key(
                root,
                &format_path,
                label,
                Some(&command_line(exe, format, DEFAULT_QUALITY)),
            )?;

            // Second cascade level: qualities.  Nested
            // ExtendedSubCommandsKey gives Explorer a format -> quality menu
            // on versions that support nested static cascades.
            let qualities_path = format!(r"{format_path}\ExtendedSubCommandsKey\shell");
            let (qualities_key, _) = root.create_subkey(&qualities_path)?;
            drop(qualities_key);

            for &(quality, quality_label) in QUALITIES {
                let quality_path = format!(r"{qualities_path}\{quality}");
                verb_key(
                    root,
                    &quality_path,
                    quality_label,
                    Some(&command_line(exe, format, quality)),
                )?;
            }
        }
        Ok(())
    }

    pub(super) fn install(exe: &Path, scope: Scope, background: bool) -> Result<()> {
        let root = classes_root();
        install_at(&root, &file_verb_path(scope), exe)?;
        if background {
            install_at(&root, &background_verb_path(scope), exe)?;
        }
        Ok(())
    }

    pub(super) fn uninstall(scope: Scope) -> Result<()> {
        let root = classes_root();
        for path in [file_verb_path(scope), background_verb_path(scope)] {
            remove_owned_key(&root, &path)?;
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const TEST_ROOT: &str = r"Software\Classes\FFContextConverterTest";

        /// Create a unique root for each test invocation so parallel tests
        /// never share registry keys.
        fn test_root() -> (RegKey, String) {
            let base = RegKey::predef(HKEY_CURRENT_USER);
            let unique = format!(
                r"{TEST_ROOT}\{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            );
            let key = base.create_subkey(&unique).unwrap().0;
            (key, unique)
        }

        fn cleanup(unique: &str) {
            let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(unique);
        }

        #[test]
        fn install_uses_full_hkcu_paths() {
            // Regression: install once wrote to
            // Software\Classes\Software\Classes\... because classes_root()
            // was opened at Software\Classes while the path helpers already
            // contain that prefix. install_at must treat paths as
            // HKCU-relative, exactly like production classes_root().
            let exe = Path::new(r"C:\tools\ffctx.exe");
            let (_, unique) = test_root();
            let path = file_verb_path(Scope::User).replacen(r"Software\Classes", &unique, 1);
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            install_at(&hkcu, &path, exe).unwrap();
            let command: String = hkcu
                .open_subkey(format!(r"{path}\ExtendedSubCommandsKey\shell\mp4\command"))
                .unwrap()
                .get_value("")
                .unwrap();
            assert_eq!(command, command_line(exe, "mp4", DEFAULT_QUALITY));
            cleanup(&unique);
        }

        #[test]
        fn write_read_and_delete_owned_key() {
            let (root, unique) = test_root();
            let path = r"owned";
            let key = root.create_subkey(path).unwrap().0;
            key.set_value(MARKER_VALUE, &MARKER_DATA).unwrap();
            key.set_value("MUIVerb", &"test").unwrap();

            let reopened = root.open_subkey(path).unwrap();
            let marker: String = reopened.get_value(MARKER_VALUE).unwrap();
            assert_eq!(marker, MARKER_DATA);
            drop(reopened);

            assert!(remove_owned_key(&root, path).unwrap());
            assert!(root.open_subkey(path).is_err());
            // Idempotent: a second uninstall is a no-op.
            assert!(!remove_owned_key(&root, path).unwrap());
            cleanup(&unique);
        }

        #[test]
        fn refuses_to_delete_unowned_key() {
            let (root, unique) = test_root();
            let path = r"foreign";
            root.create_subkey(path).unwrap().0.set_value("X", &1u32).unwrap();
            assert!(!remove_owned_key(&root, path).unwrap());
            assert!(root.open_subkey(path).is_ok());
            cleanup(&unique);
        }

        #[test]
        fn install_and_uninstall_full_tree() {
            let exe = Path::new(r"C:\Program Files\ffctx\ffctx.exe");
            let (root, unique) = test_root();
            // Install into a subkey of the unique temporary root so nothing
            // touches the real menu registration.
            let parent = r"menu";
            install_at(&root, parent, exe).unwrap();
            let quality = format!(
                r"{parent}\ExtendedSubCommandsKey\shell\mp4\ExtendedSubCommandsKey\shell\high"
            );
            let key = root.open_subkey(&format!(r"{quality}\command")).unwrap();
            let command: String = key.get_value("").unwrap();
            assert_eq!(command, command_line(exe, "mp4", "high"));
            drop(key);

            // Every format has a direct closest-quality command and all four
            // quality children with the right command lines.
            for &(format, _) in FORMATS {
                let direct: String = root
                    .open_subkey(format!(r"{parent}\ExtendedSubCommandsKey\shell\{format}\command"))
                    .unwrap()
                    .get_value("")
                    .unwrap();
                assert_eq!(direct, command_line(exe, format, DEFAULT_QUALITY));
                for &(quality, _) in QUALITIES {
                    let line: String = root
                        .open_subkey(format!(
                            r"{parent}\ExtendedSubCommandsKey\shell\{format}\ExtendedSubCommandsKey\shell\{quality}\command"
                        ))
                        .unwrap()
                        .get_value("")
                        .unwrap();
                    assert_eq!(line, command_line(exe, format, quality));
                }
            }

            assert!(remove_owned_key(&root, &parent).unwrap());
            assert!(root.open_subkey(&parent).is_err());
            assert!(!remove_owned_key(&root, &parent).unwrap());
            cleanup(&unique);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_paths_are_stable() {
        assert_eq!(
            file_verb_path(Scope::User),
            format!(r"Software\Classes\*\shell\{VERB_KEY}")
        );
        assert_eq!(
            background_verb_path(Scope::User),
            format!(r"Software\Classes\Directory\Background\shell\{VERB_KEY}")
        );
        assert_eq!(
            quality_verb_path(Scope::User, "mp4", "high"),
            format!(
                r"Software\Classes\*\shell\{VERB_KEY}\ExtendedSubCommandsKey\shell\mp4\ExtendedSubCommandsKey\shell\high"
            )
        );
    }

    #[test]
    fn command_line_quotes_exe_and_input() {
        let line = command_line(Path::new(r"C:\Program Files\ffctx\ffctx.exe"), "mkv", "low");
        assert_eq!(
            line,
            r#""C:\Program Files\ffctx\ffctx.exe" convert --% "%1" mkv low"#
        );
    }

    #[test]
    fn parse_install_args_rejects_bad_input() {
        let args = [OsString::from("--exe")];
        assert!(parse_install_args(&args).is_err());
        let args = [OsString::from("--scope"), OsString::from("machine")];
        assert!(parse_install_args(&args).is_err());
    }
}
