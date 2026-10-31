# Display Rig CLI

所有写操作都可脚本化；GUI 只是同一套 `Platform` 后端的薄壳。

## 命令

```bash
display-rig --version
display-rig --capabilities [--json]
display-rig --list [--json]
display-rig --touch-list [--json]
display-rig --modes <display> [--json]
display-rig --mode <display> <WxH@Hz>
display-rig --rotate <display> <0|90|180|270>
display-rig --scale <display> <factor>
display-rig --primary <display>
display-rig --layout '<json>'
display-rig --touch-bind <device> <display>
display-rig --touch-unbind <device>
display-rig --repair
display-rig --preset <apply|save> <name>
display-rig --export <file>
display-rig --import <file>
```

`<display>` 可以是 connector（如 `\\.\DISPLAY1`、`HDMI-1`、`HDMI-A-1`）或显示器名称。
`<device>` 可以是设备名、`vendor:product`（如 `1d50:8572`）或平台路径。

## 布局 JSON

```json
[
  { "connector": "HDMI-A-1", "x": 0, "y": 0 },
  { "connector": "DP-1", "x": 1920, "y": 0 }
]
```

## 退出码

| 码 | 含义 |
|---|---|
| 0 | 成功 |
| 2 | 参数错误 |
| 3 | 平台不支持 |
| 4 | 目标不存在 |
| 5 | 权限不足 |
| 6 | 平台命令失败 |
| 7 | 超时/已回滚 |

## 平台说明

- Windows：触控绑定写入 `HKLM\SOFTWARE\Microsoft\Wisp\Pen\Digimon`，需要管理员权限；绑定/解绑会重启 HID 设备。
- Linux X11：`xrandr` / `xinput`；触控映射在注销后需要重新应用。
- KDE Wayland：`kscreen-doctor` + KWin D-Bus `outputName`。
- GNOME Wayland：Mutter `DisplayConfig` + GSettings touchscreen schema。
- Sway / Hyprland：`swaymsg` / `hyprctl`；Hyprland 的触控 output 是全局设置。
- 其他 Wayland 桌面：只读或不支持，`--capabilities` 会给出说明。
- macOS：v1.1 只读引导；`--version` / `--capabilities [--json]` 如实输出能力矩阵（全部
  `Unsupported`），`--list` / `--modes` / `--touch-list` 与全部写操作返回退出码 3，不崩溃。

## 预设

预设是版本化 JSON（`display-preset/v1`），按 EDID / 接口路径匹配物理显示器。
`--repair` 使用存储中的第一个预设作为触控修复目标；`--preset apply` 会记录“最近应用的预设”，
GUI 下次启动/登录时据此恢复触控修复目标并重放（受设置中的“自动修复”开关门控）。
