# 平台调研记录（2026-10-23）

> 本文件只记录事实与来源，供实现与复查使用。结论已沉淀到 `design.md`。

## 1. 触控设备 → 显示器绑定

### Windows

- TouchBind 现有实现：枚举 HID digitizer，写 `HKLM\SOFTWARE\Microsoft\Wisp\Pen\Digimon`，重启触控设备并验证。
- 参考：`jiozhaoyue/touchbind` 的 `src/platform/windows.rs`。

### Linux X11

- 命令：`xinput map-to-output <device-id|name> <output>`
- 输出名来自 `xrandr`，设备来自 `xinput list`。
- 来源：
  - https://askubuntu.com/questions/1061452/making-xinput-map-to-output-permanent
  - https://unix.stackexchange.com/questions/720419/map-touch-display-of-the-same-type-with-xinput-which-is-which
  - https://techoverflow.net/2026/09/29/how-to-map-two-touchscreens-to-two-monitors-on-one-x-server/

### KDE Plasma Wayland

- KWin D-Bus 暴露输入设备的 `outputName` 属性：
  - 对象路径：`/org/kde/KWin/InputDevice/eventN`
  - 接口：`org.kde.KWin.InputDevice`
  - 属性：`outputName`
- 手工命令：
  ```bash
  busctl --user get-property org.kde.KWin /org/kde/KWin/InputDevice/event24 org.kde.KWin.InputDevice name
  kscreen-doctor -o
  busctl --user set-property org.kde.KWin /org/kde/KWin/InputDevice/event24 org.kde.KWin.InputDevice outputName s "HDMI-A-1"
  ```
- 注意：KWin 注销后重置映射，需要应用在登录/热插拔时重放。
- 来源：
  - https://discuss.kde.org/t/when-connecting-an-external-touchscreen-monitor-touch-input-is-registered-on-the-built-in-screen/5655/15
  - https://bugs.kde.org/show_bug.cgi?id=521788

### GNOME Wayland

- GSettings 可重定位 schema：
  - schema：`org.gnome.desktop.peripherals.touchscreen`
  - path：`/org/gnome/desktop/peripherals/touchscreens/<vendor>:<product>/`
  - key：`output`，值形如 `['DEL', 'DELL S2722QC', '59PKLD3']`
- 命令：
  ```bash
  gsettings list-recursively org.gnome.desktop.peripherals.touchscreen:/org/gnome/desktop/peripherals/touchscreens/04f3:2d4a/
  gsettings set org.gnome.desktop.peripherals.touchscreen:/org/gnome/desktop/peripherals/touchscreens/04f3:2d4a/ output "['DEL', 'DELL S2722QC', '59PKLD3']"
  ```
- 显示器三元组来自 `~/.config/monitors.xml` 或 Mutter `DisplayConfig`。
- 来源：
  - http://who-t.blogspot.com/2024/03/enforcing-touchscreen-mapping-in-gnome.html
  - https://github.com/Nbreier26/fix-touchscreen-gnome

### Sway

- 运行时：`swaymsg input <identifier> map_to_output <output>`
- 设备列表：`swaymsg -t get_inputs -r`
- 来源：https://man.archlinux.org/man/sway-input.5

### Hyprland

- 关键词：`input:touchdevice:output`；也支持 per-device 配置。
- 设备列表：`hyprctl devices -j`
- 参考：
  - https://wiki.hypr.land/configuring/core/devices/
  - https://github.com/hyprwm/Hyprland/issues/3538

### macOS

- 没有公开的“触摸设备 → 指定显示器”绑定 API；外接触摸屏通常只映射到主屏。
- 来源：
  - https://discussions.apple.com/thread/255193660
  - https://apple.stackexchange.com/questions/370761/touch-input-from-external-monitor-is-recognized-on-the-wrong-screen
- 结论：v1 明确不支持。

## 2. 显示配置

### Windows

- CCD API：`GetDisplayConfigBufferSizes`、`QueryDisplayConfig`、`SetDisplayConfig`。
- 传统 API：`EnumDisplaySettingsExW`、`ChangeDisplaySettingsExW`、`DEVMODE`。

### Linux X11

- `xrandr --query` / `--output ... --mode ... --rate ... --rotate ... --pos ... --primary`。

### KDE Wayland

- `kscreen-doctor -o` 读输出；写操作用 `kscreen-doctor output.<name>.<property>`。
- 参考：https://invent.kde.org/plasma/libkscreen

### GNOME Wayland

- `org.gnome.Mutter.DisplayConfig`：
  - `GetCurrentState` → serial + monitors + logical_monitors
  - `ApplyMonitorsConfig(serial, method, logical_monitors, properties)`

### wlroots

- `wlr-randr --json` / `--output ... --mode ... --transform ... --pos ... --scale ...`
- Sway：`swaymsg -t get_outputs -r`、`swaymsg output ...`
- Hyprland：`hyprctl monitors -j`、`hyprctl keyword monitor ...`

## 3. GUI 框架调研

| 框架 | 版本（2026-10） | 托盘 | 原生/无 WebView | 备注 |
|---|---|---|---|---|
| Slint | 1.18.1（2026-09-21） | 2026-05 已支持（issue #6053 关闭） | 是 | 声明式 `.slint`；体积小；桌面特性仍在完善 |
| Avalonia | 12.1.4（2026-10-09） | 是 | 是 | Wayland 12.1 原生；桌面完成度最高 |
| Compose Multiplatform | 1.12.2（2026-10-15） | 是（Compose Desktop / 第三方） | 是 | JVM；声明式；最接近 Kotlin 安卓写法 |
| Qt 6 Widgets | 6.x | 是 | 是 | 最成熟；代码量与打包体积最大 |

- Slint 系统托盘：https://github.com/slint-ui/slint/issues/6053
- Slint 桌面化路线：https://slint.dev/blog/making-slint-desktop-ready
- Avalonia Wayland：https://avaloniaui.net/blog/bringing-wayland-support-to-avalonia
- Compose Desktop：https://kotlinlang.org/docs/multiplatform/compose-desktop-components.html

## 4. 实机验证记录（2026-10-23，Windows 11）

- `display-rig --list`：读取到 `GX217UR`，3840x2160@100Hz，scale 1.75，`\\.\DISPLAY1`。
- `display-rig --touch-list`：枚举到 2 个触控设备：
  - `1d50:8572` / “HID-compliant touch screen”，Digimon 绑定到 `\\.\DISPLAY2`（EDID 名 `ltm tv`）。
  - VHF 虚拟触控设备，VID/PID 为空，未绑定。
- 结论：M7 需要过滤 VHF 虚拟设备（空 VID/PID），否则会把系统虚拟设备当成真实触控屏。

## 5. 待实现阶段验证的点

- [ ] Slint 1.18 `SystemTrayIcon` 在 Windows 与 Linux（KDE/GNOME/wlroots）的实际行为
- [ ] Slint 中文 IME（Windows 微软拼音）在文本输入框中的表现
- [ ] `kscreen-doctor -j` 是否在目标 KDE 版本可用
- [ ] Hyprland 触控 `output` 关键字的版本差异
- [ ] GNOME Mutter `ApplyMonitorsConfig` 在 GNOME 45/46/47 的 serial 行为
- [ ] Sway 是否支持 `primary` 语义（不支持则标记只读）
