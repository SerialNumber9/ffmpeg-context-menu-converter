//! ffctx installer — console wizard, no elevation required.
//!
//! Pages: welcome -> PATH check -> (mandatory ffmpeg if missing) -> install
//! location -> install -> completion. Non-Windows builds are testable: all
//! registry effects are cfg(windows), but the flow and parsers are shared.

mod config;
mod ffmpeg;
mod registry;

use anyhow::{anyhow, bail, Context, Result};
use std::ffi::OsString;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InstallMode {
    Wizard,
    Uninstall,
    Help,
}

#[derive(Debug, Clone)]
struct Options {
    mode: InstallMode,
    install_dir: Option<PathBuf>,
    source_dir: Option<PathBuf>,
    no_ffmpeg_download: bool,
    directory_background: bool,
}

fn default_options() -> Options {
    Options {
        mode: InstallMode::Wizard,
        install_dir: None,
        source_dir: None,
        no_ffmpeg_download: false,
        directory_background: true,
    }
}

fn main() {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match parse_args(&args) {
        Ok(options) => {
            if let Err(error) = run(options) {
                eprintln!();
                eprintln!("ffctx-setup: 安装失败：{error:#}");
                std::process::exit(1);
            }
        }
        Err(error) => {
            eprintln!("ffctx-setup: {error}");
            print_help();
            std::process::exit(2);
        }
    }
}

fn print_help() {
    println!(
        "ffctx-setup — 安装 ffctx CLI、资源管理器右键菜单和（必要时）ffmpeg\n\
         \n\
         用法:\n\
           ffctx-setup                          交互式安装向导\n\
           ffctx-setup --dir <path>             指定安装目录（脚本安装，无需交互）\n\
           ffctx-setup --source <path>          已发布 ffctx.exe/DLL 的源目录\n\
           ffctx-setup --no-ffmpeg-download     脚本安装时禁止下载（仅在 ffmpeg 已在 PATH 时可用）\n\
           ffctx-setup uninstall [路径]          卸载菜单、注册表中我们添加的 PATH 条目\n\
           ffctx-setup help\n\
         \n\
         默认安装目录: %LOCALAPPDATA%\\Programs\\ffctx\n\
         自定义路径示例: ffctx-setup --dir D:\\Apps\\ffctx"
    );
}

fn parse_args(args: &[OsString]) -> Result<Options> {
    let mut options = default_options();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.to_string_lossy().as_ref() {
            "help" | "--help" | "-h" => options.mode = InstallMode::Help,
            "uninstall" => {
                options.mode = InstallMode::Uninstall;
                if let Some(value) = iter.next() {
                    options.install_dir = Some(registry::resolve_install_dir(value));
                }
            }
            "--dir" => {
                let value = iter.next().ok_or_else(|| anyhow!("--dir requires a path"))?;
                options.install_dir = Some(registry::resolve_install_dir(value));
            }
            "--source" => {
                let value = iter.next().ok_or_else(|| anyhow!("--source requires a path"))?;
                options.source_dir = Some(registry::resolve_install_dir(value));
            }
            "--no-ffmpeg-download" => options.no_ffmpeg_download = true,
            "--no-directory-background" => options.directory_background = false,
            other => bail!("unrecognized option: {other}"),
        }
    }
    Ok(options)
}

fn run(options: Options) -> Result<()> {
    match options.mode {
        InstallMode::Help => {
            print_help();
            Ok(())
        }
        InstallMode::Uninstall => run_uninstall(options.install_dir),
        InstallMode::Wizard => run_install(options),
    }
}

// ---------------------------------------------------------------------------
// Welcome + PATH check pages
// ---------------------------------------------------------------------------

fn print_welcome() {
    println!("=== ffctx 安装程序 ===");
    println!();
    println!("ffctx 是一个轻量的音视频格式转换工具：在资源管理器右键菜单中选择");
    println!("目标格式和质量，即可调用本机 ffmpeg 完成转换。");
    println!("本安装程序不需要管理员权限，只写入当前用户目录和 HKCU 注册表。");
    println!();
}

/// Decide whether ffmpeg installation is required. The flag may only be
/// auto-checked when PATH is incomplete; a false result can never bypass the
/// mandatory gate.
fn ffmpeg_required(status: &registry::ToolStatus, install_ffmpeg: bool) -> bool {
    !status.complete() && install_ffmpeg
}

fn check_path_page(status: &registry::ToolStatus) -> bool {
    println!("--- 第 2 步：检测 ffmpeg / ffprobe (PATH) ---");
    if let Some(path) = &status.ffmpeg {
        println!("  ffmpeg : 已找到 {}", path.display());
    } else {
        println!("  ffmpeg : 未在 PATH 中找到");
    }
    if let Some(path) = &status.ffprobe {
        println!("  ffprobe: 已找到 {}", path.display());
    } else {
        println!("  ffprobe: 未在 PATH 中找到");
    }
    if status.complete() {
        println!("已检测到本机 ffmpeg，可以跳过安装 ffmpeg。");
        true
    } else {
        println!("PATH 中缺少 ffmpeg 或 ffprobe。");
        println!("  [x] 下载并安装 ffmpeg 到应用目录并添加到用户 PATH （必选，无法取消）");
        false
    }
}

fn install_dir_page() -> Result<PathBuf> {
    let default = config::default_install_dir();
    println!("--- 第 3 步：选择安装目录 ---");
    println!("默认安装到当前用户的 C 盘目录，无需管理员权限：");
    println!("  {}", default.display());
    println!("也可以输入自定义路径，例如 {}：", config::OWNER_CUSTOM_INSTALL_DIR);
    let answer = prompt_line("直接回车使用默认值，或输入完整路径: ")?;
    let path = if answer.is_empty() {
        default
    } else {
        registry::resolve_install_dir(&OsString::from(answer))
    };
    Ok(path)
}

fn prompt_line(prompt: &str) -> Result<String> {
    print!("{prompt}");
    io::stdout().flush().context("flushing prompt")?;
    let mut line = String::new();
    io::stdin()
        .lock()
        .read_line(&mut line)
        .context("reading user input")?;
    Ok(line.trim().to_string())
}

fn prompt_yes_no(prompt: &str, default_yes: bool) -> Result<bool> {
    let hint = if default_yes { "Y/n" } else { "y/N" };
    let answer = prompt_line(&format!("{prompt} [{hint}]: "))?;
    Ok(match answer.to_ascii_lowercase().as_str() {
        "y" | "yes" => true,
        "n" | "no" => false,
        "" => default_yes,
        other => bail!("invalid answer: {other}"),
    })
}

// ---------------------------------------------------------------------------
// Install page
// ---------------------------------------------------------------------------

fn run_install(options: Options) -> Result<()> {
    print_welcome();

    let status = registry::detect_tools();
    let ffmpeg_missing = !check_path_page(&status);

    // In scripted mode the caller cannot check a box; a missing tool implies
    // mandatory download unless the caller explicitly forbade it. The shared
    // helper is the single gate: a false flag can never bypass installation.
    let needs_ffmpeg = if ffmpeg_missing {
        if !ffmpeg_required(&status, !options.no_ffmpeg_download) {
            bail!("PATH 中缺少 ffmpeg/ffprobe，但指定了 --no-ffmpeg-download；无法完成安装");
        }
        true
    } else {
        false
    };

    let install_dir = match options.install_dir {
        Some(path) => path,
        None => install_dir_page()?,
    };
    println!("安装目录: {}", install_dir.display());

    let source_dir = options
        .source_dir
        .or_else(|| published_source_dir())
        .ok_or_else(|| {
            anyhow!("找不到 ffctx-v1.0.0.exe 与 ffctx_shell.dll；请用 --source 指定它们所在目录")
        })?;
    let cli_source = source_dir.join(config::CLI_EXE);
    let dll_source = source_dir.join(config::SHELL_DLL);
    for source in [&cli_source, &dll_source] {
        if !source.is_file() {
            bail!("缺少安装文件: {}", source.display());
        }
    }

    // ffmpeg is installed first: its bin directory is appended to user PATH
    // before the shell menu becomes active, so the CLI finds ffmpeg at once.
    let mut ffmpeg_installed = false;
    if needs_ffmpeg {
        println!("--- 第 4 步：下载并安装 ffmpeg（必需）---");
        let html = ffmpeg::fetch_text(config::GYAN_BUILDS_PAGE, config::PROBE_TIMEOUT_SECS, 2_000_000)
            .context("读取 gyan.dev 发布页")?;
        let latest_json = ffmpeg::fetch_text(
            config::BTBN_RELEASE_API,
            config::PROBE_TIMEOUT_SECS,
            2_000_000,
        )
        .unwrap_or_default();
        let url = ffmpeg::resolve_ffmpeg_zip_url(&latest_json, &html)?;
        println!("下载源: {url}");
        ffmpeg::download_and_extract(&url, &install_dir)?;
        registry::add_user_path(&install_dir)
            .context("把 ffmpeg/bin 加入用户 PATH")?;
        ffmpeg_installed = true;
    }

    println!("--- 安装 ffctx 文件 ---");
    std::fs::create_dir_all(&install_dir)
        .with_context(|| format!("创建安装目录 {}", install_dir.display()))?;
    let cli = install_dir.join(config::CLI_EXE);
    let dll = install_dir.join(config::SHELL_DLL);
    std::fs::copy(&cli_source, &cli).context("复制 ffctx CLI")?;
    std::fs::copy(&dll_source, &dll).context("复制 shell 扩展 DLL")?;

    // The COM class is registered directly in HKCU instead of via
    // `regsvr32 /s`: the DLL intentionally exposes DllGetClassObject only and
    // does not implement DllRegisterServer, so regsvr32 would always fail.
    registry::register_menu(&install_dir, &cli, &dll)
        .context("注册资源管理器右键菜单")?;

    // Ensure the menu points at the new install path even if the older
    // static menu was installed on this machine. Our CLI's install-menu
    // also cleans up those legacy keys and is safe to call again.
    let menu_output = std::process::Command::new(&cli)
        .arg("install-menu")
        .arg("--exe")
        .arg(&cli)
        .output();
    match menu_output {
        Ok(output) if output.status.success() => {}
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            bail!("ffctx install-menu 失败: {}", stderr.trim());
        }
        Err(error) => bail!("无法启动 ffctx install-menu: {error}"),
    }
    if options.directory_background {
        let _ = std::process::Command::new(&cli)
            .arg("install-menu")
            .arg("--exe")
            .arg(&cli)
            .arg("--directory-background")
            .output();
    }

    if ffmpeg_installed {
        println!("提示：新的 PATH 只对之后启动的程序生效；请重新打开终端/资源管理器。");
        let refresh = prompt_yes_no("现在刷新资源管理器设置（不关闭任何窗口）？", true)?;
        if refresh {
            registry::refresh_explorer();
        }
    }

    println!();
    println!("=== 安装完成 ===");
    println!("安装目录: {}", install_dir.display());
    println!("右键菜单: 已安装（HKCU，无需管理员）");
    println!(
        "ffmpeg: {}",
        if ffmpeg_installed {
            format!("已安装到 {}", install_dir.join(config::FFMPEG_BIN_DIR).display())
        } else {
            "使用 PATH 中已有的 ffmpeg（未改动）".to_string()
        }
    );
    println!("如需卸载: ffctx-setup uninstall");
    Ok(())
}

/// Locate the published binaries next to this exe, then in the repository
/// root (useful when running from target/release during development).
fn published_source_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let mut dir = exe.parent()?.to_path_buf();
    for _ in 0..4 {
        if dir.join(config::CLI_EXE).is_file() && dir.join(config::SHELL_DLL).is_file() {
            return Some(dir);
        }
        if !dir.pop() {
            break;
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Uninstall page
// ---------------------------------------------------------------------------

fn run_uninstall(install_dir: Option<PathBuf>) -> Result<()> {
    let install_dir = install_dir.unwrap_or_else(config::default_install_dir);
    println!("=== 卸载 ffctx ===");
    let removed = registry::uninstall_menu()?;
    let path_removed = registry::remove_user_path(&install_dir)?;
    println!("已移除 {} 个菜单注册表项。", removed);
    println!(
        "已从用户 PATH 移除 {} 条由本安装器添加的条目（其他 ffmpeg 条目不受影响）。",
        path_removed
    );
    println!("安装文件保留在 {}；如需彻底删除请手动移除该目录。", install_dir.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_and_uninstall_modes_parse() {
        assert_eq!(parse_args(&[OsString::from("help")]).unwrap().mode, InstallMode::Help);
        let options = parse_args(&[OsString::from("uninstall")]).unwrap();
        assert_eq!(options.mode, InstallMode::Uninstall);
    }

    #[test]
    fn dir_and_source_args_parse() {
        let options = parse_args(&[
            OsString::from("--dir"),
            OsString::from(r"D:\Apps\ffctx"),
            OsString::from("--source"),
            OsString::from(r"C:\src"),
            OsString::from("--no-ffmpeg-download"),
        ])
        .unwrap();
        assert_eq!(options.install_dir.unwrap(), PathBuf::from(r"D:\Apps\ffctx"));
        assert_eq!(options.source_dir.unwrap(), PathBuf::from(r"C:\src"));
        assert!(options.no_ffmpeg_download);
    }

    #[test]
    fn unknown_option_is_rejected() {
        assert!(parse_args(&[OsString::from("--bogus")]).is_err());
    }

    #[test]
    fn mandatory_ffmpeg_flag_cannot_be_bypassed() {
        let missing = registry::ToolStatus { ffmpeg: None, ffprobe: None };
        assert!(ffmpeg_required(&missing, true));
        assert!(!ffmpeg_required(&missing, false));
        let complete = registry::ToolStatus {
            ffmpeg: Some(PathBuf::from("ffmpeg.exe")),
            ffprobe: Some(PathBuf::from("ffprobe.exe")),
        };
        assert!(!ffmpeg_required(&complete, true));
        // Mixed case is still "missing": install must be mandatory.
        let partial = registry::ToolStatus { ffmpeg: Some(PathBuf::from("ffmpeg.exe")), ffprobe: None };
        assert!(ffmpeg_required(&partial, true));
    }

    #[test]
    fn default_dir_is_localappdata_when_set() {
        // The helper reads the live environment; assert the suffix contract.
        let path = config::default_install_dir();
        assert!(path.ends_with(config::DEFAULT_INSTALL_DIR_SUFFIX));
    }
}
