# 发布构建指南

本文档说明如何从源码构建发布版 `ffmpeg-context-menu-converter`。**构建产物是单个命令行程序**，通过安装脚本/命令注册 Windows 右键菜单；ffmpeg 本身不包含在二进制中，需要单独安装。

## 1. 环境要求

### Rust 工具链

- 使用 **stable** 通道的 Rust（建议 `rustup` 管理的稳定版，保持默认即可）。
- 检查当前工具链：

  ```powershell
  rustc --version
  cargo --version
  ```

- Windows 上推荐安装 [Rustup](https://rustup.rs/) 时使用默认的 `x86_64-pc-windows-msvc` 目标（MSVC ABI）。若使用其他目标，需自行确认生成的 exe 能在目标机器上正常运行。

### ffmpeg（运行时依赖）

程序在转换时调用系统 `ffmpeg` 命令。**构建阶段不需要 ffmpeg**，但运行和验收时必须可用：

1. 若本机还没有 ffmpeg，可从 [gyan.dev 的 ffmpeg 构建](https://www.gyan.dev/ffmpeg/builds/) 下载 **essentials build**（例如 `ffmpeg-*-essentials_build.zip`）。
2. 解压后把其中的 `bin` 目录（包含 `ffmpeg.exe`）加入系统或用户的 `PATH` 环境变量。
3. 打开一个新的终端窗口，运行以下命令验证：

   ```powershell
   where.exe ffmpeg
   ffmpeg -version
   ```

本仓库**不会下载或安装任何东西**；上述步骤请按需自行完成。使用其他来源的 ffmpeg 也可以，只要 `ffmpeg` 在 `PATH` 中且包含所需编码器即可。

### 操作系统兼容性

- **Windows 11**：作为主要目标平台开发和验收；支持资源管理器右键菜单。
- **Windows 10**：兼容目标。本程序只依赖 Windows 标准 shell 扩展/注册表机制和普通用户权限；无需 Windows 11 独有的 API。若安装/卸载菜单遇到问题，请参照 [故障排查](TROUBLESHOOT.md)。
- 其他操作系统（Linux/macOS）不在第一版支持范围内。

## 2. 构建发布版

在仓库根目录执行：

```powershell
cargo build --release
```

产物位于：

```text
target/release/ffctx.exe
```

（`[[bin]]` 名为 `ffctx`。）

## 3. 小体积二进制说明

发布 profile 按“体积优先”的方向配置，相关设置及原因：

| 设置 | 作用 |
| --- | --- |
| `strip = true` | 去除符号表和调试符号，显著减小 exe 体积。 |
| `lto = true` | 链接时优化，移除未使用代码并改善内联，通常能进一步减小体积。 |
| `panic = "abort"` | 发生 panic 时直接终止，不展开栈，省去展开相关代码和元数据。代价是崩溃时不会打印 Rust 回溯信息。 |
| `codegen-units = 1`（可选） | 减少代码生成单元，通常配合 LTO 使用可略微改善体积/优化效果，但会延长编译时间。 |

这些选项在 `Cargo.toml` 的 `[profile.release]` 中配置；本文档不修改该文件，仅说明其用途。发布体积目标见 [验收清单](ACCEPTANCE.md)（参考值：小于 3 MB，越小越好）。

构建完成后建议清理符号和验证大小：

```powershell
Get-Item target\release\ffmpeg-context-menu-converter.exe | Select-Object Name,Length
```

## 4. 安装与卸载

- 安装（写入右键菜单）和卸载的具体命令由 CLI 提供，请以程序 `--help` 输出为准。
- 安装/卸载菜单属于对当前用户环境的修改；如果权限不足，见 [故障排查](TROUBLESHOOT.md)。
- 卸载菜单后应刷新资源管理器（重启 explorer 或重新登录）以确认菜单项消失。

## 5. 发布前检查清单

1. 使用 stable 工具链执行 `cargo build --release` 成功。
2. 发布 exe 体积符合 [验收清单](ACCEPTANCE.md) 中的目标。
3. 在装有 ffmpeg 的 Windows 11 与 Windows 10 环境中完成关键项验收。
4. 安装菜单、转换文件、卸载菜单三个流程均可正常完成。
