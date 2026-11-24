//! Output path planning. File paths are always kept as `PathBuf` and passed
//! to `Command` as individual arguments — never concatenated into a command
//! string. Directory names and file names are handled independently so a
//! malicious file name cannot inject arguments or escape its folder.

use std::path::{Component, Path, PathBuf};

/// Builds the default output path beside the input: `name.<format-ext>`.
pub fn default_output(input: &Path, extension: &str) -> Result<PathBuf, String> {
    let parent = input.parent().filter(|p| !p.as_os_str().is_empty());
    let stem = input
        .file_stem()
        .ok_or_else(|| format!("input '{}' has no file name", input.display()))?;
    // `with_extension` replaces the extension without ever interpreting the
    // file name as shell text.
    let file = Path::new(stem).with_extension(extension);
    Ok(match parent {
        Some(parent) => parent.join(file),
        None => file,
    })
}

/// Expands a user-supplied output path, creating parent directories. A path
/// ending in a separator (or naming an existing directory) is treated as a
/// directory and gets the default file name appended.
pub fn resolve_output(
    output: Option<&str>,
    input: &Path,
    extension: &str,
    overwrite: bool,
) -> Result<PathBuf, String> {
    let mut path = match output {
        Some(value) if value.trim().is_empty() => return Err("output path is empty".to_string()),
        Some(value) => {
            let candidate = PathBuf::from(value);
            let is_dir_hint = value.ends_with('/')
                || value.ends_with('\\')
                || candidate.is_dir();
            if is_dir_hint {
                default_output(&candidate.join("placeholder"), extension)?
                    .with_file_name(default_output(input, extension)?.file_name().ok_or("bad output name")?)
            } else {
                candidate
            }
        }
        None => default_output(input, extension)?,
    };

    // Normalize `.` components without resolving symlinks (no TOCTOU
    // surprises): path stays rooted where the user asked it to be.
    path = normalize(&path);
    ensure_parent_dir(&path)?;

    if path == input {
        return Err("output path must differ from input path".to_string());
    }
    if path.exists() && !overwrite {
        return Err(format!(
            "output '{}' already exists; pass --overwrite to replace it",
            path.display()
        ));
    }
    Ok(path)
}

/// Removes `.` components while preserving `..`, roots and prefixes.
pub fn normalize(path: &Path) -> PathBuf {
    let prefix = path
        .components()
        .find(|c| matches!(c, Component::Prefix(_) | Component::RootDir));
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::Prefix(prefix) if prefix.as_os_str() == "." => {}
            _ => out.push(component.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        return match prefix {
            Some(c) => PathBuf::from(c.as_os_str()),
            None => PathBuf::from("."),
        };
    }
    out
}

fn ensure_parent_dir(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("could not create output directory '{}': {e}", parent.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_output_sits_beside_input() {
        let input = Path::new("C:\\Videos\\my clip.mkv");
        let out = default_output(input, "mp4").unwrap();
        assert_eq!(out.to_string_lossy().replace('\\', "/"), "C:/Videos/my clip.mp4");
    }

    #[test]
    fn relative_input_stays_relative() {
        let out = default_output(Path::new("in.webm"), "mp3").unwrap();
        assert_eq!(out, PathBuf::from("in.mp3"));
    }

    #[test]
    fn shell_metacharacters_are_just_filename_bytes() {
        let input = Path::new("movie; rm -rf $HOME.mkv");
        let out = default_output(input, "mp4").unwrap();
        assert_eq!(out, PathBuf::from("movie; rm -rf $HOME.mp4"));
        assert_eq!(out.components().count(), 1);
        assert!(!out.to_string_lossy().contains('/'));
    }

    #[test]
    fn normalize_strips_dot_without_touching_parent_references() {
        let path = Path::new("a/./b/../c.mp4");
        let normalized = normalize(path);
        assert!(!normalized.components().any(|c| c == Component::CurDir));
        assert!(normalized.components().any(|c| c == Component::ParentDir));
    }

    #[test]
    fn explicit_output_keeps_its_name() {
        let out = resolve_output(
            Some("C:/exports/converted/out.mkv"),
            Path::new("C:/videos/in.mp4"),
            "mkv",
            true,
        )
        .unwrap();
        assert_eq!(out.to_string_lossy().replace('\\', "/"), "C:/exports/converted/out.mkv");
        assert!(out.parent().unwrap().is_dir());
        let _ = std::fs::remove_dir_all("C:/exports/converted");
    }
}
