# 验收记录

日期：2026-10-23

## 环境

- Windows 11 Pro 10.0.26200（宿主）
- WSL Ubuntu（WSLg，`DISPLAY=:0`）
- Rust 1.99.1
- Slint 1.18.1

## 已执行

### Windows 11

| 项目 | 结果 |
|---|---|
| `--list` | `GX217UR` 3840x2160@100 scale 1.75 primary；`ltm tv` 2160x1080@60 rot=270 scale 1.50 |
| `--touch-list` | `HID-compliant touch screen` `1d50:8572` 绑定到 `\\.\DISPLAY2`，状态 `pending` |
| `--capabilities --json` | 显示/触控均为 ReadWrite；热键/自启 Unsupported |
| `--modes GX217UR` | 正常枚举模式 |
| `--preset save smoke` | 成功写入配置目录 |
| `--export` / `--import` | 成功往返 |
| 错误码 | 非法角度=2；不存在的预设/显示器/触控=4 |
| GUI + 托盘 | 进程启动无崩溃；托盘组件创建成功 |
| 单实例 | 第二实例退出，仅保留 1 个进程 |
| 全局热键 | 6 个默认热键中 5 个注册成功；`Ctrl+Alt+1` 被其他程序占用，单条告警，不影响其余热键 |

**说明**：`--touch-list` 中的 `pending` 是保守状态：注册表已有绑定值，但 Pointer 实际映射未即时可读。M7 的修复计划会跳过该状态，避免设备重启循环。

### Linux X11（WSLg）

| 项目 | 结果 |
|---|---|
| `xrandr --query` | `rdp-0` 3840x2160@60、`rdp-2` 2160x1080@60 |
| `display-rig --list` | 正确解析两个输出（名称/模式/旋转/缩放） |
| `display-rig --touch-list` | 空表（WSLg 无真实触控设备，合法状态） |
| `display-rig --capabilities --json` | X11 显示/触控 ReadWrite；热键/自启 Unsupported |
| AppImage | 构建成功；`APPIMAGE_EXTRACT_AND_RUN=1 ./DisplayRig-v0.1.0-linux-x86_64.AppImage --version` → `display-rig 0.1.0` |

## 未执行 / 待真实硬件

| 平台 | 项目 | 原因 |
|---|---|---|
| Windows | 模式/旋转/主屏/排列写入 | 会改动当前双屏配置，需用户确认 |
| Windows | 触控绑定/解绑 | 需要管理员并会重启 HID 设备，需用户确认 |
| KDE Plasma Wayland | 全部写操作 + 注销重登 | 无物理 KDE 桌面 |
| GNOME Wayland | 全部写操作 + GSettings 映射 | 无物理 GNOME 桌面 |
| Sway | 输出/触控映射 | 无物理 Sway 桌面 |
| Hyprland | 输出/触控映射 | 无物理 Hyprland 桌面 |
| 所有平台 | 中文 IME | 需要人工在真实桌面输入 |

## 复现命令

```bash
# Windows 只读
target/release/display-rig.exe --list
target/release/display-rig.exe --touch-list
target/release/display-rig.exe --capabilities --json

# Linux X11（WSLg）
MSYS_NO_PATHCONV=1 wsl.exe -d Ubuntu -- bash scripts/wsl-x11-smoke.sh
```
