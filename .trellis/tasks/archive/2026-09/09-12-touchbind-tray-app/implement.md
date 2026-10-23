# Implement — TouchBind 执行计划

## 前置
- 工具链:cargo(stable-x86_64-pc-windows-gnu,gcc 可用)。工作目录:`<repo>/touchbind/`。
- 研究文档(必读):`research/windows-touch-mapping.md`(API 与数据格式,已实机验证)、`research/existing-software.md`。
- 语言:UI 与日志中文;代码标识符英文。

## 步骤(顺序执行,每步后 `cargo build` 保持绿)

1. **脚手架**:Cargo.toml(eframe、tray-icon、windows(features 见下)、serde/serde_json、dirs、chrono、image)、src 模块空壳、assets/tray.png(用 PIL 脚本 `tools/gen_icon.py` 生成 64x64 深色青色圆点图标)。
   windows crate features:`Win32_Devices_Display, Win32_Graphics_Gdi, Win32_UI_WindowsAndMessaging, Win32_UI_Input_KeyboardAndMouse, Win32_UI_Input_Pointer, Win32_System_Registry, Win32_System_LibraryLoader, Win32_UI_Shell, Win32_UI_HiDpi, Win32_Devices_FunctionDiscovery, Win32_System_Console, Win32_System_Threading, Win32_Security` + `Win32_Foundation`。版本编译不过就按报错调整。
2. **platform/mod.rs + state.rs + store.rs + logging.rs**:类型、trait、配置持久化、导入旧档案。
3. **platform/windows.rs**:list_displays → set_rotation → list_touch → bind_touch/unbind_touch → launch_wizard → is_elevated。逐个实现,`cargo build` 常跑;FFI 细节严格按 research 文档。
4. **platform/linux.rs / macos.rs**:xrandr/xinput 子进程实现 + macos 尽力版(`#[cfg]` 隔离,Windows 机器上只保证编译)。
5. **state.rs worker + watcher.rs**(windows 隐藏窗口线程)。
6. **tray.rs** + **app.rs**:全部 UI;深色;关闭隐藏。
7. **cli.rs + main.rs**:提权重启、单实例、CLI 分发。
8. **autostart.rs + identify.rs**。
9. **release 构建 + 实机验证**(见下)。
10. **README.md**(touchbind/ 与仓库根):安装、使用、跨平台矩阵、与 PS 脚本关系。

## 验证命令
- `cargo build --release`(绿)
- `./target/release/touchbind.exe --list`(能列出本机两块显示器,LTM TV 出现,触控设备 VID_1D50&PID_8572 出现且绑定状态正确)
- `TOUCHBIND_NO_ELEVATE=1 ./target/release/touchbind.exe` 启动 GUI(旋转实测;提权写注册表路径报错要有友好提示)
- 实机旋转副屏 90°/再转回;检查 Digimon 注册表值与 GUI 状态一致

## 回滚点
- 每个 cargo build 绿的状态即回滚点;失败优先回退最后引入的 FFI 块。
