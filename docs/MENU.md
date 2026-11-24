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

## 菜单层级（v1.2 单级级联布局）

Windows 11 的资源管理器不会渲染之前尝试的两级嵌套级联或 `SubCommands`
子菜单。v1.2 改用微软文档推荐的**单层** `ExtendedSubCommandsKey`：
顶层 `转换为` 没有默认命令，因此会显示箭头并展开子菜单；所有格式与质量
组合扁平化为子菜单的一级条目。

```text
文件 --右键--> 转换为(C) ▸
                 ├─ MP4 · 最接近原始质量
                 ├─ MP4 · 低质量
                 ├─ MP4 · 中等质量
                 ├─ MP4 · 高质量
                 ├─ MKV · ...
                 └─ ...（共 8 种格式 × 4 种质量 = 32 项）
```

## 注册表布局

所有路径相对于 `HKEY_CURRENT_USER`，`{VERB}` = `FFContextConverter.ConvertTo`：

```text
Software\Classes\*\shell\{VERB}
    (Default) = (未设置)
    MUIVerb = 转换为(&C)
    FFContextConverter = ffctx-menu-v1
    MultiSelectModel = Single
    ExtendedSubCommandsKey\shell
        FFContextConverter.mp4.closest
            MUIVerb = MP4 · 最接近原始质量
            command\(Default) = "<exe>" convert --% "%1" mp4 closest
        ...（32 个扁平条目）
```

`--directory-background` 时使用相同布局，路径改为
`Software\Classes\Directory\Background\shell\{VERB}`。

命令中的 `--%` 让 Windows 命令行解析器停止解释后续参数，`"%1"` 由 Explorer
替换为选中的文件路径并保留引号。输出写在输入文件同目录、同文件名、换成目标扩展名。

安装时会自动清理旧版错误写入的
`Software\Classes\Software\Classes\...` 键（仅删除带本工具标记的键）。

## 已知限制

- 只注册 HKCU，当前用户之外的账户看不到菜单。
- 若系统完全不显示静态级联子菜单，则此版本没有可用的转换入口；这是 Windows 11 对静态注册表菜单的限制。
- 多选文件时 Windows 不会同时传入多个路径；`MultiSelectModel = Single` 明确
  禁用多选。
- 安装/卸载后资源管理器可能需要刷新（重新打开窗口或注销登录）才显示新菜单。
- 非 Windows 平台调用这两个命令会返回错误。
