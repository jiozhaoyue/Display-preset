# 技术设计：多平台重构

## 1. 决策摘要

| 项 | 决策 |
|---|---|
| 产品名 | **Display Rig** |
| 二进制 / 配置目录 | `display-rig` |
| 代码基线 | `jiozhaoyue/touchbind`（Rust + egui） |
| GUI 框架 | **Slint 1.18.x**（声明式 `.slint`，原生渲染，无 WebView） |
| 后端语言 | **Rust stable**（保留并重构现有平台代码） |
| v1 平台 | Windows 10/11、Linux X11、KDE/GNOME/wlroots Wayland |
| macOS | v1 不做写操作；v1.1 引导子任务 `macos-bootstrap`：编译通过 + 只读 + 如实能力矩阵 |
| 资源预算 | Windows exe ≤ 10 MB；AppImage ≤ 8 MB；空闲内存（Windows 工作集）≤ 40 MB（PRD R15） |
| Web 技术 | 禁止 WebView / HTML / CSS / JS / Web 运行时 |

选 Slint 的理由：原生渲染、单文件体积小、声明式 UI 与“薄壳”目标一致；系统托盘能力已在 2026-05 落地；Rust 后端最适合 Win32 / X11 / D-Bus / CoreGraphics 这类 FFI 与子进程编排。代价是控件与无障碍生态弱于 Qt/Avalonia，复杂表单需组合标准控件。

## 2. 架构分层

单 crate + 模块化，避免 workspace 的额外样板；平台相关依赖全部 `cfg` 门控。

```
src/
  main.rs                # 入口：单实例、日志、CLI 分流、启动 UI/托盘
  cli.rs                 # 参数解析 + 机器可读输出 + 退出码
  app.rs                 # 应用编排：命令队列、worker、事件广播
  core/
    mod.rs
    model.rs             # Display/Mode/Layout/Touch/Preset 数据结构
    identity.rs          # EDID/接口路径匹配与稳定 ID
    capability.rs        # 能力矩阵
    plan.rs              # ApplyPlan：快照 → 应用 → 验证 → 回滚
    preset.rs            # schema v1、导入导出、迁移
    error.rs             # 结构化错误 + 退出码映射
  platform/
    mod.rs               # Platform trait、事件、命令执行器（超时/LC_ALL=C）
    mock.rs              # 测试与 CI 用内存实现
    windows.rs           # CCD + Digimon + 热键 + 自启
    linux/
      mod.rs             # 会话探测（X11/Wayland、桌面识别）
      x11.rs             # xrandr + xinput
      kde.rs             # kscreen-doctor + KWin D-Bus
      gnome.rs           # Mutter DisplayConfig D-Bus + GSettings
      wlroots.rs         # swaymsg / hyprctl / wlr-randr
    unsupported.rs       # 明确不支持时的只读/报错实现
  store.rs               # 配置与预设持久化（原子写 + .bak）
  watcher.rs             # 热插拔/拓扑变化监听
  autostart.rs           # Windows 计划任务/注册表；Linux XDG autostart
  hotkeys.rs             # Windows RegisterHotKey；X11 XGrabKey；Wayland 尽力
  ui/
    mod.rs               # Slint 组件加载、ViewModel、事件桥
    tray.rs              # 托盘（优先 Slint SystemTrayIcon，必要时 tray-icon）
    dialogs.rs           # 15 秒确认/回滚对话框
ui/
  main.slint
  display_card.slint
  layout_canvas.slint
  touch_panel.slint
  preset_panel.slint
  settings_panel.slint
  log_panel.slint
  confirm_dialog.slint
```

## 3. 核心模型

### 3.1 显示器身份

```rust
pub struct DisplayId {
    pub connector: String,          // 平台输出名，如 \\.\DISPLAY1 / HDMI-1 / HDMI-A-1
    pub edid_vendor: Option<String>,
    pub edid_product: Option<String>,
    pub edid_serial: Option<String>,
    pub interface_path: Option<String>, // Windows 设备接口路径
}
```

匹配优先级：`edid_vendor + edid_product + edid_serial` → `interface_path` → `connector` → 位置/索引（带警告）。预设只存前三类稳定标识，不存临时索引。

### 3.2 能力矩阵

```rust
pub enum Access { ReadOnly, ReadWrite, Unsupported }

pub struct Capabilities {
    pub displays: Access,
    pub modes: Access,
    pub rotation: Access,
    pub scale: Access,
    pub primary: Access,
    pub layout: Access,
    pub touch_binding: Access,
    pub touch_auto_repair: Access,
    pub hotkeys: Access,
    pub autostart: Access,
    pub notes: Vec<String>, // 例如 “Wayland 会话，触控映射依赖 KWin D-Bus”
}
```

`--capabilities --json` 直接序列化该结构。UI 依据 `Access` 决定控件可用性，禁止“看似可点但必然失败”。

### 3.3 预设 schema v1

```json
{
  "schema": "display-preset/v1",
  "name": "竖屏观影",
  "displays": [
    {
      "match": { "vendor": "DEL", "product": "DELL S2722QC", "serial": "59PKLD3" },
      "mode": { "width": 1920, "height": 1080, "refresh": 60.0 },
      "rotation": 0,
      "scale": 1.0,
      "primary": true,
      "position": { "x": 0, "y": 0 }
    }
  ],
  "touch": [
    {
      "match": { "vendor_id": "04f3", "product_id": "2d4a", "name": "ELAN Touchscreen" },
      "display": { "vendor": "DEL", "product": "DELL S2722QC", "serial": "59PKLD3" }
    }
  ]
}
```

字段缺失 = 不修改该项。导入时做 schema 版本检查与未知字段保留（向前兼容）。

## 4. 平台能力矩阵

| 能力 | Windows | X11 | KDE Wayland | GNOME Wayland | Sway | Hyprland | 其他 |
|---|---|---|---|---|---|---|---|
| 枚举显示器 | CCD | xrandr | `kscreen-doctor -o` | Mutter `GetCurrentState` | `swaymsg -t get_outputs` | `hyprctl monitors -j` | `/sys/class/drm` 只读 |
| 模式/刷新率 | `EnumDisplaySettingsExW` | xrandr | kscreen-doctor | Mutter modes | `swaymsg output` | `hyprctl keyword monitor` | 只读 |
| 旋转 | `ChangeDisplaySettingsExW` | `xrandr --rotate` | kscreen-doctor rotation | Mutter transform | `swaymsg output ... transform` | monitor rule transform | 只读 |
| 缩放 | 读取为主（公开 API 有限） | `xrandr --scale` 尽力 | kscreen-doctor scale | Mutter scale | `swaymsg output ... scale` | monitor rule scale | 只读 |
| 主屏 | CCD `SetDisplayConfig` | `xrandr --primary` | kscreen-doctor primary | Mutter primary | 视版本，可能不支持 | 视版本，可能不支持 | 只读 |
| 排列 | CCD | `xrandr --pos` | kscreen-doctor position | Mutter position | `swaymsg output ... position` | monitor rule position | 只读 |
| 触控绑定 | Digimon 注册表 | `xinput map-to-output` | KWin `InputDevice.outputName` | GSettings touchscreen schema | `swaymsg input ... map_to_output` | `input:touchdevice:output` | 不支持 |
| 全局热键 | `RegisterHotKey` | `XGrabKey` | GlobalShortcuts portal 尽力 | GlobalShortcuts portal 尽力 | 合成器配置 | 合成器配置 | 不支持 |
| 开机自启 | 计划任务/注册表 | XDG autostart | XDG autostart | XDG autostart | XDG autostart | XDG autostart | XDG |

“只读”不是失败：`list_*` 返回数据，写操作返回 `Unsupported` 并附带可操作提示。

## 5. 平台后端实现

### 5.1 Windows

- 枚举/应用：`GetDisplayConfigBufferSizes` → `QueryDisplayConfig` → `SetDisplayConfig`；模式回退用 `EnumDisplaySettingsExW` / `ChangeDisplaySettingsExW`。
- 旋转：`DEVMODE.dmDisplayOrientation` 或 CCD rotation。
- 主屏/排列：CCD source/target mode 的 position 与 `DISPLAYCONFIG_SOURCE_MODE`。
- 缩放：公开 API 不提供逐屏 DPI 写入；保持现有“可读不可写”的降级，或在 `SetDisplayConfig` 支持的场景下写。
- 触控：枚举 HID digitizer（Raw Input / SetupAPI），写 `HKLM\SOFTWARE\Microsoft\Wisp\Pen\Digimon`，重启设备并验证映射。
- 权限：默认 `asInvoker`；写 Digimon 需要管理员时，检测令牌并提示“以管理员身份重启”，不在每次启动强制 UAC。
- 热键：`RegisterHotKey`，失败项单独告警，不影响其他热键。

### 5.2 Linux 会话探测

启动时判断：

1. `WAYLAND_DISPLAY` / `XDG_SESSION_TYPE` → Wayland；
2. `XDG_CURRENT_DESKTOP` 含 `KDE` → KDE；含 `GNOME` → GNOME；含 `sway` / `Hyprland` → 对应后端；
3. 无法识别 → `unsupported` 只读后端。

命令执行统一封装：`LC_ALL=C`、超时（默认 10s）、捕获 stdout/stderr、非零退出码转结构化错误。

### 5.3 X11

- 显示：`xrandr --query` 解析；写操作用 `xrandr --output <name> --mode <w>x<h> --rate <hz> --rotate <normal|left|right|inverted> --pos <x>x<y> --primary`。
- 触控：`xinput list --short` 找设备；`xinput map-to-output <id> <output>`。
- 解析器隔离并用真实输出做 fixture 测试；不使用本地化文本。

### 5.4 KDE Wayland

- 显示：优先 `kscreen-doctor -j`（若版本支持 JSON），否则解析 `kscreen-doctor -o`；写操作用 `kscreen-doctor output.<name>.<property>`。
- 触控：遍历 `/org/kde/KWin/InputDevice/eventN`，读 `org.kde.KWin.InputDevice.name`；把 `outputName` 设为 kscreen 输出名（`busctl --user set-property ...` 或 zbus 直连）。
- KWin 注销后重置映射：应用启动 + 热插拔时重新应用；必要时提供“登录后自动修复”开关。

### 5.5 GNOME Wayland

- 显示：D-Bus `org.gnome.Mutter.DisplayConfig`：
  - `GetCurrentState` 获取 serial、monitors、logical_monitors；
  - `ApplyMonitorsConfig(serial, method, logical_monitors, properties)` 应用；
  - serial 过期时重读并重试一次。
- 触控：GSettings 可重定位 schema：
  - 路径 `/org/gnome/desktop/peripherals/touchscreens/<vendor>:<product>/`；
  - 键 `output`，值 `['<vendor>', '<product>', '<serial>']`；
  - 设备 vendor/product 从 `/proc/bus/input/devices` 或 udev 读取。

### 5.6 wlroots（Sway / Hyprland）

- Sway：
  - 读：`swaymsg -t get_outputs -r`、`swaymsg -t get_inputs -r`；
  - 写：`swaymsg output <name> mode <w>x<h>@<hz>` / `transform <n>` / `position <x> <y>` / `scale <f>`；
  - 触控：`swaymsg input <identifier> map_to_output <output>`。
- Hyprland：
  - 读：`hyprctl monitors -j`、`hyprctl devices -j`；
  - 写：`hyprctl keyword monitor "<name>,<res>@<hz>,<x>x<y>,<scale>"`；
  - 触控：按版本探测 `input:touchdevice:output` 或 per-device `device:<name>:output`；失败返回 `Unsupported` 并提示手动配置。
- 通用：`wlr-randr --json` 作为只读/写入后备。

## 6. UI 设计（Slint）

### 6.1 组件

- `main.slint`：顶部状态栏（平台/会话/能力摘要）、五个页签、底部日志摘要。
- `display_card.slint`：每屏一张卡，模式/刷新率/缩放/旋转下拉 + 主屏按钮 + 只读徽标。
- `layout_canvas.slint`：按真实坐标等比绘制矩形，`TouchArea` 拖拽；拖拽结束发出 `layout-changed`，由后端生成 `ApplyPlan`。
- `touch_panel.slint`：设备列表、绑定状态徽标、绑定/解绑按钮；不支持的平台显示说明。
- `preset_panel.slint`：预设列表、应用/保存/导入/导出。
- `settings_panel.slint`：自启、热键、语言、日志级别、自动修复。
- `log_panel.slint`：环形缓冲日志。
- `confirm_dialog.slint`：15 秒倒计时 + “保留/还原”。

布局画布是唯一应用特有的自绘交互；按钮、下拉、列表、对话框全部使用 Slint 标准控件，不自研控件库。

### 6.2 线程与事件

- 主线程：Slint 事件循环。
- `AppService` 工作线程：接收 `Command`，调用平台后端，发出 `Event`。
- `watcher` 线程：轮询/监听拓扑变化，发出 `Event::TopologyChanged`。
- UI 回调只做参数打包与 `send`，不阻塞；结果通过 `slint::invoke_from_event_loop` 回投。
- 所有平台命令带超时；超时走 `ApplyPlan` 回滚。

### 6.3 托盘

优先 Slint 1.18 的 `SystemTrayIcon`；若某平台行为不完整（典型：GNOME 需要 AppIndicator 扩展），回退到 `tray-icon` crate，并在 UI 中提示“托盘不可用，主窗口仍可使用”。

## 7. 应用编排与回滚

`ApplyPlan` 固定四步：

1. **Snapshot**：读取当前显示器/触控状态；
2. **Apply**：按计划逐项写；
3. **Verify**：重新读取并比对；
4. **Rollback**：任一步失败或用户 15 秒未确认 → 还原 snapshot。

显示模式/布局变更必须走确认对话框；纯触控绑定可配置是否需要确认。所有写操作记录到日志（含命令、退出码、耗时）。

## 8. 持久化

- 配置目录：`directories` crate；Windows `%APPDATA%\display-preset`，Linux `$XDG_CONFIG_HOME/display-preset`。
- `config.json`：设置、热键、自启状态。
- `presets.json`：命名预设，schema v1。
- 原子写：同目录临时文件 + `rename`；写前轮换 `.bak`；损坏时回退 `.bak` 并告警。
- 日志：文件 + 内存环形缓冲；默认 info，可调。

## 9. CLI 与退出码

```
display-preset --capabilities [--json]
display-preset --list [--json]
display-preset --modes <display>
display-preset --mode <display> <w>x<h>@<hz>
display-preset --rotate <display> <0|90|180|270>
display-preset --scale <display> <factor>
display-preset --primary <display>
display-preset --layout <json>
display-preset --touch-list
display-preset --touch-bind <device> <display>
display-preset --touch-unbind <device>
display-preset --repair
display-preset --preset <apply|save> <name>
display-preset --export <file> | --import <file>
```

退出码：`0` 成功；`2` 参数错误；`3` 平台不支持；`4` 目标不存在；`5` 权限不足；`6` 平台命令失败；`7` 超时/已回滚。

## 10. 打包、CI 与许可

- Windows：`cargo build --release` + Inno Setup；便携 zip；图标/清单；DPI aware。
- Linux：AppImage（appimagetool/linuxdeploy）+ tar.gz；`.desktop` + 图标；XDG autostart。
- CI：GitHub Actions `windows-latest` + `ubuntu-latest`；`cargo fmt --check`、`clippy -D warnings`、`test`、`build --release`；Linux 安装 Slint 运行依赖。
- Slint 许可：Royalty-Free 2.0，About 中保留归属；项目 MIT。
- 不在 CI 中执行真实平台写操作；真实冒烟放手工矩阵。

### 10.5 资源预算与轻量化

目标与基线见 PRD R15。手段按「无风险 → 需 A/B」排序：

1. **Release profile**（无行为风险，先行）：
   ```toml
   [profile.release]
   opt-level = "s"        # 原 opt-level = 2；体积优先（可再 A/B 对比 "z"）
   lto = "fat"            # 原 "thin"
   codegen-units = 1
   panic = "abort"        # 已核实代码无 catch_unwind 依赖
   strip = "symbols"
   ```
   注意：`panic = "abort"` 后进程崩溃直接退出（无 unwind 清理）；CLI 与常驻 UI 均可接受，回滚方案是单独 revert 该行。
2. **Slint 特性裁剪**：`default-features = false` + 显式 `["std", "backend-winit", "renderer-femtovg", "accessibility"]`。裁剪后必须验证：Linux 上 X11 与 Wayland 支持未被裁掉（`backend-winit` 需带 x11/wayland 能力）、托盘 `SystemTrayIcon` 仍可用。无障碍（accessibility）**保留，不得裁剪**。
3. **渲染器 A/B**：同条件下对比 `renderer-femtovg`（GPU 渲染，现默认）与 `renderer-software`（CPU 渲染，可去掉 GL 栈）的产物体积与 CLI 冒烟。取「达标且 UI 无回归」者；`renderer-software` 需用户确认外观与布局画布拖拽流畅度后才可定稿。两者均超预算 → 停下报告，不放宽预算。
4. **rfd 后端**：Linux 改 `rfd = { version = "0.17", default-features = false, features = ["xdg-portal"] }`，避免拉入 GTK3（体积 + 运行内存）；Windows/macOS 的 rfd 为原生实现，不受影响。改动后真机验证导入/导出对话框仍可用。
5. **测量与记录**：`docs/footprint.md` 记录优化前后体积（Windows exe、WSL 构建的 Linux ELF、CI 重打包的 AppImage）与内存实测流程（用户启动 GUI → 任务管理器工作集 / `ps -o rss=`）。代理只做构建与体积测量，**禁止启动 GUI**。
6. **验收**：fmt/clippy/test 全绿；`--version` / `--list` / `--capabilities --json` CLI 冒烟通过；`cargo tree` 无 Web 运行时依赖。

## 11. 测试策略

- 单元测试：身份匹配、预设往返、`ApplyPlan` 回滚、能力矩阵、命令解析器（用真实输出 fixture）。
- `MockPlatform`：模拟缺失命令、权限拒绝、部分成功、拓扑变化。
- CLI 集成：`assert_cmd` + `DP_PLATFORM=mock`，验证退出码与 JSON 输出。
- 真实冒烟矩阵：Windows 11；Ubuntu GNOME Wayland；Fedora KDE Wayland；Arch Sway；Arch Hyprland。每项记录命令、输出、结果。
- UI 冒烟：启动、托盘、页签切换、只读徽标、15 秒确认对话框。

## 12. 风险与缓解

| 风险 | 影响 | 缓解 |
|---|---|---|
| Wayland 合成器 API/版本差异 | 写入失败或行为不一致 | 运行时能力探测；版本分支；fixture 测试；明确降级 |
| GNOME Mutter serial 竞态 | 应用失败 | 重读 serial 重试一次；失败回滚 |
| KDE 注销后触控映射重置 | 重启后失效 | 启动/热插拔自动重放；提供自启修复 |
| GNOME 托盘需要 AppIndicator 扩展 | 无托盘图标 | 检测并提示；主窗口可用 |
| Slint 托盘/IME 边界行为 | 托盘或中文输入异常 | 优先内置托盘；保留 `tray-icon` 回退；IME 在 PoC 阶段验证 |
| 命令输出解析脆弱 | 误判 | `LC_ALL=C`；优先 JSON；解析器隔离 + fixture |
| UAC/权限 | 触控绑定失败 | 按需提权，不默认管理员运行 |
| 二进制体积 | 分发变大 | §10.5 资源预算 + M12 里程碑：profile 调优、Slint 特性裁剪、渲染器 A/B、rfd portal；实测未达标即报告 |

## 13. 迁移路径

1. 新建 Cargo 工程，先引入 touchbind 的 `state.rs` / `store.rs` / `platform/windows.rs` 作为基线。
2. 把纯逻辑抽到 `core/`，平台代码进 `platform/`，UI 从 `app.rs`（egui）改为 `ui/` + `.slint`。
3. 移除 `eframe` / `egui`，加入 `slint`；保留 `tray-icon` 作为回退。
4. 按里程碑逐个平台后端落地，每个里程碑独立提交、可回滚。
5. `touchbind` 仓保持不动，作为回退基线。

## 14. 回滚预案

- 代码：每个里程碑一个 commit；平台后端用 `cfg` 隔离，出问题可单独禁用。
- 运行时：所有写操作走 `ApplyPlan`，失败自动还原。
- 发布：保留上一版安装包；CI 产物按版本归档。
- 迁移：若重构失败，继续维护 `touchbind`，本仓仅保留设计与研究。
