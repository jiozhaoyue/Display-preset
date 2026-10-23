# Display Rig

**Display presets and touch-to-display binding for Windows and Linux.**

Native Rust backend + Slint UI. No WebView, Electron, Tauri, HTML/CSS or JavaScript.

Display Rig 把多显示器的模式 / 刷新率 / 旋转 / 缩放 / 排列 / 主屏，与「触控设备绑定到哪块屏」
统一成可保存、可恢复的预设。Windows 与 Linux（X11 + 主流 Wayland 桌面）共用一套核心引擎与 CLI。

## 功能

- **显示预设**：模式、刷新率、旋转、缩放、排列、主屏；模式/布局变更 15 秒确认，超时自动回滚。
- **触控绑定**：Windows Digimon 注册表、X11 `xinput`、KDE KWin D-Bus、GNOME GSettings、Sway / Hyprland。
- **自动修复**：拓扑变化时校验；只在明确未绑定/不一致时重放，避免周期性重启设备。
- **常驻托盘 + 单实例**：关闭主窗口隐藏到托盘；第二次启动唤起已有窗口。
- **开机自启**：Windows 计划任务 / Linux XDG autostart。
- **Windows 全局热键**：`Ctrl+Alt+R` 旋转主屏 90°；`Ctrl+Alt+←/→` 左/右转；`Ctrl+Alt+1/2` 应用预设；`Ctrl+Alt+F` 修复。
- **CLI 全量能力**：GUI 只是薄壳，所有写操作可脚本化。
- **预设导入/导出**：版本化 JSON（`display-preset/v1`），按 EDID / 接口路径匹配物理显示器。

## 平台支持

| 平台 | 显示管理 | 触控绑定 |
|---|---|---|
| Windows 10/11 | 全量 | 全量（Digimon，需管理员） |
| Linux X11 | 全量 | 全量（xinput） |
| KDE Plasma 6 Wayland | 全量 | 全量（KWin D-Bus） |
| GNOME 45+ Wayland | 全量 | 全量（GSettings） |
| Sway | 全量 | 全量（`map_to_output`） |
| Hyprland | 全量 | 全局（`input:touchdevice:output`） |
| 其他 Wayland 桌面 | 只读/不支持 | 不支持 |
| macOS | 不在 v1 | 不支持 |

没有公开的「触摸设备 → 指定显示器」绑定 API 的平台上，应用会明确显示不支持，而不是给出假功能。

## 构建

```bash
cargo build --release
```

- Windows：`target/release/display-rig.exe`
- Linux：`target/release/display-rig`

依赖、打包、平台能力矩阵见 [docs/build.md](docs/build.md)。

## 使用

```bash
# GUI
display-rig

# 只读
display-rig --list
display-rig --touch-list
display-rig --capabilities --json

# 预设
display-rig --preset save work
display-rig --preset apply work
```

完整命令与退出码见 [docs/cli.md](docs/cli.md)。

## 状态与限制

- 验收记录：[docs/acceptance.md](docs/acceptance.md)
- 已知限制：[docs/known-limitations.md](docs/known-limitations.md)
- 当前测试：65 项单元测试 + 4 项 CLI 集成测试；Windows 与 WSL Linux 构建均通过。
- 真实硬件写操作（模式/旋转/排列/触控绑定）与 KDE/GNOME/Sway/Hyprland 真机冒烟仍需在对应桌面环境执行。

## 许可证

- 项目：MIT，见 [LICENSE](LICENSE)。
- UI：Slint 1.18，Royalty-Free 2.0（归属显示在应用「设置」页）。
- 基线：TouchBind（MIT）；原始许可证见 [legacy/touchbind/LICENSE](legacy/touchbind/LICENSE)，归属见 [NOTICE](NOTICE)。
