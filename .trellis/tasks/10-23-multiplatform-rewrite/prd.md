# 多平台重构：Display Rig（基于 TouchBind）

## Goal

把 TouchBind 重构为 **Windows + Linux 原生**的显示管理与触控绑定工具 **Display Rig**：不使用任何 Web 技术栈；UI 采用 Slint 1.18 声明式薄壳；主要工作量集中在可测试的核心引擎与各平台后端。

命名约定：产品名/窗口标题 `Display Rig`；二进制 `display-rig`；配置目录 `display-rig`。

## 背景与现状

- 本仓当前只有 Trellis 脚手架，没有应用代码。
- 代码基线为私有仓 `jiozhaoyue/touchbind`：Rust + egui，约 40 万字节源码。
- 现状能力：Windows 后端完整（CCD、触控 Digimon、热键、自启）；Linux 仅 X11（xrandr/xinput），Wayland 直接报错；macOS 为尽力而为。
- 本次重构的目标不是重写业务逻辑，而是把“平台能力”做成可探测、可降级、可验证的矩阵，并换掉自绘式 UI。

## 范围

### v1 支持平台

- **Windows**：Windows 10 1809+、Windows 11（x64 / arm64 视 CI 能力）
- **Linux X11**：任意发行版，Xorg 会话
- **Linux Wayland**：
  - KDE Plasma 6（KWin D-Bus + kscreen-doctor）
  - GNOME 45+（Mutter DisplayConfig D-Bus + GSettings touchscreen schema）
  - wlroots 系：Sway、Hyprland（swaymsg / hyprctl / wlr-randr）
- **其他 Linux 桌面**：只读探测 + 明确的能力提示，不得崩溃或静默失败
- **macOS**：v1 不做显示/触控写操作，触控绑定**明确不支持**；UI 必须显示“不支持”而不是给出假功能。
  v1.1 新增引导子任务 `macos-bootstrap`：macOS 可编译、可启动、能力矩阵如实（只读探测），不做假功能。

### 功能范围（与 TouchBind 对齐）

1. 显示器枚举、模式（分辨率/刷新率）、旋转、缩放、主屏、排列、命名
2. 触控设备枚举、绑定/解绑、状态校验、失效自动修复
3. 方向记忆、场景/预设档案、配置导入导出
4. 托盘常驻、单实例、开机自启、全局热键、识别显示器
5. CLI 覆盖全部写操作，GUI 只是薄壳
6. 日志、诊断、失败回滚

### 非目标

- 不引入 WebView、HTML、CSS、JavaScript 或任何 Web 运行时
- 不自研控件库；除“显示器布局画布”这类应用特有交互外，不自绘通用控件
- v1 不做 macOS 触控绑定
- v1 不做 HDR / 色彩管理（TouchBind 现有范围之外）
- v1 不做云同步、账号体系

## Requirements

- **R1 平台抽象**：所有显示器/触控系统操作经统一 `Platform` 接口；未知能力返回结构化错误，不得 panic。
- **R2 能力矩阵**：启动时探测并暴露每项能力的 `read` / `write` / `unsupported` 状态；CLI 必须可查询。
- **R3 Windows 后端**：CCD API 完成枚举、模式、旋转、缩放、主屏、排列；触控绑定直写 `HKLM\SOFTWARE\Microsoft\Wisp\Pen\Digimon`，重启设备并验证。
- **R4 Linux X11**：xrandr 完成显示操作；xinput 完成触控映射。
- **R5 KDE Wayland**：kscreen-doctor 完成显示操作；KWin D-Bus `org.kde.KWin.InputDevice.outputName` 完成触控映射，并在登录/热插拔后重新应用。
- **R6 GNOME Wayland**：Mutter `DisplayConfig` D-Bus 完成显示操作；GSettings `org.gnome.desktop.peripherals.touchscreen` 完成触控映射。
- **R7 wlroots**：Sway 用 `swaymsg`，Hyprland 用 `hyprctl`，通用场景用 `wlr-randr`；能力按运行时探测。
- **R8 触控绑定覆盖**：Windows、X11、KDE、GNOME、Sway、Hyprland 可写；macOS 与未知桌面明确标记不支持。
- **R9 预设模型**：JSON schema 版本化；按 EDID（vendor/product/serial）+ 接口路径匹配物理显示器；导入导出可往返。
- **R10 UI**：Slint 声明式实现主窗口、托盘菜单、确认/回滚对话框、设置与日志；UI 线程不做阻塞式系统调用。
- **R11 CLI**：全部写操作可脚本化；退出码稳定并文档化；`--capabilities` 输出机器可读能力矩阵。
- **R12 安全与回滚**：显示模式/布局变更提供 15 秒确认，超时或失败自动回滚；配置写入原子化并保留 `.bak`。
- **R13 打包**：Windows 便携 zip + 安装包；Linux AppImage + tar.gz；CI 在 Windows/Linux 双平台构建。
- **R14 测试**：核心逻辑单测、`MockPlatform` 平台测试、CLI 集成测试；每个真实后端至少一份手工冒烟记录。
- **R15 资源预算**：在非 Web 红线之外，产物与内存必须满足量化预算：Windows x64 release exe ≤ 10 MB；Linux x86_64 AppImage ≤ 8 MB；空闲内存（主窗口打开 + 托盘常驻，Windows 工作集）≤ 40 MB。优化不得破坏 UI 正确性与无障碍能力；实测未达标必须如实报告，不得静默放宽预算。

## Acceptance Criteria

- [ ] Windows 真机完成：枚举、模式切换、旋转、缩放、主屏、排列、触控绑定、自动修复、预设导入导出
- [ ] Linux X11 真机完成：上述显示操作 + `xinput map-to-output` 触控绑定
- [ ] KDE Wayland 真机完成：显示操作 + KWin D-Bus 触控绑定 + 注销后自动恢复
- [ ] GNOME Wayland 真机完成：显示操作 + GSettings 触控绑定
- [ ] Sway 与 Hyprland 各完成一次显示操作 + 触控映射冒烟
- [ ] 未知平台/桌面：`--capabilities` 与 UI 均明确显示不支持项，进程不崩溃
- [ ] 所有写操作失败可回滚；显示模式变更 15 秒确认生效
- [ ] CLI 覆盖全部写操作，退出码在文档中列出
- [ ] `cargo tree` 中不存在 webview / wry / tauri / electron 等 Web 运行时依赖
- [ ] `cargo test` 与 `cargo clippy -- -D warnings` 在 Windows + Linux CI 通过
- [ ] 核心引擎关键路径单测覆盖，`MockPlatform` 可复现主要失败分支
- [ ] Windows zip/安装包、Linux AppImage/tar.gz 产物可启动并完成一次冒烟
- [ ] R15 资源预算实测达标并记录：优化前后体积/内存对比写入 `docs/footprint.md`（基线：Windows exe 17.1 MB / AppImage 11.4 MB）

## 约束

- Rust stable；GUI 固定 Slint 1.18.x。
- Slint 采用 Royalty-Free 许可并在“关于”中保留归属；项目整体保持 MIT。
- 单实例、托盘常驻；关闭主窗口 = 隐藏到托盘。
- 所有外部命令调用必须带超时与错误捕获，禁止无界等待。
- 平台命令缺失时（如没有 `kscreen-doctor`）必须降级并给出可操作的提示。

## 开放问题

- 产品名是否从 TouchBind 改为 Display-preset；v1 先沿用内部代号，发布前再定。
- ~~macOS 是否在 v2 恢复显示管理~~ → 已决策（2026-10-31）：v1.1 落地「编译通过 + 只读」引导子任务 `macos-bootstrap`；完整显示管理仍不在当前范围。
