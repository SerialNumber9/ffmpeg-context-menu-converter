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

## 菜单层级（v1.1 可靠布局）

Windows 11 的资源管理器对静态嵌套 `ExtendedSubCommandsKey` 支持不稳定。
为保证菜单真正可用，v1.1 改为：

```text
文件 --右键--> 转换为(&C)        ← 直接点击：MP4 / closest
                 └─ 选择格式与质量
                      ├─ MP4 · 最接近原始质量
                      ├─ MP4 · 低质量
                      ├─ MP4 · 中等质量
                      ├─ MP4 · 高质量
                      ├─ MKV · ...
                      └─ ...（共 8 种格式 × 4 种质量 = 32 项）
```

顶层 `转换为` 自身就是一个普通静态动词（有默认值和 `command`），因此即使
子菜单完全不显示，点击它也能完成默认转换。子菜单使用 `SubCommands`
加 HKCU `CommandStore` 注册，所有质量选项扁平化为一级条目，避免不可靠的
三级级联。

## 注册表布局

所有路径相对于 `HKEY_CURRENT_USER`，`{VERB}` = `FFContextConverter.ConvertTo`：

```text
Software\Classes\*\shell\{VERB}
    (Default) = 转换为(&C)
    FFContextConverter = ffctx-menu-v1
    MultiSelectModel = Single
    command\(Default) = "<exe>" convert --% "%1" mp4 closest
    formats
        MUIVerb = 选择格式与质量(&F)
        SubCommands = FFContextConverter.mp4.closest;FFContextConverter.mp4.low;...
        (Default) = (未设置)

Software\Classes\FFContextConverter.mp4.high\shell\FFContextConverter.mp4.high
    MUIVerb = MP4 · 高质量
    FFContextConverter = ffctx-menu-v1
    command\(Default) = "<exe>" convert --% "%1" mp4 high
```

`--directory-background` 时使用相同布局，路径改为
`Software\Classes\Directory\Background\shell\{VERB}`。

命令中的 `--%` 让 Windows 命令行解析器停止解释后续参数，`"%1"` 由 Explorer
替换为选中的文件路径并保留引号。输出写在输入文件同目录、同文件名、换成目标扩展名。

安装时会自动清理旧版错误写入的
`Software\Classes\Software\Classes\...` 键（仅删除带本工具标记的键）。

## 已知限制

- 只注册 HKCU，当前用户之外的账户看不到菜单。
- 子菜单依赖 `SubCommands`；若系统未展开子菜单，点击顶层 `转换为` 仍会以 MP4 / closest 转换。
- 多选文件时 Windows 不会同时传入多个路径；`MultiSelectModel = Single` 明确
  禁用多选。
- 安装/卸载后资源管理器可能需要刷新（重新打开窗口或注销登录）才显示新菜单。
- 非 Windows 平台调用这两个命令会返回错误。
