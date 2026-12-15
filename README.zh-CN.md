<div align="center">

<h1>ffmpeg-context-menu-converter (ffctx)</h1>

<p>一个轻量、支持质量感知与 GPU 加速的 FFmpeg 命令行转换工具，附带原生 Windows 资源管理器右键菜单。</p>

<p>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT" /></a>
  <img src="https://img.shields.io/badge/platform-Windows-0078D6?logo=windows&logoColor=white" alt="Platform: Windows" />
  <img src="https://img.shields.io/badge/rust-2021-orange?logo=rust&logoColor=white" alt="Rust 2021" />
  <img src="https://img.shields.io/badge/version-v1.0.0-brightgreen.svg" alt="Version: v1.0.0" />
</p>

<p>
  <a href="README.md">English</a> | <b>简体中文</b>
</p>

</div>

---

## 项目简介

`ffctx` 是一个调用系统 `ffmpeg` / `ffprobe` 的轻量命令行媒体转换工具，不内嵌 ffmpeg；同时提供 Windows 资源管理器右键菜单扩展与独立安装程序。

- **极简核心依赖**：CLI 核心仅依赖 Rust 标准库，菜单安装模块仅使用 `anyhow` 与 `winreg`。
- **质量感知档位**：支持 `low` / `medium` / `high` / `closest`（默认，尽量保留源文件码率与画质）。
- **自动 GPU 加速**：默认自动探测 `NVENC → QSV → AMF`，编码失败时自动回退至 CPU。
- **按文件类型过滤菜单**：根据图片、视频、音频自动展示对应的目标格式，视频支持一键提取音频。
- **安全可逆安装**：仅写入当前用户注册表（`HKCU`，无需管理员权限），带所有权标记，卸载幂等无残留。

## 快速开始

```sh
ffctx self-test [--verbose]              # 检查 ffmpeg / ffprobe / GPU 编码器
ffctx probe <file> [--verbose]           # 查看源文件流信息（JSON）
ffctx convert <input> <format> [quality] [--output <path>] [--gpu <on|off|auto>] [--overwrite] [--verbose]
ffctx help                               # 打印帮助
```

- **支持格式**：
  - 视频：`MP4`、`MKV`、`WebM`、`MOV`、`AVI`
  - 音频：`MP3`、`AAC` (`M4A`)、`FLAC`、`WAV`、`OGG`
  - 图片：`PNG`、`JPG`、`WEBP`
- 转换成功时，`stdout` 仅输出生成的文件路径。

完整 CLI 说明见 [docs/CLI.md](docs/CLI.md)。

## Windows 右键菜单

```powershell
ffctx install-menu                         # 注册文件右键菜单（仅 HKCU，无需管理员）
ffctx install-menu --exe C:\path\ffctx.exe # 调试时覆盖 exe 路径
ffctx install-menu --directory-background  # 额外注册文件夹空白处右键
ffctx uninstall-menu                       # 移除本工具注册的菜单项（幂等）
```

菜单按源文件类型自动过滤，结构为两级菜单（直接点击目标格式默认使用 `closest` 质量）：

- **图片**：`转换为 → JPG / JPEG / PNG / WEBP`
- **视频**：`转换为 → MP4 / MKV / WebM / MP3 / M4A / FLAC / WAV / OGG`（后五项为提取音频）
- **音频**：`转换为 → MP3 / M4A / FLAC / WAV / OGG`

完整说明见 [docs/MENU.md](docs/MENU.md)。

## 项目结构

- `src/`：`ffctx` 核心 CLI、格式/质量策略、ffmpeg 调用引擎与注册表菜单安装器。
- `shell-ext/`：Windows 资源管理器 COM `IExplorerCommand` 右键菜单扩展（`ffctx_shell.dll`）。
- `installer/`：`ffctx-setup` 安装程序（含 `ffmpeg` 检测与自动安装，见 [docs/INSTALLER.md](docs/INSTALLER.md)）。
- `docs/`：CLI、右键菜单、构建、故障排查与架构设计文档。

## 文档索引

- [CLI 用法](docs/CLI.md)
- [Windows 右键菜单安装器](docs/MENU.md)
- [发布构建指南](docs/BUILD.md)
- [ffctx 安装程序（含 ffmpeg 检测与安装）](docs/INSTALLER.md)
- [第一版验收清单](docs/ACCEPTANCE.md)
- [故障排查](docs/TROUBLESHOOT.md)
- [v1 架构设计](docs/ARCHITECTURE.md)

## 开发与构建

```sh
cargo test
cargo build --release   # target/release/ffctx(.exe)
```

## 开源协议

本项目基于 [MIT License](LICENSE) 开源。
