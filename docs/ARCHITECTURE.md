# ffmpeg-context-menu-converter — v1 架构设计

> 状态：设计定稿，供实现 worker 直接依照执行。v1 只交付 CLI + 注册表右键菜单，不做 GUI。
> 日期：2026-11-24。
>
> **实现说明**：v1 集成后的实际命令为 `ffctx probe <file>`、`ffctx convert <input> <format> [quality]`、`ffctx self-test`、`ffctx install-menu` 与 `ffctx uninstall-menu`。
> 下文的设计接口（如 `--to`、`--quality`、`install-context-menu`）仅作架构背景；注册表实际采用 `*` / `Directory\Background\shell` 下的 `ExtendedSubCommandsKey` 级联菜单，详见 [MENU.md](MENU.md)。

## 1. 总体结构

```
Windows Explorer
   └─ 右键菜单（HKCU\...\SystemFileAssociations\<ext>\shell\FFCtx.Convert）
        └─ ffctx.exe convert --to <fmt> [--quality <q>] [-- <path>]
                 │
                 ├─ probe       → ffprobe 读取流信息（JSON）
                 ├─ profile     → 依据源信息 + 目标格式 + 质量档生成转换计划
                 ├─ encoder     → GPU 探测 / 编码器选择 / 参数数组拼装
                 ├─ runner      → 子进程执行 ffmpeg， temp 输出 + 成功才原子改名
                 ├─ config      → %LOCALAPPDATA%\ffctx\config.toml
                 └─ logging     → %LOCALAPPDATA%\ffctx\logs\
```

| 模块 | 职责 | 依赖 |
| --- | --- | --- |
| `cli` | 子命令解析、退出码、stdout/stderr 纪律 | 无第三方 CLI 库，手写解析器 |
| `probe` | 调 `ffprobe`，解析需要的字段 | 手写极简 JSON 取值器 |
| `profile` | 默认/高质/小体积/无损 规则表 → `ConvertPlan` | `probe` 输出的 `MediaInfo` |
| `encoder` | NVENC/QSV/AMF 可用性缓存、CPU 回退、参数数组 | `profile` |
| `runner` | `Command::new` 无 shell 执行、超时、失败清理 | `encoder` |
| `registry` | install/uninstall 幂等写 HKCU 注册表 | windows-rs（最小 feature） |
| `config` | 键=值 + `[section]` 极简 TOML 子集解析 | 无 serde/toml 依赖 |
| `logging` | 按日滚动日志、last-error 文件 | 无 tracing 依赖 |

外部依赖只有两个 exe：`ffmpeg.exe`、`ffprobe.exe`。优先取程序同目录，其次 PATH；v1 **不提供自定义路径配置**（非目标）。

## 2. 右键菜单注册机制

### 2.1 现代方案与 v1 取舍

- **理想/优先方案**：`IExplorerCommand` + 包身份。Windows 11 默认精简菜单只显示 `IExplorerCommand` 命令；非打包 Win32 程序需通过 **sparse MSIX 包** 获得身份，在 manifest 中声明 `desktop4:FileExplorerContextMenus` + `windows.comServer`（SurrogateServer CLSID），实现一个进程内 COM DLL。理由：只有这条路能进入 Win11 默认右键菜单，而不是被折叠进“显示更多选项”。
- **禁止直接使用三层 `IExplorerCommand` 子菜单**：MSDN 明确写明 *"Subcommands which themselves have subcommands are not supported by Windows Explorer"*；即 `IExplorerCommand` 只支持一层子命令。要实现“格式 → 质量”两层展开必须放弃此路。
- **v1 决定**：采用 **HKCU 静态级联注册表**（`SubCommands`），不引入 COM DLL / 签名 / sparse package。理由：① 纯 Rust 单 exe、零额外 DLL、安装卸载就是写几个注册表值；② Win10 与 Win11 均可用（Win11 在“显示更多选项”/Shift+F10 中显示）；③ 质量档扁平化后可避开 `IExplorerCommand` 一层限制。
- **已接受的代价（必须写进发布说明）**：Win11 默认精简菜单顶部看不到本应用，需用户点“显示更多选项”。v1 **不**修改 `CLSID\{86ca1aa0-...}` 强制恢复经典菜单（侵入系统行为，非目标）。后续版本可在不改动 CLI 的前提下增加 `registry::IExplorerCommandProvider` 实现 sparse 包路径（模块边界见 §10）。

### 2.2 最小实现路径（Win10 / Win11 通用）

注册在 `HKCU\Software\Classes\SystemFileAssociations\<ext>\shell\FFCtx.Convert`，而不是改 ProgID 的 shell 键，避免覆盖用户的文件关联设置。安装时遍历扩展名白名单：

`视频`：`.mp4 .mkv .mov .avi .webm .flv .wmv .m4v .ts .m2ts .mpg .mpeg .3gp`
`音频`：`.mp3 .wav .flac .aac .m4a .ogg .opus .wma .aiff`

每个扩展名写入同样的结构（以 `.mp4` 为例）：

```
HKCU\Software\Classes\SystemFileAssociations\.mp4\shell\FFCtx.Convert
    (Default)   = (未设置，必须为空)
    MUIVerb     = "FFmpeg 转换为..."
    Icon        = "<exe路径>,0"
    SubCommands = "ffctx.mp4;ffctx.mkv;ffctx.webm;ffctx.mp4.hq;ffctx.mp4.small;ffctx.mp4.lossless;..."

HKCU\Software\Classes\ffctx.verbs\ffctx.mp4
    MUIVerb            = "MP4（保持原质）"
    NeverDefault       = 1        ; REG_DWORD，防止被设为默认动词
    command\(Default)  = "\"<exe路径>\" convert --to mp4 --quality default -- \"%1\""

HKCU\Software\Classes\ffctx.verbs\ffctx.mp4.hq
    MUIVerb            = "MP4 · 高质量（CRF 18）"
    command\(Default)  = "\"<exe路径>\" convert --to mp4 --quality high -- \"%1\""
```

要点：

- 使用 `%1`，**不要** `%*`、`%L`、`%V`；`--` 之后只允许一个位置参数。
- exe 路径来自 `std::env::current_exe()`，写入前转义 `"`；路径含空格必须整体加引号。
- 所有写操作在 `HKCU`，无需管理员权限；`uninstall-context-menu` 只删除以 `ffctx.` 开头的自有键与已写入的 `FFCtx.Convert` 键，遇到非本应用值不删除。
- `install-context-menu` 幂等：先卸载再写入；记录已写键清单到 `%LOCALAPPDATA%\ffctx\installed-keys.txt` 供卸载核对。
- 安装后提示用户：Win11 若顶部菜单未出现，使用“显示更多选项”或重启 Explorer。

## 3. 多级菜单映射与取舍

### 3.1 需求层级

| 需求层 | 期望 | v1 表达 |
| --- | --- | --- |
| L1 | 应用入口 | `FFmpeg 转换为...` 文件夹（`SubCommands`） |
| L2 | 目标格式 | `MP4（保持原质）`、`MKV（保持原质）`、`MP3（保持原质）`… 单击即转，**这就是默认质量入口** |
| L3 | 质量档 | 扁平化为 L2 兄弟项：`MP4 · 高质量`、`MP4 · 小体积`、`MP4 · 无损`… |

### 3.2 层级限制依据

- `IExplorerCommand::EnumSubCommands` 文档明确：带子命令的子命令不受 Explorer 支持；Windows 11 顶层菜单实测只能渲染一层。
- 经典静态注册表 `ExtendedSubCommandsKey` 可写出更深的级联，但 Win11 默认精简菜单根本不读取这些传统动词，且深层级联在不同资源管理器版本表现不一致。
- 因此 v1 **不依赖三级悬停**，改为“格式项（默认质量）+ 质量后缀项”。取舍：
  - 得到：Win10/Win11 一致、零 COM、单击格式即最接近原质地转换。
  - 失去：悬停后从真实三级菜单选质量的交互；质量项占用右键菜单行数（用 `CommandFlags` 分隔符按格式分组，控制每组 ≤4 项）。
- 结构预留：若 v1.1 改 sparse 包 + `IExplorerCommand`，`profile` 产出的格式/质量列表可直接喂给 `EnumSubCommands`，CLI 与 `ConvertPlan` 不变。

### 3.3 目标格式与默认编码器

| 目标 | 默认视频 | 默认音频 | 允许流复制 |
| --- | --- | --- | --- |
| mp4 | h264 (libx264) | aac | 是 |
| mkv | h264 (libx264) | aac | 是 |
| webm | libvpx-vp9 | libopus | 仅 VP9/Opus |
| mp3 | — | libmp3lame | 仅源已是 mp3 |
| m4a | — | aac | 仅源已是 AAC |
| flac | — | flac | 仅源已是 FLAC |
| wav | — | pcm_s16le | 否 |

## 4. 默认质量策略：“最接近原文件”

### 4.1 定义

1. **不无损就不改动**：目标容器支持源视频/音频编码时，默认档直接 `-c copy`（零代损、零重编码）。
2. 需要重编码时：**保持分辨率、帧率、像素格式、声道数、采样率**（不传 `-s/-r/-ar/-ac`），由源信息推导容量上限，以恒定质量编码。
3. “最接近”=  perceptually 接近 + 文件体积不显著膨胀；用源码率做上限约束。

### 4.2 v1 规则表

`src_v_bps` = ffprobe `streams[video].bit_rate`（无则用下表推导）；`src_a_bps` 同理。

| 分辨率（短边） | 无码率时视频推导值 | 码率上限 |
| --- | --- | --- |
| ≤480p | 1.2 Mbps | `max(src_v_bps, 推导值)` × 1.2 |
| 720p | 2.5 Mbps | 同上 |
| 1080p | 4 Mbps | 同上 |
| 1440p | 8 Mbps | 同上 |
| ≥2160p | 16 Mbps | 同上 |

帧率 >30 时推导值 × `min(fps/30, 2)`。音频：

| 源音频码率 | 目标音频码率 |
| --- | --- |
| 未知 / <128k | 128k |
| 128k–256k | 192k |
| >256k | 320k |

质量档（视频重编码时）：

| 档位 | CPU 参数 | GPU 参数（NVENC / QSV / AMF） |
| --- | --- | --- |
| `default`（保持原质） | `-crf 18 -preset medium`，若已知源码率追加 `-maxrate <cap> -bufsize <2×cap>` | CQP `-qp 18`（NVENC: `-rc constqp -qp 18`；QSV: `-global_quality 18`；AMF: `-rc cqp -qp 18`），并尽量追加 `-maxrate/-bufsize` |
| `high` | `-crf 15 -preset slow` | CQP `-qp 15` |
| `small` | `-crf 26 -preset veryfast` | CQP `-qp 26` |
| `lossless` | `-qp 0`（libx264），音频优先 `-c:a copy` 或 flac/pcm | CQP `-qp 0`（若编码器支持；不支持则回退 CPU `-qp 0`） |

映射来自实测约束：x264 的 `-crf` 与 `-qp` 是不同速率控制模式，**不能同时下发**；`-qp 0` 在 libx264 上可产生真正无损。GPU 侧用 QP 近似 CRF。

## 5. GPU 加速

### 5.1 探测

1. `ffmpeg -hide_banner -encoders` 检查编译期存在：`h264_nvenc` / `hevc_nvenc`、`h264_qsv` / `hevc_qsv`、`h264_amf` / `hevc_amf`。
2. 运行期短编码测试（必须做，编码器列表存在≠驱动可用）：
   ```
   ffmpeg -v error -y -f lavfi -i testsrc2=size=640x360:rate=30:duration=1 ^
          -c:v <encoder> -preset <preset> -f null NUL
   ```
   5 秒超时；退出码 0 且无 `InitializeEncoder failed` / `Error creating a MFX session` / `AMF` / `CUDA` / `hwaccel` 等错误才算可用。
3. 顺序：NVENC → QSV → AMF → CPU。结果缓存到 `%LOCALAPPDATA%\ffctx\gpu-probe.json`，含 ffmpeg 文件版本/大小时间戳、架构、探测结果；有效期 7 天。`self-test --refresh-gpu` 强制刷新。
4. `D3D11VA` 只作为**解码** hwaccel（`cuda` for NVENC、`qsv` for QSV、`d3d11va` for AMF），仅在源编码受支持且编码路径已选定时加 `-hwaccel <name> -hwaccel_output_format <pixfmt>`；解码失败自动去掉 hwaccel 用软解重试。不做盲目 `-hwaccel auto`。
5. 本机验证记录（2026-11-24，随附 ffmpeg build）：NVENC 640×360 编码成功；QSV 报 `Error creating a MFX session: -9`（不可用）；AMF 编码成功。说明运行期探测是必需的。

### 5.2 默认开启与回退

- `--gpu on|off|auto`，默认 `on`（= 探测 + 失败回退）；配置 `[gpu] enabled=true, order=["nvenc","qsv","amf"]`。
- 若目标编码无硬件编码器（webm/VP9、音频目标、流复制），自动跳过 GPU，不算错误。
- 运行时 ffmpeg 非零退出且错误匹配 GPU 特征 → 明确日志记 `gpu fallback`，用 CPU 参数重试一次，输出到同一 temp 文件（先删旧 temp）。非 GPU 错误直接失败，不重试。

### 5.3 参数拼装示例

纯参数数组，无 shell 字符串拼接：

```
ffprobe -v error -print_format json -show_streams -show_format -- <input>

ffmpeg -hide_banner -loglevel warning -nostdin -y ^
  -hwaccel cuda -i <input> ^
  -map 0:v:0 -map 0:a:0? -c:v h264_nvenc -preset p4 -rc constqp -qp 18 ^
  -c:a aac -b:a 192k -maxrate 4.8M -bufsize 9.6M ^
  -movflags +faststart -- <temp_output>
```

规则：

- 所有路径都是一个 `arg`；`--` 置于输入/输出路径之前。
- `-map 0:v:0 -map 0:a:0?` 只处理第一条视频流 + 可选第一条音频流，避免字幕/附件导致失败。
- 流复制路径用 `-c copy`，不追加 `-crf/-qp/-maxrate`，不加 hwaccel。
- 日志等级固定 `warning`；`--verbose` 时改 `info`。

## 6. CLI 接口

```
ffctx convert --to <mp4|mkv|webm|mp3|m4a|flac|wav>
              [--quality default|high|small|lossless]
              [--gpu on|off|auto] [--dry-run] [-- <input>]
ffctx probe [--json] [-- <input>]
ffctx install-context-menu [--scope user]
ffctx uninstall-context-menu
ffctx self-test [--refresh-gpu] [--json]
```

- 无子命令 / `--help` 打印用法；`convert` 缺输入时退出码 2。
- `--dry-run` 打印计划（源信息 + 最终 ffmpeg 参数，路径脱敏可选），不执行转换。
- `probe` 输出关键字段：容器、时长、视频/音频编码、宽高、fps、码率、采样率、声道。

| 码 | 含义 |
| --- | --- |
| 0 | 成功 |
| 1 | 未分类错误 |
| 2 | 参数错误 |
| 3 | 输入不存在 / 扩展名不支持 / 不是文件 |
| 4 | ffmpeg 或 ffprobe 未找到 |
| 5 | ffprobe 输出解析失败 |
| 6 | 编码失败（CPU） |
| 7 | GPU 失败且 CPU 回退也失败 |
| 8 | 输出已存在且策略为 skip |
| 9 | 注册/卸载注册表失败 |
| 10 | 配置或日志目录不可写 |

- 日志：`%LOCALAPPDATA%\ffctx\logs\ffctx-YYYYMMDD.log`（UTF-8，保留 7 天）；最近一次错误同时写 `%LOCALAPPDATA%\ffctx\last-error.txt`，便于从资源管理器启动后排查。正常成功不弹窗、不写 stdout（右键调用场景无人看控制台）。
- 配置默认缺失时全用内置值；`config.toml` 示例：
  ```toml
  [general]
  overwrite = "skip"          # skip | rename | force
  output_suffix = "_converted"
  log_level = "warning"

  [gpu]
  enabled = true
  order = ["nvenc", "qsv", "amf"]
  ```
  安全边界：配置值全部白名单校验，不读取任何“ffmpeg 路径”字段。

## 7. 安全与边界

- **参数注入**：`Command::new(...).arg(...)` 逐个传参，禁止 `cmd /c`；注册表只写 `%1`，CLI 在路径前插 `--`；扩展名白名单 + `canonicalize()` + 拒绝目录；拒绝以 `-` 开头的未转义输入。
- **空格/中文**：全程 `OsString`/UTF-16 注册表 API；日志 UTF-8；ffprobe JSON 用 `-print_format json`，手写解析器按 UTF-8 处理。
- **覆盖策略**：默认 `skip`；输出名 `<stem>_converted<ext>`，若存在按配置改名或跳过；绝不静默覆盖源文件。
- **临时文件与清理**：先写 `<dir>\.ffctx-<pid>-<rand>.tmp<ext>`，ffmpeg 成功退出且输出非空才 `rename` 到目标；任意失败/中断删除 temp。`runner` 注册 Ctrl-C/进程退出清理钩子。跨卷 rename 失败时复制后删除源 temp。
- **长路径**：manifest 声明 `longPathAware`；超过 `MAX_PATH` 时按 `\\?\` 绝对路径调用；若 ffmpeg 本身不支持长路径则报错退出 1，不静默截断。
- **注册表权限**：只写 HKCU；卸载只删自有键；exe 路径含引号时转义。

## 8. 测试策略

**不需真机注册表的单测**：

- `profile`：规则表所有边界（分辨率档、码率未知、fps>30、音频三档）、格式/编码器兼容矩阵、quality→QP/CRF 映射。
- `encoder`：GPU 参数数组逐项断言（NVENC/QSV/AMF/CPU/流复制）、GPU 错误特征分类、探测缓存读写与过期。
- `probe`：用 ffprobe JSON 夹具（含空格/中文路径、缺失音频、多流、异常码率）测试手写解析器。
- `cli`：参数解析、退出码、`--dry-run` 输出。
- `config`：默认值、非法值回退、白名单校验。
- `runner`：用假 `ffmpeg.bat`/`ffprobe.bat` 记录 argv 并返回预设退出码与文本，测试 temp 命名、失败清理、回退只触发一次、覆盖策略。
- `registry`：把“要写的键和值”生成为纯数据结构后断言转义与幂等差异；真实注册表写入只在 smoke 中验证。

**Smoke 清单（手工，真机）**：

1. Win10 与 Win11 各安装一次，右键 `.mp4`、`.mkv`、`.mp3` 出现应用与格式/质量项；Win11 记录“显示更多选项”行为。
2. 路径含空格 + 中文 + 超长路径各转换一次。
3. 默认格式项（不悬停）输出质量与原文件接近；`high`/`small`/`lossless` 各一次。
4. GPU 开启成功路径；改配置 `enabled=false` 走 CPU；制造 GPU 失败验证自动回退与日志。
5. 输出重名时 skip/rename/force 三种策略。
6. `uninstall-context-menu` 两次均成功，注册表无残留，temp 无残留，`last-error.txt` 可读。

## 9. v1 非目标

- 不做 GUI、托盘、进度条（仅 CLI + 日志）。
- 不做批量队列 / 多文件并行 / 拖放处理。
- 不做自定义 ffmpeg 路径配置、不内置 libav* 库、不做 ffmpeg 自动下载。
- 不做真实三级悬停菜单、不做 sparse MSIX / COM DLL 签名路径。
- 不做系统级修改（不改默认文件关联、不改 Win11 经典菜单开关）。
- 不做复杂滤镜、字幕烧录、剪切合并、元数据编辑、云同步。
- 不做跨机器配置同步、不做自动更新。

## 10. 实施顺序与并行边界

**共享类型先行**（阻塞项，先由 owner/主 worker 定稿）：`MediaInfo`、`QualityProfile`、`ConvertPlan`、`ConvertRequest`、`AppError`/退出码枚举。所有模块只依赖这些类型。

| 阶段 | 内容 | 可并行模块 |
| --- | --- | --- |
| P0 | 共享类型 + `cli` 骨架 + `config` 默认值 | A |
| P1 | `probe` + `profile` 规则表 | A（依赖 P0） |
| P2 | `encoder` + `runner` + GPU 探测 | B（依赖 P0/P1 类型，可与 P1 并行开发） |
| P3 | `registry` install/uninstall + 命令接入 | C（只依赖 P0） |
| P4 | `logging` + `self-test` + 单测夹具 | D（可与 P1–P3 并行） |
| P5 | smoke 清单真机验证、发布说明写明 Win11 菜单限制 | 集成后统一做 |

模块边界约定：

- `profile` 只产出 `ConvertPlan`（不含进程调用）；`encoder` 只把 `ConvertPlan` 变成 `Vec<OsString>`；`runner` 不认识质量档。
- `registry` 只生成“路径→值”列表并执行，不拼 ffmpeg 参数；CLI 负责把 `ConvertPlan` 转成注册表 command 字符串。
- 任何 GPU 相关判断集中在 `encoder`，`runner` 只按错误特征触发一次重试。

## 11. 小体积策略

- `Cargo.toml` release profile：
  ```toml
  [profile.release]
  opt-level = "z"
  lto = true            # fat
  codegen-units = 1
  panic = "abort"
  strip = "symbols"
  debug = 0
  incremental = false
  ```
- MSVC 目标 `x86_64-pc-windows-msvc`，静态 CRT（Rust 默认 `/MT`），只动态链接 Windows 系统 DLL；不引入 clap/serde/serde_json/toml/tracing，手写轻量解析以减小体积和编译时间。
- ffmpeg/ffprobe **外部依赖**：程序同目录优先，其次 PATH；不静态链接、不内嵌、不重新编译。v1 发布包可不含 ffmpeg（用户自备），或附带 LGPL 构建的 `ffmpeg.exe`/`ffprobe.exe` 并附许可证声明；GPL 构建的再分发义务由发布者确认。
- 体积估算：Rust 主程序约 **1–3 MB**；不含 ffmpeg 的安装包约 **2–4 MB**；附带 ffmpeg/ffprobe 约 **80–150 MB**。v1 不做 MSIX/sparse 包，避免签名与打包体积开销。

## 参考资料

- [Creating Static Cascading Menus（Microsoft Learn）](https://learn.microsoft.com/en-us/windows/win32/shell/creating-static-cascading-menus)
- [IExplorerCommand::EnumSubCommands — 不支持子命令的子命令](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-iexplorercommand-enumsubcommands)
- [Add a File Explorer context menu command to a packaged desktop app（sparse package / IExplorerCommand）](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/integrate-packaged-app-with-file-explorer)
- [Extending the Context Menu and Share Dialog in Windows 11](https://blogs.windows.com/windowsdeveloper/2021/07/19/extending-the-context-menu-and-share-dialog-in-windows-11/)
- [Microsoft Q&A：Windows 11 顶层菜单无法渲染嵌套子命令的实测报告](https://learn.microsoft.com/en-us/answers/questions/1120506/how-to-create-a-shell-extension-using-iexplorercom)
