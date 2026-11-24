# ffmpeg-context-menu-converter

Small Rust CLI (`ffctx`) for fast, quality-aware media conversion from a file context menu. Uses the system `ffmpeg`/`ffprobe` — nothing is embedded.

## CLI 用法

```sh
# 检查环境
ffctx self-test

# 查看源文件信息（JSON）
ffctx probe <file>

# 转换（默认 closest 质量、GPU 自动）
ffctx convert <input> <format> [quality] [--output <path>] [--gpu <on|off|auto>] [--overwrite] [--verbose]
```

支持视频 MP4/MKV/WebM/MOV/AVI、音频 MP3/AAC(M4A)/FLAC/WAV/OGG、图片 PNG/JPG/WEBP。质量档：`low` / `medium` / `high` / `closest`（默认，保留源分辨率/帧率并按源码率上取）。GPU 默认自动探测 NVENC → QSV → AMF，不可用时回退 CPU 并在 stderr 说明原因。成功时 stdout 只打印输出文件路径，便于右键菜单直接取用。

完整说明见 [docs/CLI.md](docs/CLI.md)。

## 开发

```sh
cargo test
cargo build --release   # target/release/ffctx(.exe)
```
