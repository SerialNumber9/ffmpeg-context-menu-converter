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

## 菜单层级（v2 IExplorerCommand 原生三级菜单）

Windows 11 此版本不渲染任何静态注册表级联（`ExtendedSubCommandsKey` /
`SubCommands`），因此 v2 改用原生 COM 扩展 `ffctx_shell.dll`，实现
`IExplorerCommand::EnumSubCommands`，由 Explorer 直接枚举出真正的三级菜单：

```text
文件 --右键--> 转换为 ▸ 格式 ▸ 质量
                 ├─ MP4  ▸ 最接近原始质量 / 低质量 / 中等质量 / 高质量
                 ├─ MKV  ▸ ...
                 └─ ...（8 种格式 × 4 种质量）
```

## 注册表布局

所有路径相对于 `HKEY_CURRENT_USER`：

```text
Software\Classes\*\shell\FFContextConverter.ConvertTo
    MUIVerb = 转换为(&C)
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

安装时自动清理旧版静态键、探测键、CommandStore 键和错误双重路径键。
命令通过 `ffctx convert --% "%1" <format> <quality>` 执行，输出写在输入文件同目录。

## 已知限制

- 只注册 HKCU，当前用户之外的账户看不到菜单。
- 若系统完全不显示静态级联子菜单，则此版本没有可用的转换入口；这是 Windows 11 对静态注册表菜单的限制。
- 多选文件时 Windows 不会同时传入多个路径；`MultiSelectModel = Single` 明确
  禁用多选。
- 安装/卸载后资源管理器可能需要刷新（重新打开窗口或注销登录）才显示新菜单。
- 非 Windows 平台调用这两个命令会返回错误。
