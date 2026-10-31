# Journal - jiozhaoyue (Part 1)

> AI development session journal
> Started: 2026-09-12

---



## Session 1: TouchBind 原生托盘应用交付
<!-- trellis-session: v=2 fp=41196967e9e50767 -->

**Date**: 2026-09-12
**Task**: TouchBind 原生托盘应用交付

### Summary

从 TouchBind-TV.ps1 出发构建了 Rust 原生托盘应用 touchbind/:触控设备↔显示器绑定/解绑(直接写 Wisp Digimon 注册表+重启设备,绕过向导)、一键旋转+方向记忆自动恢复、触控档案自动修复、开机自启(schtasks HIGHEST)、识别显示器、全局热键、CLI(--list/--check/--repair/--rotate)、旧档案导入、深色中文 GUI(egui+tray-icon,无 Web 技术)。实机验证:旋转往返、--check、GUI 渲染截图;修复 CJK 字体缺失、竖屏面板方向标注、退出 bug、修复循环隐患等。注册表原绑定全程未破坏。产物 touchbind/target/release/touchbind.exe

### Git Commits

(No commits - planning session)

### Status

[OK] **Completed**


## Session 2: TouchBind v0.2 发布:导入导出/档案/测试/重构/GitHub/打包/CI
<!-- trellis-session: v=2 fp=103bbe75edd4f650 -->

**Date**: 2026-09-12
**Task**: TouchBind v0.2 发布:导入导出/档案/测试/重构/GitHub/打包/CI

### Summary

去除PS1兼容;配置导入导出(touchbind-export-v1,--export/--import/GUI)+.bak轮换;场景档案(GUI+托盘+CLI);--json;31个纯逻辑单测(MockPlatform驱动repair);store/common/mock解耦重构;发布 github.com/jiozhaoyue/touchbind(MIT);打包便携zip+Inno安装版+AppImage+mac包;GitHub Actions三平台CI修绿(4轮:windows依赖门控/非Windows clippy/libxdo);tag v0.1.0 Release 5产物齐全,Release exe真机端到端验证通过

### Git Commits

(No commits - planning session)

### Status

[OK] **Completed**


## Session 3: 修复 Win11 托盘图标不可见(v0.1.1)
<!-- trellis-session: v=2 fp=bff791125d3cd505 -->

**Date**: 2026-09-12
**Task**: 修复 Win11 托盘图标不可见(v0.1.1)

### Summary

根因:tray-icon 0.24.x NIM_ADD 失败被静默吞掉,登录自启早于任务栏时图标永久缺失且 build() 返回 Ok;set_visible 只是 NIM_MODIFY 救不回。修复:tray.rs watchdog 用 Shell_NotifyIconGetRect(rect())探测+广播 TaskbarCreated 触发 crate 真 NIM_ADD 重挂(前60s每2s后30s);UiState.tray_missing + GUI 横幅;单实例改为命名事件(NULL DACL 跨完整性级别)唤起运行实例面板并静默退出,回退对话框含 Win11 溢出区指引;README FAQ;0.1.1。33测试全绿,CI三平台绿,Release v0.1.1 五产物齐全,Release exe 真机验证(注册探测成功+静默唤起)。子代理配额耗尽,质量检查由主会话完成

### Git Commits

(No commits - planning session)

### Status

[OK] **Completed**


## Session 4: Display Rig 多平台重构
<!-- trellis-session: v=2 fp=display-rig-20261023 -->

**Date**: 2026-10-23
**Task**: multiplatform-rewrite

### Summary

把 TouchBind 重构为 Display Rig：Rust + Slint 原生应用，Windows + Linux（X11 / KDE / GNOME / Sway / Hyprland），无 Web 技术栈。

### Main Changes

- 新增 `core/`：显示器/触控模型、EDID 匹配、能力矩阵、预设 v1、ApplyPlan 回滚、触控状态机。
- Windows：CCD/GDI 显示后端、Digimon 触控、单实例、提权、轮询 watcher、自启、全局热键。
- Linux：X11（xrandr/xinput）、KDE（kscreen-doctor/KWin D-Bus）、GNOME（Mutter DisplayConfig/GSettings）、Sway/Hyprland（swaymsg/hyprctl）。
- UI：Slint `TabWidget` + `SystemTrayIcon` + 布局画布 + 15 秒确认覆盖层；Command/Event 事件泵。
- CLI：全量读写、预设导入导出、稳定退出码、JSON 输出；`docs/cli.md`。
- 打包：Inno Setup、Linux tar.gz/AppImage 脚本、Windows+Ubuntu CI、构建文档。

### Git Commits

| Hash | Message |
|---|---|
| `c759a84` | bootstrap Display Rig with Windows display and touch backends |
| `a51ec89` | add X11 and KDE Wayland backends |
| `a91bd46` | add GNOME Wayland backend via Mutter DisplayConfig |
| `047372d` | add Sway and Hyprland backends |
| `bc29698` | add touch binding status and repair planning |
| `dfe6f97` | add Slint window, tray, worker service and presets |
| `fcd2d7b` | complete scriptable CLI and preset IO |
| `c25d3b3` | add packaging, CI matrix and build docs |
| `db2f437` | record acceptance matrix and known limitations |

### Testing

- [OK] Windows：69 tests（65 unit + 4 CLI），fmt/clippy 全绿。
- [OK] WSL Linux：55 tests，fmt/clippy 全绿。
- [OK] Windows 真机只读：双显示器、触控绑定状态、预设 IO、UI/托盘、单实例、热键注册。
- [OK] WSLg X11 只读：`rdp-0` / `rdp-2` 解析通过。

### Status

**In Progress** — 代码与文档完成；真实硬件写操作、KDE/GNOME/Sway/Hyprland 真机冒烟、中文 IME 仍待对应桌面环境执行。

### Next Steps

- 在真实 KDE / GNOME / Sway / Hyprland 桌面执行 M11 冒烟。
- 在用户确认后执行 Windows 模式/旋转/排列/触控绑定写操作。
- 如需发布：建立远程仓、推送、打 tag、CI 产物归档。

---


## Session 5: M12 轻量化落地与 macOS v1.1 子任务立项
<!-- trellis-session: v=2 fp=f1d5ca1f342881b3 -->

**Date**: 2026-10-31
**Task**: M12 轻量化落地与 macOS v1.1 子任务立项
**Branch**: `main`

### Summary

用户确认两项决策:macOS v1.1 走『编译通过+只读』子任务;轻量化立即执行并定量化预算(R15:exe≤10MB/AppImage≤8MB/空闲RSS≤40MB)。PRD/design/implement 同步范围变更,新增子任务 10-31-macos-bootstrap(PRD-only,planning)。M12 由 trellis-implement 落地:profile 调优(z/fat LTO/codegen-units=1/panic=abort)+Slint/rfd 特性裁剪,exe 17,099,776→9,237,504 B(-46%),WSL ELF 25,848,824→13,402,224 B(-48%);A/B 实测 renderer-software 反而更大,保留 femtovg,无需软件渲染视觉确认。trellis-check 独立复现体积/测试/依赖图结论,5 项 Low 文档口径问题已修正。规格沉淀 desktop/footprint.md(profile 与特性契约、A/B 记录、验证命令)。双侧 fmt/clippy/test 全绿,CLI 冒烟通过,无 Web 依赖。遗留:AppImage CI 重打包实测、rfd portal 真机对话框复核、用户空闲内存实测、opt-level=z GUI 视觉冒烟、M11 真机矩阵与 M8 IME。

### Git Commits

| Hash | Message |
|------|---------|
| `4096947` | perf(build): tune release profile for smaller binaries |
| `0047152` | chore(deps): trim slint and rfd feature sets |
| `63df5ec` | perf(build): keep femtovg renderer, drop opt-level to z and record footprint |
| `51299ef` | docs(task): scope macOS bootstrap child and R15 footprint budget |
| `c1401f6` | docs(spec): add footprint contract and align numbers with check findings |

### Status

[OK] **Completed**


## Session 6: macOS 引导落地与 AppImage 预算收口
<!-- trellis-session: v=2 fp=cebe2020919d0ea7 -->

**Date**: 2026-10-31
**Task**: macOS 引导落地与 AppImage 预算收口
**Branch**: `main`

### Summary

用户决策:Windows 写操作冒烟跳过保持只读;不触碰远程/发布;归档已完成却未归档的 00-bootstrap-guidelines(2026-09-11 脚手架任务,spec 已填充)。macOS 引导子任务 10-31-macos-bootstrap 由 trellis-implement 落地:门控审计全过(build.rs 修复宿主/目标双层门控漏洞);修复 macOS 误回退 MockPlatform 的语义错误,改共享 UnsupportedPlatform(全部能力如实 Unsupported,退出码 3);UI 自启/自动修复复选框改由能力位驱动;CI 增加 macos-latest job(只读冒烟+未签名 tar.gz);aarch64-apple-darwin 交叉 check 通过。trellis-check 独立复核全过,并完成遗留实测:WSL 重打包 AppImage 7,395,832 B ≤ 8MB 预算达标(-34.9%),--version 冒烟通过顺带实证 Linux 未知会话路由;Windows exe 9,242,112 B 无退化。R15 三项预算:exe 与 AppImage 均达标,内存待用户实测。规格沉淀 app-contracts Scenario 5(平台路由禁回退 MockPlatform、build.rs 双层门控)。全库 10 commit 未推送;遗留均为硬件/推送/用户 bound:CI 真跑与 macOS runner 冒烟待推送后闭合,GNOME/KDE/Sway/Hyprland 真机矩阵、GUI 内存实测/视觉冒烟/IME、Windows 写操作冒烟(用户选择跳过)。

### Git Commits

| Hash | Message |
|------|---------|
| `22c1349` | feat(platform): bootstrap macOS with honest unsupported degradation |
| `d1a8f03` | ci(macos): add macos-latest gate with read-only CLI smoke |
| `35e869f` | docs(macos): record macOS limitations, build steps and footprint re-check |
| `16e68ce` | chore(task): record macos-bootstrap context manifests and acceptance state |
| `0616d2f` | docs(spec): record AppImage budget result and platform routing contract |

### Status

[OK] **Completed**
