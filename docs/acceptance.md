# 验收记录

日期：2026-10-23

## 环境

- Windows 11 Pro 10.0.26200（宿主）
- WSL Ubuntu（WSLg，`DISPLAY=:0`）
- Rust 1.99.1
- Slint 1.18.1

## 已执行

### 全量自动化复验（2026-10-23）

| 命令 | 结果 |
|---|---|
| `cargo fmt --all -- --check` | Windows / WSL 均通过 |
| `cargo clippy --all-targets -- -D warnings` | Windows / WSL 均通过 |
| `cargo test --all` | Windows 69 unit + 4 integration；WSL Linux 同源测试全部通过 |
| `cargo build --release` | Windows / WSL 均通过 |
| `cargo tree` Web 运行时检查 | 无 webview / wry / tauri / electron / webkit 依赖 |
| `--capabilities --json` | 修正能力矩阵：Windows 热键/自启由 `Unsupported` 改为 `ReadWrite`；Linux 自启为 `ReadWrite`，热键仍 `Unsupported` |
| 无图形会话（Linux） | `--capabilities` 各项 `Unsupported`（自启除外）；`--list --json` 返回 `exit_code=3`，进程不崩溃 |
| CLI 错误码 | 非法角度=2；不存在的预设/显示器/触控=4；JSON 错误输出含 `ok/error/exit_code` |
| 预设导出/导入 | 导出内容与存储一致；导入后配置逐字节等价（往返稳定） |
| GUI / 单实例 | 发布版进程启动存活；第二实例立即退出；始终只有 1 个进程 |
| 产物 | Windows 便携 zip 重建；Linux tar.gz / AppImage 重建，AppImage `--version` → `display-rig 0.1.0` |

### Windows 11

| 项目 | 结果 |
|---|---|
| `--list` | `GX217UR` 3840x2160@100 scale 1.75 primary；`ltm tv` 2160x1080@60 rot=270 scale 1.50 |
| `--touch-list` | `HID-compliant touch screen` `1d50:8572` 绑定到 `\\.\DISPLAY2`，状态 `pending` |
| `--capabilities --json` | 显示/触控/热键/自启均为 ReadWrite（热键为固定默认组合，自启走计划任务） |
| `--modes GX217UR` | 正常枚举模式 |
| `--preset save smoke` | 成功写入配置目录 |
| `--export` / `--import` | 成功往返 |
| 错误码 | 非法角度=2；不存在的预设/显示器/触控=4 |
| GUI + 托盘 | 进程启动无崩溃；托盘组件创建成功 |
| 单实例 | 第二实例退出，仅保留 1 个进程 |
| 全局热键 | 6 个默认热键中 5 个注册成功；`Ctrl+Alt+1` 被其他程序占用，单条告警，不影响其余热键 |

**说明**：`--touch-list` 中的 `pending` 是保守状态：注册表已有绑定值，但 Pointer 实际映射未即时可读。M7 的修复计划会跳过该状态，避免设备重启循环。

#### Windows 写操作（2026-10-23，用户批准后执行）

| 操作 | 写入结果 | 恢复结果 |
|---|---|---|
| 模式 | `ltm tv` 2160x1080@60 → 600x800@60 | 恢复 2160x1080@60 |
| 旋转 | `ltm tv` 270° → 180° | 恢复 270° |
| 缩放 | `ltm tv` 1.50 → 1.25 | 恢复 1.50 |
| 主屏 | `ltm tv` 设为主屏 | 恢复 `GX217UR` 主屏 |
| 排列 | `ltm tv` 移到 (3840,0) | 恢复 (0,2160) |
| 触控解绑 | 删除 Digimon 值；`--touch-list` 变为未绑定 | — |
| 触控重绑 | 重新写回 DISPLAY2；状态回到 `pending` | 已完成 |

**结论**：显示写操作与触控绑定/解绑均可用，结束状态与验收前一致（2 屏、`GX217UR` 100Hz 主屏、触控绑回 DISPLAY2）。

**本轮修复的缺陷**

1. 能力矩阵误报：Windows 热键/自启已实现却仍为 `Unsupported`；Linux 自启同理。已改为如实上报并加能力位单测。
2. 自动修复门控失效：关闭“自动修复”后，watcher 触发的拓扑/触控事件仍会重绑。新增 `Command::RepairAuto`，受 `config.auto_repair` 门控；手动修复不受影响，并加单测。
3. 触控解绑静默失败：存在性检查用 16 字节缓冲读取长 REG_SZ，返回 `ERROR_MORE_DATA` 被误判为“本就没有绑定”，导致解绑返回成功但值仍在。改为直接 `RegDeleteValueW` 并按 `ERROR_FILE_NOT_FOUND` 区分。
4. 登录后不重放：`desired_touch` 只在应用预设后填充，进程重启/登录自启后自动修复无事可做。现持久化 `last_preset`，启动时恢复触控目标并按“自动修复”开关重放。
5. 自动修复后 UI 不刷新：修复成功后补发一次 `refresh()`。

**已知副作用**：切换主屏/应用布局会唤醒此前被禁用的已连接显示器（本例为笔记本内屏 `TL140ADXP26`），且可能让其它屏回落到注册表刷新率。验收后已通过 CCD 禁用内屏并恢复 100Hz；详见 [known-limitations.md](known-limitations.md)。


### Linux X11（WSLg）

| 项目 | 结果 |
|---|---|
| `xrandr --query` | `rdp-0` 3840x2160@60、`rdp-2` 2160x1080@60 |
| `display-rig --list` | 正确解析两个输出（名称/模式/旋转/缩放） |
| `display-rig --touch-list` | 空表（WSLg 无真实触控设备，合法状态） |
| `display-rig --capabilities --json` | X11 显示/触控/自启 ReadWrite；热键 Unsupported（X11 XGrabKey 未接线） |
| AppImage | 构建成功；`APPIMAGE_EXTRACT_AND_RUN=1 ./DisplayRig-v0.1.0-linux-x86_64.AppImage --version` → `display-rig 0.1.0` |

## 未执行 / 待真实硬件

| 平台 | 项目 | 原因 |
|---|---|---|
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
