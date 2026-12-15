# ffmpeg-context-menu-converter

`ffctx` — 一个调用系统 `ffmpeg` / `ffprobe` 的轻量命令行转换工具，附带 Windows 资源管理器右键菜单安装器。不内嵌 ffmpeg；CLI 核心只依赖标准库，菜单模块使用 `anyhow` 与 `winreg`。

## 快速开始

```sh
ffctx self-test [--verbose]              # 检查 ffmpeg / ffprobe / GPU 编码器
ffctx probe <file> [--verbose]           # 查看源文件信息（JSON）
ffctx convert <input> <format> [quality] [--output <path>] [--gpu <on|off|auto>] [--overwrite] [--verbose]
ffctx help                               # 打印帮助
```

支持格式：视频 MP4/MKV/WebM/MOV/AVI；音频 MP3/AAC(M4A)/FLAC/WAV/OGG；图片 PNG/JPG/WEBP。质量档 `low` / `medium` / `high` / `closest`（默认，尽量保留源质量）。GPU 默认自动探测 NVENC → QSV → AMF，失败时回退 CPU。转换成功时 stdout 只打印输出文件路径。

完整 CLI 说明见 [docs/CLI.md](docs/CLI.md)。

## Windows 右键菜单

```powershell
ffctx install-menu                         # 注册文件右键菜单（仅 HKCU，无需管理员）
ffctx install-menu --exe C:\path\ffctx.exe  # 调试时覆盖 exe 路径
ffctx install-menu --directory-background   # 额外注册文件夹空白处右键
ffctx uninstall-menu                       # 移除本工具注册的菜单项（幂等）
```

菜单按源文件类型自动过滤，结构为两级菜单（直接点击目标格式默认使用 `closest` 质量）：

- **图片**：`转换为 → JPG / JPEG / PNG / WEBP`
- **视频**：`转换为 → MP4 / MKV / WebM / MP3 / M4A / FLAC / WAV / OGG`（后五项为提取音频）
- **音频**：`转换为 → MP3 / M4A / FLAC / WAV / OGG`

安装器只写当前用户注册表，卸载只删除带本工具标记的键。完整说明见 [docs/MENU.md](docs/MENU.md)。

## 项目结构

- `src/`：`ffctx` 核心 CLI、格式/质量策略、ffmpeg 调用引擎与菜单安装器
- `shell-ext/`：Windows 资源管理器 COM `IExplorerCommand` 右键菜单扩展（`ffctx_shell.dll`）
- `installer/`：`ffctx-setup` 安装程序（含 `ffmpeg` 检测与自动安装，见 [docs/INSTALLER.md](docs/INSTALLER.md)）
- `docs/`：CLI、右键菜单、构建与架构文档

## 文档索引

- [CLI 用法](docs/CLI.md)
- [Windows 右键菜单安装器](docs/MENU.md)
- [发布构建指南](docs/BUILD.md)
- [ffctx 安装程序（含 ffmpeg 检测与安装）](docs/INSTALLER.md)
- [第一版验收清单](docs/ACCEPTANCE.md)
- [故障排查](docs/TROUBLESHOOT.md)
- [v1 架构设计](docs/ARCHITECTURE.md)

## 架构摘要

- `cli`：手写解析器，管理子命令、选项与退出码；接受 Windows 注册表中的 `--%` 停止解析标记。
- `probe` + `json`：调用 `ffprobe` 读取流信息，内置极简 JSON 解析。
- `formats` / `quality`：目标格式表与质量策略（码率、分辨率、编码器预设）。
- `engine` / `tools` / `paths`：构造参数数组调用 `ffmpeg`，GPU 探测与 CPU 回退，临时输出与原子改名，输出路径解析。
- `menu`：`install-menu` / `uninstall-menu`；HKCU 静态级联注册表（`ExtendedSubCommandsKey`），带所有权标记，卸载幂等。非 Windows 平台返回错误。
- 入口以 `OsString` 接收参数：菜单命令拿到原始路径，核心 CLI 命令仅在解析边界做无损降级（lossy）转换，不会破坏含空格或 `%1` 的 Windows 路径。

架构设计背景见 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)；文档顶部注明了设计与实际 v1 接口的差异。

## 开发

```sh
cargo test
cargo build --release   # target/release/ffctx(.exe)
```
