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

## 菜单层级

```text
文件 --右键--> 转换为
                 ├─ MP4        ← 直接点击 = closest 质量
                 │    └─ 最接近原始质量 / 低质量 / 中等质量 / 高质量
                 ├─ MKV
                 ├─ WebM
                 ├─ MP3
                 ├─ M4A
                 ├─ FLAC
                 ├─ WAV
                 └─ OGG
```

Windows 资源管理器对静态注册表的级联菜单支持依赖 `ExtendedSubCommandsKey`。
我们嵌套了两层该键，以实现"转换为 → 格式 → 质量"三级结构。部分 Windows 版本
不会展开第二层嵌套级联；因此每个格式项本身也带有一个 `command` 默认值，
点击格式项即使用默认 `closest` 质量转换，不悬停展开质量子菜单也能工作。

## 注册表布局

所有路径相对于 `HKEY_CURRENT_USER`，`{VERB}` = `FFContextConverter.ConvertTo`：
级联父键（`{VERB}`、各 `ExtendedSubCommandsKey\shell`）的默认值保持
"(数值未设置)"，这是 Windows 级联菜单的要求。

```text
Software\Classes\*\shell\{VERB}
    MUIVerb = 转换为(&C)
    FFContextConverter = ffctx-menu-v1        (所有权标记)
    ExtendedSubCommandsKey\shell
        mp4
            MUIVerb = MP4
            MultiSelectModel = Single
            FFContextConverter = ffctx-menu-v1
            command\(Default) = "<exe>" convert --% "%1" mp4 closest
            ExtendedSubCommandsKey\shell
                closest | low | medium | high
                    MUIVerb = 最接近原始质量 | 低质量 | 中等质量 | 高质量
                    command\(Default) = "<exe>" convert --% "%1" mp4 <quality>
        ... (每个格式重复)
```

`--directory-background` 时使用相同布局，路径改为
`Software\Classes\Directory\Background\shell\{VERB}`。

命令中的 `--%` 让 Windows 命令行解析器停止解释后续参数，`"%1"` 由 Explorer
替换为选中的文件路径并保留引号，避免路径中的空格或特殊字符造成参数注入。
`src/cli.rs` 的解析器也接受这个字面量 `--%` token（在 `convert` 参数中忽略它），
因此注册的命令即使被直接传给 `ffctx`（例如测试或调试）也能正常解析。
`ffctx convert` 的输出写在输入文件同目录、同文件名、换成目标扩展名。

## 已知限制

- 只注册 HKCU，当前用户之外的账户看不到菜单。
- 静态级联菜单的层级深度依赖资源管理器版本；不被支持时质量子菜单可能不显示，
  但点击格式项仍会以 `closest` 质量转换。
- 多选文件时 Windows 不会同时传入多个路径；`MultiSelectModel = Single` 明确
  禁用多选。
- 安装/卸载后资源管理器可能需要刷新（重新打开窗口或注销登录）才显示新菜单。
- 非 Windows 平台调用这两个命令会返回错误。
