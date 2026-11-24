//! ffmpeg download and extraction.
//!
//! Network work is delegated to Windows PowerShell (`Invoke-WebRequest` /
//! `Expand-Archive`) so the installer stays small and dependency-free. Every
//! call has a hard timeout. The chosen URL is derived from centralized
//! constants in `config.rs`; only HTTPS URLs from the two known hosts are
//! accepted, so a scraped page cannot redirect downloads to an arbitrary
//! server.

use crate::config;
use anyhow::{anyhow, bail, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Resolve a downloadable ffmpeg ZIP URL, preferring gyan.dev essentials.
///
/// The page parser accepts only version strings shaped like `N.N.N` and
/// builds the URL from a fixed template — no arbitrary URL is taken from
/// remote HTML. BtbN release JSON is parsed the same way: only the browser
/// `browser_download_url` of an allow-listed asset is used.
pub fn resolve_ffmpeg_zip_url(latest_json: &str, builds_html: &str) -> Result<String> {
    // gyan.dev: find the newest N.N.N-essentials_build.zip in the page.
    let mut best: Option<(u64, u64, u64, String)> = None;
    for piece in builds_html.split("-essentials_build.zip").skip(1) {
        // Only the N.N.N directly before the suffix is a release version.
        let tail = &piece[..piece.len().min(64)];
        let version = tail
            .rsplit(|c: char| !(c.is_ascii_digit() || c == '.'))
            .find(|token| {
                let parts: Vec<&str> = token.split('.').collect();
                parts.len() == 3
                    && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            });
        let Some(version) = version else { continue };
        let parts: Vec<&str> = version.split('.').collect();
        let (major, minor, patch): (u64, u64, u64) =
            match (parts[0].parse(), parts[1].parse(), parts[2].parse()) {
                (Ok(a), Ok(b), Ok(c)) => (a, b, c),
                _ => continue,
            };
        if best.as_ref().is_none_or(|(a, b, c, _)| (major, minor, patch) > (*a, *b, *c)) {
            best = Some((major, minor, patch, version.to_string()));        }
    }
    if let Some((_, _, _, version)) = best {
        return Ok(config::GYAN_ZIP_TEMPLATE.replace("{version}", &version));
    }

    // Fallback: BtbN GitHub release API. Parse one asset object at a time;
    // only a static win64 GPL zip on the allow-listed host is accepted.
    for object in json_objects(latest_json) {
        let Some(name) = json_string_value(object, "name") else { continue };
        if !name.starts_with("ffmpeg-")
            || !name.contains(config::BTBN_ASSET_HINT)
            || name.contains("-shared")
            || !name.ends_with(".zip")
        {
            continue;
        }
        if let Some(url) = json_string_value(object, "browser_download_url") {
            return Ok(url.to_string());
        }
    }
    bail!("could not locate a trusted ffmpeg ZIP on gyan.dev or BtbN GitHub releases")
}

/// Yield brace-delimited JSON objects, respecting quoted braces/commas.
fn json_objects(json: &str) -> Vec<&str> {
    fn scan<'a>(bytes: &'a [u8], out: &mut Vec<&'a str>) {
        let mut depth = 0usize;
        let mut start = 0usize;
        let mut in_string = false;
        let mut escaped = false;
        for (index, &byte) in bytes.iter().enumerate() {
            if depth == 0 {
                if byte == b'{' {
                    depth = 1;
                    start = index;
                }
                continue;
            }
            if in_string {
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == b'"' {
                    in_string = false;
                }
                continue;
            }
            match byte {
                b'"' => in_string = true,
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        if let Ok(text) = std::str::from_utf8(&bytes[start..=index]) {
                            out.push(text);
                            scan(&bytes[start + 1..index], out);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut objects = Vec::new();
    scan(json.as_bytes(), &mut objects);
    objects
}

fn json_string_value<'a>(object: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\"");
    let start = object.find(&needle)? + needle.len();
    let rest = &object[start..];
    let colon = rest.find(':')?;
    let rest = rest[colon + 1..].trim_start();
    if !rest.starts_with('"') {
        return None;
    }
    let rest = &rest[1..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

/// Reject anything but HTTPS URLs on the two known ffmpeg hosts.
fn assert_trusted_url(url: &str) -> Result<()> {
    let allowed = [
        "https://www.gyan.dev/ffmpeg/builds/packages/",
        "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/",
        "https://github.com/BtbN/FFmpeg-Builds/releases/download/",
    ];
    if !allowed.iter().any(|prefix| url.starts_with(prefix))
        || url.contains('"')
        || url.contains('\'')
        || url.contains('`')
        || url.contains('\n')
    {
        bail!("refusing untrusted ffmpeg download URL: {url}");
    }
    Ok(())
}

/// Fetch a text resource with a bounded timeout and a small size cap.
pub fn fetch_text(url: &str, timeout_secs: u64, max_bytes: usize) -> Result<String> {
    assert_trusted_or_info_url(url)?;
    let ps = format!(
        "$ErrorActionPreference='Stop'; \
         $c=New-Object System.Net.Http.HttpClient; \
         $c.Timeout=[TimeSpan]::FromSeconds({timeout_secs}); \
         $c.DefaultRequestHeaders.UserAgent.ParseAdd('ffctx-setup/1.0'); \
         $r=$c.GetAsync('{url}').GetAwaiter().GetResult(); \
         $r.EnsureSuccessStatusCode() | Out-Null; \
         $b=$r.Content.ReadAsByteArrayAsync().GetAwaiter().GetResult(); \
         if ($b.Length -gt {max_bytes}) {{ throw 'response too large' }}; \
         [Text.Encoding]::UTF8.GetString($b)"
    );
    let output = powershell(&ps)?;
    Ok(String::from_utf8(output.stdout).context("remote text was not UTF-8")?)
}

/// Informational pages live on the gyan.dev builds host (allowed for GET).
fn assert_trusted_or_info_url(url: &str) -> Result<()> {
    if url == config::GYAN_BUILDS_PAGE || url == config::BTBN_RELEASE_API {
        return Ok(());
    }
    assert_trusted_url(url)
}

/// Download a ZIP to a temporary file, then extract to `install_dir\ffmpeg`.
pub fn download_and_extract(url: &str, install_dir: &Path) -> Result<()> {
    assert_trusted_url(url)?;
    let ffmpeg_dir = install_dir.join(config::FFMPEG_DIR);
    let staging = install_dir.join("ffmpeg-download");
    let zip_path = install_dir.join("ffmpeg-download.zip");
    let _ = fs::remove_dir_all(&staging);
    let _ = fs::remove_file(&zip_path);
    fs::create_dir_all(&staging).context("creating download staging directory")?;

    let ps = format!(
        "$ErrorActionPreference='Stop'; \
         $ProgressPreference='SilentlyContinue'; \
         $c=New-Object System.Net.Http.HttpClient; \
         $c.Timeout=[TimeSpan]::FromSeconds({secs}); \
         $c.DefaultRequestHeaders.UserAgent.ParseAdd('ffctx-setup/1.0'); \
         $r=$c.GetAsync('{url}',[System.Net.Http.HttpCompletionOption]::ResponseHeadersRead).GetAwaiter().GetResult(); \
         $r.EnsureSuccessStatusCode() | Out-Null; \
         $s=$r.Content.ReadAsStreamAsync().GetAwaiter().GetResult(); \
         $f=[IO.File]::Create('{zip}'); try {{ $s.CopyTo($f) }} finally {{ $f.Dispose(); $s.Dispose(); $r.Dispose(); $c.Dispose() }}; \
         Expand-Archive -LiteralPath '{zip}' -DestinationPath '{staging}' -Force"
    , secs = config::DOWNLOAD_TIMEOUT_SECS,
      url = ps_quote(url)?,
      zip = ps_path(&zip_path)?,
      staging = ps_path(&staging)?);
    powershell(&ps).context("downloading/extracting ffmpeg (check network connection and disk space)")?;

    // Find the extracted bin folder (release archives use one top-level dir).
    let bin_dir = find_extracted_bin(&staging)
        .ok_or_else(|| anyhow!("ffmpeg ZIP did not contain a bin directory with ffmpeg.exe/ffprobe.exe"))?;
    fs::create_dir_all(&ffmpeg_dir).context("creating ffmpeg install directory")?;
    // Install into a clean ffmpeg dir; existing files there belong to a
    // previous failed install of ours, not to the user's other ffmpeg.
    if ffmpeg_dir.exists() {
        fs::remove_dir_all(&ffmpeg_dir).context("clearing previous ffmpeg directory")?;
    }
    fs::create_dir_all(&ffmpeg_dir)?;
    for name in [config::FFMPEG_EXE, config::FFPROBE_EXE] {
        let source = bin_dir.join(name);
        if !source.is_file() {
            bail!("downloaded archive is missing {name}");
        }
        fs::copy(&source, ffmpeg_dir.join(name))
            .with_context(|| format!("installing {name}"))?;
    }
    let _ = fs::remove_dir_all(&staging);
    let _ = fs::remove_file(&zip_path);
    Ok(())
}

fn find_extracted_bin(root: &Path) -> Option<PathBuf> {
    if root.join(config::FFMPEG_EXE).is_file() && root.join(config::FFPROBE_EXE).is_file() {
        return Some(root.to_path_buf());
    }
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            if path.join(config::FFMPEG_EXE).is_file() && path.join(config::FFPROBE_EXE).is_file() {
                return Some(path);
            }
            stack.push(path);
        }
    }
    None
}

/// Invoke PowerShell with a bounded overall timeout and no visible window.
/// The script is passed through a UTF-8 response file to avoid the Windows
/// command-line length limit for long install paths.
fn powershell(script: &str) -> Result<std::process::Output> {
    let script_path = std::env::temp_dir().join(format!("ffctx-setup-{}.ps1", std::process::id()));
    fs::write(&script_path, script).context("writing temporary PowerShell script")?;
    let result = powershell_invoke(&script_path);
    let _ = fs::remove_file(&script_path);
    result
}

fn powershell_invoke(script_path: &Path) -> Result<std::process::Output> {
    #[cfg(windows)]
    let command = {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new("powershell.exe");
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        command
    };
    #[cfg(not(windows))]
    let command = Command::new("powershell.exe");

    let mut command = command;
    let mut child = command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(script_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("starting PowerShell (required for HTTPS download and ZIP extraction)")?;
    // std::process::Child has no wait_timeout; a watchdog kills a hung call.
    let deadline = std::time::Instant::now()
        + std::time::Duration::from_secs(config::DOWNLOAD_TIMEOUT_SECS + 60);
    loop {
        match child.try_wait().context("polling PowerShell")? {
            Some(status) => {
                let output = child.wait_with_output().context("reading PowerShell output")?;
                if !status.success() {
                    let message = String::from_utf8_lossy(&output.stderr);
                    bail!("PowerShell failed: {}", message.trim());
                }
                return Ok(output);
            }
            None if std::time::Instant::now() >= deadline => {
                let _ = child.kill();
                bail!(
                    "PowerShell timed out after {} seconds",
                    config::DOWNLOAD_TIMEOUT_SECS + 60
                );
            }
            None => std::thread::sleep(std::time::Duration::from_millis(100)),
        }
    }
}

/// Quote a string for PowerShell single-quoted syntax.
fn ps_quote(value: &str) -> Result<String> {
    if value.contains('\'') || value.contains('\n') {
        bail!("unsafe value for PowerShell: {value}");
    }
    Ok(format!("'{value}'"))
}

/// Quote a path for PowerShell single-quoted syntax.
fn ps_path(path: &Path) -> Result<String> {
    let text = path.to_string_lossy();
    if text.contains('\'') || text.contains('\n') {
        bail!("install path contains unsupported characters: {text}");
    }
    Ok(format!("'{text}'"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_newest_gyan_version() {
        let html = r#"<a href="https://www.gyan.dev/ffmpeg/builds/packages/ffmpeg-7.1-essentials_build.zip">7.1</a>
                      <a href=".../ffmpeg-9.0.2-essentials_build.zip">9.0.2</a>
                      <a href=".../ffmpeg-8.0.1-essentials_build.zip">8.0.1</a>"#;
        let url = resolve_ffmpeg_zip_url("", html).unwrap();
        assert_eq!(
            url,
            "https://www.gyan.dev/ffmpeg/builds/packages/ffmpeg-9.0.2-essentials_build.zip"
        );
    }

    #[test]
    fn ignores_malformed_versions() {
        let html = r"ffmpeg-abc-essentials_build.zip ffmpeg-9.0.2.1-essentials_build.zip";
        assert!(resolve_ffmpeg_zip_url("", html).is_err());
    }

    #[test]
    fn parses_btbn_asset_url() {
        let json = r#"{"assets":[{"browser_download_url":"https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip","name":"ffmpeg-master-latest-win64-gpl.zip","size":1}]}"#;
        let url = resolve_ffmpeg_zip_url(json, "").unwrap();
        assert!(url.ends_with("ffmpeg-master-latest-win64-gpl.zip"));
    }

    #[test]
    fn rejects_untrusted_download_hosts() {
        assert!(assert_trusted_url("https://evil.example/ffmpeg.zip").is_err());
        assert!(assert_trusted_url("http://www.gyan.dev/ffmpeg/builds/packages/x.zip").is_err());
        assert!(assert_trusted_url("https://www.gyan.dev/ffmpeg/builds/packages/ok.zip").is_ok());
        assert!(assert_trusted_url("https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/latest/x.zip").is_ok());
    }

    #[test]
    fn ps_quote_rejects_injection() {
        assert!(ps_quote("x'; Remove-Item C:\\ -Recurse").is_err());
        assert_eq!(ps_quote("C:\\Apps\\ffctx").unwrap(), "'C:\\Apps\\ffctx'");
    }
}
