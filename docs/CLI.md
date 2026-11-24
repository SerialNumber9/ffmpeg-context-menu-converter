# ffctx CLI 用法

`ffctx` 是一个轻量命令行工具，调用系统安装的 `ffmpeg` / `ffprobe` 完成格式转换。它不内嵌 ffmpeg，也不依赖 shell；所有路径都作为独立参数传给 `Command`，因此文件名中的空格、分号、`$` 等字符不会被解释。

## 前置条件

- 本机 PATH 中包含 `ffmpeg` 和 `ffprobe`，或安装在常见路径（Windows: `C:\ffmpeg\bin`、`C:\Program Files\ffmpeg\bin`、`C:\ProgramData\chocolatey\bin`、`C:\tools\ffmpeg\bin`；Unix: `/usr/bin`、`/usr/local/bin`、`/opt/homebrew/bin`）。
- 运行 `ffctx self-test` 可检查可用性。

## 命令

### `ffctx probe <file> [--verbose]`

输出源文件的 JSON 信息（路径、类型、时长、视频/音频编解码器、分辨率、帧率、码率）。探测失败返回非零退出码并在 stderr 打印原因。

### `ffctx convert <input> <output-format> [quality] [选项]`

转换文件。成功时 stdout 只打印最终输出文件路径。

- `<input>`：输入文件路径。
- `<output-format>`：目标格式，见下表（不区分大小写，可带前导 `.`）。
- `[quality]`：`low` / `medium` / `high` / `closest`，默认 `closest`。

选项：

| 选项 | 说明 |
| --- | --- |
| `--output <path>` | 指定输出路径。若以 `/` 或 `\` 结尾（或为已有目录），则在其中生成与输入同名、扩展名为目标格式的文件。未指定时输出到输入文件同目录，仅替换扩展名。父目录不存在时自动创建。 |
| `--gpu <on\|off\|auto>` | GPU 加速模式，默认 `auto`。`on`/`auto` 会探测 NVENC → QSV → AMF 并使用第一个可用编码器；不可用或编码失败时自动回退 `libx264`，stderr 打印简短原因。`off` 强制 CPU。音频始终使用 CPU 编码。 |
| `--overwrite` | 允许覆盖已存在的输出文件。默认拒绝并报错。 |
| `--verbose` | 在 stderr 打印实际执行的 ffmpeg / ffprobe 命令。 |
| `--` | 之后的 token 全部视为位置参数，可用于以 `-` 开头的文件名。 |
| `--output=<path>` / `--gpu=off` | 支持 `=` 形式传值。 |

### `ffctx self-test [--verbose]`

打印版本号、ffmpeg / ffprobe 路径、GPU 编码器可用性。任一工具缺失时退出码非零。

### `ffctx help`

打印帮助信息到 stdout。

## 支持的格式

| 类型 | 格式 |
| --- | --- |
| 视频 | MP4、MKV、WebM、MOV、AVI |
| 音频 | MP3、AAC/M4A（`aac` 输出为 `.m4a`）、FLAC、WAV、OGG |
| 图片 | PNG、JPG/JPEG、WEBP |

## 质量策略

| 档位 | 视频 | 音频 | 图片 |
| --- | --- | --- | --- |
| `low` | 1 Mbps；超 1080p 缩至 1080p；NVENC p1 / CPU veryfast | 96 kbps | 质量 70 |
| `medium` | 2.5 Mbps；NVENC p3 / CPU fast | 160 kbps | 质量 85 |
| `high` | 6 Mbps；NVENC p6 / CPU slow | 320 kbps | 质量 95 |
| `closest`（默认） | 保留源分辨率与帧率；码率取 `max(源码率, 分辨率×6)`（最低 1.5 Mbps，1080p 默认约 12.4 Mbps，相当于 CRF 18）；设置 2 倍 maxrate 上限 | 源码率向上取到 192k / 256k / 320k | 质量 95 |

视频在 MKV/MOV/AVI 等容器中音频统一编码为 AAC，WebM 同理；字幕流直接复制。图片输出使用 `-update 1` 以避免编号多帧。

## 示例

```sh
# 拖拽文件到菜单项后的典型调用（输出在同目录）
ffctx convert "D:\Videos\holiday.mkv" mp4

# 指定质量与 GPU 关闭
ffctx convert "D:\Videos\clip.mov" webm high --gpu off

# 指定输出目录、允许覆盖
ffctx convert "D:\in.mp4" mp3 closest --output "D:\music\" --overwrite

# 查看源文件信息
ffctx probe "D:\in.mp4"
```

## 退出码

- `0`：成功。
- `1`：运行时错误（文件不存在、ffmpeg 失败、输出已存在等）。
- `2`：命令行参数错误（此时会打印帮助或具体错误到 stderr）。
