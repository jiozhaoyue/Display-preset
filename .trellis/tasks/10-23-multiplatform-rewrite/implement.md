# 执行计划

> 规则：每完成一项就勾选；不要任务结束后批量补勾。每个里程碑一个独立 commit，出问题可单独回滚。

## M0 工程骨架与基线导入

- [x] 确认仓库状态：本仓当前无 `.git`；执行 `git init`（需用户确认），建立 `main` 分支与 `.gitignore`
- [x] 新建 Cargo 工程（单 crate，edition 2021，MIT）
- [x] 引入依赖：`slint`、`serde`、`serde_json`、`directories`、`log`、`env_logger`、`thiserror`、`crossbeam-channel`
- [x] Windows 条件依赖：`windows`、`winresource`；Linux 条件依赖：`zbus`
- [x] 移除 `eframe` / `egui`（从 touchbind 基线导入时不要带进来）
- [x] 建立模块骨架：`core/`、`platform/`、`ui/`、`cli.rs`、`app.rs`、`store.rs`、`watcher.rs`、`autostart.rs`、`hotkeys.rs`
- [x] 建立 `ui/main.slint` 最小窗口，`cargo run` 可启动
- [x] 建立 `tests/` 与 `platform/mock.rs` 骨架
- [x] 导入 touchbind 的 `LICENSE` 与来源说明（MIT，保留原作者归属）

**验证**

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all
cargo run -- --version
```

**回滚点**：commit `m0-skeleton`；如失败，删除本仓新建文件，touchbind 不受影响。

## M1 核心领域模型与能力矩阵

- [x] `core/model.rs`：DisplayId / Display / Mode / Layout / TouchDevice / TouchBinding
- [x] `core/identity.rs`：EDID 三元组、接口路径、connector 匹配顺序
- [x] `core/capability.rs`：Access 枚举与 `Capabilities`
- [x] `core/plan.rs`：Snapshot → Apply → Verify → Rollback 状态机
- [x] `core/preset.rs`：schema v1、序列化/反序列化、未知字段保留
- [x] `core/error.rs`：结构化错误 → 退出码映射
- [x] `platform/mod.rs`：`Platform` trait、`PlatformEvent`、命令执行器（超时 + `LC_ALL=C`）
- [x] `platform/mock.rs`：可配置的成功/失败/部分成功/权限拒绝场景
- [x] 单测：身份匹配、预设往返、回滚、能力矩阵、错误码
- [x] `--capabilities --json` 输出 mock 能力矩阵

**验证**

```bash
cargo test core:: -- --nocapture
cargo test platform::mock -- --nocapture
cargo run -- --capabilities --json | python -m json.tool
```

**评审门**：模型字段是否足够表达 Windows/CCD 与 Mutter 的差异；是否有多余抽象。

**回滚点**：commit `m1-core`。

## M2a Windows 显示核心

- [x] `src/platform/common.rs`：路径规范化、Digimon 命名、EDID 提取、`effective_landscape` + 单测
- [x] `src/platform/windows.rs`：CCD 枚举、`current_devmode`、`ccd_source_gdi`、`ccd_target_info`、`primary_gdi`
- [x] `list_displays` 映射到 `Display` / `DisplayId`（GDI → connector，interface_path 作为稳定匹配，EDID 字段尽力）
- [x] `list_modes` / `set_mode`（刷新率 `f32` ↔ 旧 `u32`）
- [x] `set_rotation`（DEVMODE 主路径 + CCD 回退）
- [x] `list_scale_options` / `set_scale`（百分比 ↔ 倍率）
- [x] `set_primary` / `apply_layout`（GDI 批量 + CCD 回退）
- [x] `capabilities`：Windows 显示能力 ReadWrite；触控暂 Unsupported
- [x] 解析器/FFI 封装单测（不依赖真实硬件）
- [x] Windows 真机冒烟：枚举（`--list` 已读取真实显示器：3840x2160@100Hz、scale 1.75）
- [x] Windows 写操作冒烟：模式/旋转/缩放/主屏/排列（2026-10-23 用户批准后执行，全部读回校验并恢复原状）

**验证**

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all
```

**评审门**：所有写操作是否走 `ApplyPlan`；错误是否结构化；是否有阻塞 UI 的调用。

**回滚点**：commit `m2a-windows-display`。

## M2b Windows 触控核心

- [x] Raw Input 触控枚举 + Pointer 设备映射
- [x] Digimon 读写、`pnputil /restart-device`、绑定后验证
- [x] `bind_touch` / `unbind_touch` 映射到 `TouchDeviceId` / `DisplayId`
- [x] `is_elevated` + `bind/unbind` 权限检查
- [x] 真机绑定/解绑冒烟（2026-10-23 提权执行；解绑修复了长 REG_SZ 误判，重绑恢复 DISPLAY2）

**回滚点**：commit `m2b-windows-touch`。

## M2c Windows 运行时集成

- [x] 轮询式 watcher：比较显示器/触控签名，变化时发 `PlatformEvent`
- [x] 单实例 + 唤起已有窗口（真机：第二实例退出、仅 1 进程）
- [x] `relaunch_elevated` 机制实现（UI 按需提权流程在 M8 接线）
- [x] 自启：计划任务或注册表（机制实现；未真机执行 `schtasks`，避免改系统）
- [x] Windows 真机冒烟：单实例通过；触控写操作/自启/提权待用户确认后执行

**回滚点**：commit `m2c-windows-runtime`。

## M3 Linux X11

- [x] 会话探测：X11 / Wayland、桌面识别
- [x] `platform/linux/x11.rs`：`xrandr` 枚举与写入
- [x] 触控：`xinput map-to-output` / 解绑（矩阵复位）
- [x] 解析器 fixture：`xrandr --query`、`xinput list --long`
- [x] 命令缺失/权限不足/超时的降级路径
- [ ] X11 真机冒烟（需要物理 X11 桌面）
- [x] Linux 编译/测试（WSL：33 unit + 1 integration）

**验证**

```bash
cargo test platform::linux::x11 -- --nocapture
cargo run -- --list
cargo run -- --touch-list
```

**回滚点**：commit `m3-x11`。

## M4 KDE Wayland

- [x] `platform/linux/kde.rs`：`kscreen-doctor -o` 枚举与写入（文本解析）
- [x] KWin D-Bus：枚举 `InputDevice`、读写 `outputName`（`busctl`）
- [ ] 登录/热插拔后自动重放触控映射（移至 M7）
- [x] 解析器 fixture：`kscreen-doctor -o`、`busctl tree/get-property`、`/proc/bus/input/devices`
- [ ] KDE Wayland 真机冒烟（含注销重登，需要物理 KDE 桌面）
- [x] Linux 编译/测试（WSL：37 unit + 1 integration）

**验证**

```bash
cargo test platform::linux::kde -- --nocapture
cargo run -- --capabilities --json
```

**回滚点**：commit `m4-kde`。

## M5 GNOME Wayland

- [x] `platform/linux/gnome.rs`：Mutter `DisplayConfig.GetCurrentState` / `ApplyMonitorsConfig`
- [x] serial 过期重读并重试一次
- [x] GSettings 触控映射（可重定位 schema）
- [x] 从 `/proc/bus/input/devices` 读取 vendor/product
- [x] D-Bus 调用封装与超时
- [ ] GNOME Wayland 真机冒烟（需要物理 GNOME Wayland 桌面）
- [x] Linux 编译/测试（WSL：41 unit + 1 integration）

**验证**

```bash
cargo test platform::linux::gnome -- --nocapture
cargo run -- --list
cargo run -- --touch-list
```

**回滚点**：commit `m5-gnome`。

## M6 Sway / Hyprland

- [x] `platform/linux/wlroots_parse.rs`：Sway/Hyprland JSON 解析
- [x] `platform/linux/sway.rs` / `hyprland.rs`：两套后端
- [x] Sway：`swaymsg` 输出/输入读写；`map_to_output`
- [x] Hyprland：`hyprctl` 输出/设备读写；触控 `output`
- [ ] `wlr-randr` 后备（未实现；其他 wlroots 桌面走 unsupported 只读）
- [x] 不支持项（Sway primary 只读；Hyprland 无 primary）如实标记
- [ ] Sway 与 Hyprland 真机冒烟（需要物理桌面）
- [x] Linux 编译/测试（WSL：45 unit + 1 integration）

**验证**

```bash
cargo test platform::linux::wlroots -- --nocapture
cargo run -- --capabilities --json
```

**回滚点**：commit `m6-wlroots`。

## M7 触控绑定与自动修复（跨平台收口）

- [x] 统一 `TouchBinding` 模型与状态机：已绑定 / 待生效 / 不一致 / 未绑定 / 不支持
- [x] 触控状态校验（BoundOk / PendingVerify / Mismatch / Unbound）
- [x] 过滤 VHF 虚拟触控设备（空 VID/PID）
- [x] 自动修复策略：纯 `plan_repairs`，仅在 Unbound/Mismatch 时重放（app 接线在 M8；2026-10-23 补 `RepairAuto`，受 `config.auto_repair` 门控；启动/登录时按最近应用预设恢复目标）
- [x] 避免周期性断连：绑定正确时绝不重启设备；PendingVerify 不动作
- [x] 配置持久化：预设模型已支持 `TouchTarget`（文件存储与 CLI 在 M9）
- [x] 平台能力差异在 UI/CLI 中如实呈现（M8/M9；2026-10-23 修正 Windows 热键/自启与 Linux 自启能力位）
- [x] 自动化测试：覆盖修复/不修复分支、VHF 过滤

**验证**

```bash
cargo test touch -- --nocapture
```

**回滚点**：commit `m7-touch`。

## M8 Slint UI

> 实现说明:为保持「薄壳/少代码」,UI 全部集中在 `ui/main.slint` 与 `src/ui/mod.rs`,
> 未拆成多个 `.slint` 文件;组件仍按职责分离。

- [x] `ui/main.slint`：页签、状态栏、能力摘要
- [x] 显示器卡片(内联)：模式/刷新率/缩放/旋转/主屏
- [x] `LayoutCanvas`(内联组件)：拖拽排列，发出布局变更
- [x] 触控面板(内联)：设备列表、状态徽标、绑定/解绑
- [x] 预设面板(内联)：应用/保存/导入/导出
- [x] 设置面板(内联)：自启、自动修复、能力摘要
- [x] 日志面板(内联)：环形日志（200 条）
- [x] 确认覆盖层(内联)+ Rust 倒计时：15 秒确认与还原
- [x] 托盘：Slint `SystemTrayIcon`；创建失败时主窗口仍可用
- [x] Windows 全局热键（`RegisterHotKey`：Ctrl+Alt+R/←/→/1/2/F）；X11/Wayland 未实现
- [x] 线程桥：`Command` / `Event` 通道 + 100ms UI 事件泵
- [x] 单实例：第二次启动唤起已有窗口
- [x] UI 冒烟：窗口进程 + 托盘启动无崩溃（视觉效果/页签需人工确认）
- [ ] 中文 IME 人工验证（需在真实桌面输入中文）

**验证**

```bash
cargo run
# 手工：托盘、页签、只读项、15 秒回滚
```

**评审门**：是否存在阻塞 UI 线程的调用；是否有自绘通用控件；中文 IME 是否正常。

**回滚点**：commit `m8-ui`。

## M9 CLI 与预设

- [x] `cli.rs`：全部写操作参数
- [x] `--json` 机器可读输出（含错误 JSON）
- [x] 退出码 0/2/3/4/5/6/7
- [x] `--preset apply|save`
- [x] `--export` / `--import`，schema 版本检查
- [x] CLI 集成测试（`std::process::Command`，3 项；未引入 assert_cmd）
- [x] CLI 文档（`docs/cli.md`）

**验证**

```bash
cargo test cli -- --nocapture
cargo run -- --capabilities --json
cargo run -- --preset save smoke
cargo run -- --export /tmp/preset.json
```

**回滚点**：commit `m9-cli`。

## M10 打包与 CI

- [x] Windows：release 构建、Inno Setup 脚本、便携 zip、图标资源（`iscc` 由 CI 安装并构建）
- [x] Linux：tar.gz（11MB）与 AppImage（11MB）均已本机构建；AppImage `--version` 通过
- [x] GitHub Actions：Windows + Ubuntu 矩阵；fmt/clippy/test/build
- [x] 产物归档与版本号
- [x] Slint Royalty-Free 归属写入设置页
- [x] 构建/安装/平台矩阵/已知限制文档（`docs/build.md`；根 README 仍是工作区说明）

**验证**

```bash
cargo build --release
# CI 跑通；产物在本地启动一次
```

**回滚点**：commit `m10-packaging`；保留上一版产物。

## M11 真机验收矩阵

- [x] Windows 11（x64）：只读枚举/触控/capabilities/preset/UI/单实例；写操作待用户确认
- [x] Linux X11（WSLg）：`rdp-0` / `rdp-2` 只读枚举通过
- [ ] Ubuntu GNOME Wayland（需要物理桌面）
- [ ] Fedora KDE Plasma 6 Wayland（需要物理桌面）
- [ ] Arch Sway（需要物理桌面）
- [ ] Arch Hyprland（需要物理桌面）
- [x] 记录：系统版本、会话类型、命令、输出、结果（`docs/acceptance.md`）
- [x] 未覆盖项写入 `docs/known-limitations.md`

**验证**

```bash
cargo run -- --capabilities --json
cargo run -- --list
cargo run -- --touch-list
```

**完成标准**：PRD 验收标准全部勾选；`docs/known-limitations.md` 与能力矩阵一致。

## M12 轻量化：小体积 + 低内存（R15）

> 基线（2026-10-23 产物）：Windows x64 release exe 17,099,776 B（17.1 MB）；Linux AppImage 11.4 MB。
> 约束：代理禁止启动 GUI；内存实测由用户执行。设计依据：design.md §10.5。

- [x] `[profile.release]` 调优：`opt-level="s"`、`lto="fat"`、`codegen-units=1`、`panic="abort"`、`strip="symbols"`（已核实无 `catch_unwind` 依赖）
- [x] Slint 特性裁剪：`default-features = false` + 显式 `["std", "backend-winit", "renderer-femtovg", "accessibility"]`；确认 X11/Wayland 能力与托盘不受影响；accessibility 不得裁剪（实际另需 `system-tray` 与强制空特性 `compat-1-18`，见 Cargo.toml 注释）
- [x] 渲染器 A/B：femtovg vs `renderer-software` 同条件测体积，取达标者；软件渲染需用户确认外观与布局画布流畅度后才定稿；两者均超预算 → 停下报告（结论：femtovg 两平台均更小且达标，保留不切换；`opt-level` 由 "s" 降为 "z" 后 exe 9.24 MB，见 docs/footprint.md）
- [x] `rfd` 改 `default-features = false, features = ["xdg-portal"]`（裁掉 rfd 自带的 Wayland 客户端栈；其 default 本就不含 GTK3）；记录导入/导出对话框待真机复核（已写入 docs/footprint.md 待复核清单）
- [x] `cargo tree` 复核无 Web 运行时依赖（Windows 658 行 / Linux 1011 行，均 0 命中 webview/wry/tauri/electron/webkit/gtk）
- [x] 体积实测：Windows exe + WSL Linux 构建体积，优化前后对比写入 `docs/footprint.md`；AppImage 重打包交 CI（exe 17,099,776 → 9,237,504 B；ELF 25,848,824 → 13,402,224 B）
- [x] 内存实测流程写入 `docs/footprint.md`（用户启动 GUI → 工作集 / `ps -o rss=`；目标空闲 ≤ 40 MB）
- [x] 全量验证：fmt / clippy / test 全绿；`--version`、`--list`、`--capabilities --json` CLI 冒烟（Windows 与 WSL 双侧通过）

**验证**

```bash
cargo build --release && ls -l target/release/display-rig.exe   # 预算 ≤ 10 MB
cargo fmt --all -- --check && cargo clippy --all-targets -- -D warnings && cargo test --all
```

**评审门**：预算未达标必须报告差距，不得静默放宽预算或引入清单外的激进手段；渲染器切换必须过用户视觉确认。

**回滚点**：commit `m12-footprint`；profile 调优与依赖裁剪分开提交，可单独 revert。

## M13 macOS 引导（子任务 macos-bootstrap，v1.1）

> 详见子任务 `.trellis/tasks/10-31-macos-bootstrap/prd.md`；在 M12 合入后启动（共享依赖裁剪基础）。

- [x] macOS 构建门控：Windows 专属依赖全部 `cfg(target_os = "windows")`，Linux 命令后端不参与编译
  ——2026-10-31 审计通过；`cargo check --target aarch64-apple-darwin` 通过（build.rs 补 CARGO_CFG_TARGET_OS 双层门控）。
- [x] `Platform` 实现落 `unsupported`：能力矩阵如实（只读探测尽力，写操作全 `Unsupported`）
  ——共享 `platform/unsupported.rs`（Linux 未识别会话与 macOS 共用）；macOS 全 `Unsupported`，CoreGraphics 集成留待后续决策；语义由单测钉住。
- [x] CI 增加 `macos-latest`：build + test（不发布完整安装产物）
  ——已配置（fmt/clippy/test/build + CLI 冒烟 + 未签名 aarch64 tar.gz）；绿待推送后确认。
- [ ] `--capabilities --json` 在 macOS 输出如实能力矩阵，进程不 panic
  ——语义已由单测钉住；runner 冒烟已列入 CI，待推送验证。

**回滚点**：子任务独立 commit。

## 全局验证命令

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all
```

## 评审门汇总

1. M1 后：核心模型评审（字段是否过度设计、是否覆盖平台差异）
2. 每个平台后端后：fixture 测试 + 真机冒烟 + 能力矩阵更新
3. M8 后：UI 评审（线程、托盘、IME、只读降级）
4. M9 后：CLI 契约评审（退出码、JSON 稳定性）
5. M10 后：打包与许可证评审
6. M11 后：全量验收

## 风险触发条件

- 若 Slint 托盘在目标 Linux 桌面不可用：启用 `tray-icon` 回退，仍不可用则在 UI 明确提示。
- 若 Slint 中文 IME 在 Windows 不可用：先记录，评估是否用原生输入对话框兜底；不得静默吞输入。
- 若 GNOME Mutter D-Bus 在目标版本不可用：降级为只读，并在能力矩阵注明。
- 若 Hyprland 触控关键字版本不兼容：返回 `Unsupported` + 手动配置提示，不发假成功。
