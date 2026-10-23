# 已知限制

## 平台

- **Wayland 无统一显示 API**：KDE / GNOME / wlroots 各自实现；其他 Wayland 桌面只能只读或明确不支持。
- **macOS 不在 v1 范围**：没有公开的「触摸设备 → 指定显示器」绑定 API；外接触摸屏通常只落在主屏。
- **GNOME Wayland**：触控映射依赖 GSettings 与显示器 EDID 三元组；vendor/product/serial 缺失时无法绑定。
- **KDE Wayland**：KWin 注销后会重置 `InputDevice.outputName`；应用靠拓扑变化监听重新应用，不保证在注销前最后一刻生效。
- **Sway**：没有主屏写入语义，`primary` 只读。
- **Hyprland**：`input:touchdevice:output` 是全局设置，多触控设备会互相覆盖；没有 primary 概念。
- **Windows**：写 Digimon 注册表需要管理员权限；绑定/解绑会重启 HID 设备，约 1–2 秒触控不可用。

## 功能

- **全局热键**：Windows 已实现固定默认值（`Ctrl+Alt+R` / `←` / `→` / `1` / `2` / `F`），按键被占用时仅该条失败并告警；暂不支持自定义。X11 `XGrabKey` 与 Wayland GlobalShortcuts portal 尚未接线。
- **Windows 触控 `pending` 状态**：注册表已有绑定但 Pointer 映射暂不可读时显示为待生效；自动修复会跳过，避免重启循环。
- **VHF 虚拟触控设备**：已按「空 VID/PID + 路径含 VHF」过滤；其他厂商虚拟设备可能需要追加规则。
- **Hyprland 多触控**：当前后端只设置全局 output，不能按设备分别绑定。
- **托盘**：Slint `SystemTrayIcon` 在某些 Linux 桌面（尤其 GNOME 无 AppIndicator 扩展）可能不可见；主窗口仍可用。
- **文件对话框**：Linux 依赖 xdg-desktop-portal；没有 portal 时导入/导出会失败。
- **中文 IME**：尚未在真实桌面逐项验证 Slint 输入框的中文输入。

## 测试

- 单元测试只覆盖纯逻辑与解析器；**不能替代真实硬件冒烟**。
- WSLg 的 X11 只有一个虚拟 X server，不等价于真实多屏/触控 X11 环境。
- AppImage 已在本机构建并通过 `--version` 冒烟；尚未在真实 Linux 桌面启动 GUI。CI 目前只构建 tar.gz。
- Windows 安装包脚本已提供；本地未安装 `iscc`，由 CI 安装 Inno Setup 后构建。

## 验收状态

详见 [acceptance.md](acceptance.md)。未执行的真实硬件项需要对应桌面环境与用户确认。
