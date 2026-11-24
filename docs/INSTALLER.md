# ffctx 安装程序

`ffctx-setup.exe` 是一个独立的控制台向导式安装程序（无需管理员权限、不依赖重型 UI 框架），负责安装：

1. `ffctx-v1.0.0.exe`（转换 CLI）；
2. `ffctx_shell.dll`（Windows 资源管理器 `IExplorerCommand` 右键菜单扩展）；
3. 仅在需要时，自动下载并安装 `ffmpeg` / `ffprobe` 到应用目录。

它不修改主 CLI 的 PATH-first 行为：如果系统 PATH 中已有可用的 ffmpeg，安装器不会下载、不会覆盖，也不会改动现有 PATH 条目。

## 1. 构建

在仓库根目录：

```powershell
cargo build --release                       # 主 CLI
cd shell-ext && cargo build --release       # COM 菜单 DLL
cd ..\installer && cargo build --release    # 安装器 exe
```

发布时把这三个文件放在同一目录：

```text
ffctx-setup.exe
ffctx-v1.0.0.exe
ffctx_shell.dll
```

安装器会优先在当前 exe 所在目录查找后两个文件；也可通过 `--source <目录>` 指定来源目录。

## 2. 安装流程

直接运行 `ffctx-setup.exe`：

1. **欢迎页**：ffctx 简介、权限说明。
2. **PATH 检测页**：按 `where ffmpeg` 的语义扫描 PATH，要求同时找到可执行的 `ffmpeg.exe` 与 `ffprobe.exe`。
   - 两者都存在：显示“已检测到本机 ffmpeg”，可继续，不安装 ffmpeg。
   - 任一缺失：显示默认勾选且**不可取消**的“下载并安装 ffmpeg 到应用目录并添加到用户 PATH”，只有完成 ffmpeg 安装才能继续完成。
3. **安装位置页**：默认 `%LOCALAPPDATA%\Programs\ffctx`（当前用户 C 盘目录，无需管理员）。可输入任意可写路径；例如 `D:\Apps\ffctx`。
4. **ffmpeg（如必需）**：下载官方 ZIP → 解压 → 只复制 `bin\ffmpeg.exe` 与 `bin\ffprobe.exe` 到 `<安装目录>\ffmpeg\` → 把 `<安装目录>\ffmpeg\bin` 添加到 HKCU PATH。
5. **安装文件**：复制 CLI 和 DLL 到安装目录，写 `ffctx-exe-path.txt`（告诉 COM DLL 从新目录启动 CLI），注册 HKCU COM 类与右键菜单动词，并调用 `ffctx.exe install-menu --exe <新路径>`（含 `--directory-background`）刷新静态菜单。
6. **完成页**：显示安装目录、ffmpeg 是否安装及其路径、右键菜单状态。

下载地址、路径常量、CLSID、超时配置集中在 `installer/src/config.rs`。

### 管理员权限

全程只写当前用户目录与 `HKCU`，**不需要管理员**。因此默认路径在 `%LOCALAPPDATA%` 下；用户选择 `D:\Apps\ffctx` 等自定义路径时需自行保证可写。

### 脚本安装

```powershell
ffctx-setup.exe --dir "D:\Apps\ffctx" --source "C:\path\to\release"
```

有 ffmpeg 时可加 `--no-ffmpeg-download` 明确禁止下载；PATH 不完整时该选项会使安装失败而不是静默跳过。`--no-directory-background` 可禁用文件夹空白处菜单。

## 3. ffmpeg 来源与 PATH 行为

- 首选 [gyan.dev 官方构建页](https://www.gyan.dev/ffmpeg/builds/)的最新 `*-essentials_build.zip`，从页面解析版本号后按固定 URL 模板拼接下载链接。
- 若 gyan.dev 不可用，回退到 [FFmpeg-Builds GitHub Releases](https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/latest) 的静态 `win64-gpl` ZIP。
- 下载使用 PowerShell `HttpClient`，超时 900 秒；探测页面 30 秒；ZIP 通过 `Expand-Archive` 解压。代码只接受两个已知 HTTPS 主机的 URL，拒绝注入字符。
- 只把 `<安装目录>\ffmpeg\bin` **追加到当前用户 PATH（HKCU\Environment\Path）一次**；不改系统 PATH，不重写其他条目，保留 REG_EXPAND_SZ 类型。
- 下载/解压失败会中止安装并给出错误；未选择/不需要下载时不会删除或改动已有 ffmpeg。
- 新 PATH 对已运行的进程无效：安装完成后需重新打开终端和文件资源管理器（安装程序可发起一次 `SHChangeNotify`，不会强制杀掉 explorer.exe）。

## 4. COM 注册说明

DLL 仅导出 `DllGetClassObject`，未实现 `DllRegisterServer`，因此使用 `regsvr32 /s` 会失败。安装器直接写 HKCU 注册表：

```text
HKCU\Software\Classes\CLSID\{7d4e8a31-...}\InprocServer32 = <安装目录>\ffctx_shell.dll
HKCU\Software\Classes\*\shell\FFContextConverter.ConvertTo\ExplorerCommandHandler = {7d4e8a31-...}
HKCU\Software\Classes\Directory\Background\shell\FFContextConverter.ConvertTo\...（可选）
```

每个键写有 `FFContextConverter = ffctx-menu-v1` 标记，用于安全卸载。shell DLL 通过安装目录中的 `ffctx-exe-path.txt` 定位 CLI（Explorer 加载 DLL 时 `current_exe()` 是 explorer.exe，不能用它定位 CLI）；标记缺失时仍回退旧开发路径 `D:\ffmpeg-context-menu-converter`。

## 5. 卸载

```powershell
ffctx-setup.exe uninstall                     # 默认卸载 %LOCALAPPDATA%\Programs\ffctx 对应的条目
ffctx-setup.exe uninstall "D:\Apps\ffctx"     # 自定义安装路径需传入同一路径
```

卸载会：

- 删除带本工具标记的菜单与 CLSID 注册表键（幂等）；
- 仅从 HKCU PATH 中移除由本安装器添加的 `<安装目录>\ffmpeg\bin` 条目；不会删除用户自己的 ffmpeg 或其他 PATH 项；
- 保留安装目录中的文件，需用户手动删除（避免误删用户放入其中的文件）。

## 6. 已知限制

- 控制台向导而非图形对话框；中文输出依赖终端 UTF-8 显示。
- 自定义路径必须当前用户可写；UNC 路径、含单引号的路径不受支持。
- ffprobe 与 ffmpeg 必须成对存在于 PATH；只有其中一个也会触发强制安装。
- 下载依赖 gyan.dev / GitHub 可访问；离线机器需预先把 ffmpeg 放入 PATH 再安装。
- 卸载不会自动删除安装目录，也不会卸载用户通过其他方式安装的 ffmpeg。
- PowerShell 不可用时下载功能不可用（已有 ffmpeg 时安装仍可正常进行）。
