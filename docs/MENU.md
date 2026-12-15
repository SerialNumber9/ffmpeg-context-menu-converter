# Windows 右键菜单安装器

`ffctx install-menu` 只写 HKCU（`HKEY_CURRENT_USER\Software\Classes`），不需要管理员权限。
`ffctx uninstall-menu` 只删除带本工具标记的子键，卸载是幂等的，不会影响其它软件。

## 命令

```powershell
ffctx install-menu                       # 注册文件右键菜单，exe 路径自动取当前可执行文件
ffctx install-menu --exe C:\path\ffctx.exe  # 调试时覆盖 exe 路径
ffctx install-menu --directory-background   # 额外注册文件夹空白处右键
ffctx uninstall-menu                     # 删除所有本工具注册的键
```

v1 只支持 `--scope user`（默认值）；传入其它 scope 会报错。

## 菜单层级（v2.2 两级 IExplorerCommand 菜单）

日志证实 Explorer 在根命令的 `GetTitle(psiitemarray)` 中传入当前选中的文件，
且该调用与随后的 `EnumSubCommands()` 使用同一个 COM 实例。根命令会缓存首个
选中文件的扩展名，并只为该文件类型枚举有意义的目标格式：

```text
图片 --右键--> 转换为 ▸ JPG / JPEG / PNG / WEBP
视频 --右键--> 转换为 ▸ MP4 / MKV / WebM / MP3 / M4A / FLAC / WAV / OGG（后五项为提取音频）
音频 --右键--> 转换为 ▸ MP3 / M4A / FLAC / WAV / OGG
```

因此 JPEG 不会再出现 MP4/MP3 等无关目标。未知扩展名不会生成空菜单项。
子菜单仍只有两级；每个格式固定使用 `closest`（最接近原始质量）：视频采用
源码率且不低于 CRF-18 等效码率，音频码率向上取整到 192/256/320k，
不额外降质。

## 注册表布局

所有路径相对于 `HKEY_CURRENT_USER`：

```text
Software\Classes\*\shell\FFContextConverter.ConvertTo
    MUIVerb = 转换为
    ExplorerCommandHandler = {7D4E8A31-9C62-4F1B-A3D8-526E1A9C3F07}
    FFContextConverter = ffctx-menu-v1

Software\Classes\CLSID\{7D4E8A31-9C62-4F1B-A3D8-526E1A9C3F07}
    (Default) = ffctx 转换菜单
    InprocServer32\(Default) = <安装目录>fctx_shell.dll
    InprocServer32\ThreadingModel = Apartment
```

`--directory-background` 时也会在
`Software\Classes\Directory\Background\shell\FFContextConverter.ConvertTo`
注册同一个 COM handler。

DLL 会向 `D:fmpeg-context-menu-converterfctx_shell.log` 追加带时间戳、
PID/线程 ID 的 COM 方法日志，便于诊断。

## 已知限制

- 只注册 HKCU，当前用户之外的账户看不到菜单。
- 若系统完全不显示静态级联子菜单，则此版本没有可用的转换入口；这是 Windows 11 对静态注册表菜单的限制。
- 多选文件时 Windows 不会同时传入多个路径；`MultiSelectModel = Single` 明确
  禁用多选。
- 安装/卸载后资源管理器可能需要刷新（重新打开窗口或注销登录）才显示新菜单。
- 非 Windows 平台调用这两个命令会返回错误。
