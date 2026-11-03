# Design — TouchBind

## 技术栈(无 Web 技术)

- **语言**:Rust(edition 2021)。工具链 `stable-x86_64-pc-windows-gnu`(本机已验证 cargo 1.98 + gcc 15.2 可编译链接)。
- **GUI**:`eframe`/`egui`(即时模式,纯 GPU/GPU→CPU 原生渲染,默认深色)。
- **托盘**:`tray-icon`(Win32 原生托盘 / Linux libappindicator / macOS NSStatusItem),菜单事件走 `tray_icon::menu` 全局 channel。
- **系统 API**:`windows` crate(按需 features);Linux 通过 `std::process::Command` 调 xrandr/xinput/kscreen-doctor;macOS 少量 CoreGraphics FFI 或调用 displayplacer。
- 其他:`serde`/`serde_json`(配置)、`dirs`、`chrono`、`image`(托盘图标解码)。

## 目录结构

```
touchbind/
  Cargo.toml
  assets/tray.png          # PIL 预生成,include_bytes! 嵌入
  src/
    main.rs                # 入口:CLI 分发 / 单实例 / 提权重启 / 启动 app
    cli.rs                 # --list --check --repair --rotate
    app.rs                 # egui 应用(全部 UI)
    tray.rs                # 托盘图标+菜单(平台 cfg)
    state.rs               # AppState(Arc<Mutex>)+ Command/Event channel + 后台 worker
    store.rs               # config.json 读写 + 旧 TouchTV-Binding.json 导入
    logging.rs             # 环形日志(GUI 显示)+ 文件日志
    identify.rs            # 识别显示器浮层(egui viewport)
    autostart.rs           # schtasks / .desktop / LaunchAgent
    watcher.rs             # [windows] 隐藏窗口线程:WM_DISPLAYCHANGE/DEVICECHANGE/HOTKEY
    platform/
      mod.rs               # trait Platform + 按平台工厂
      windows.rs           # Windows 全功能实现
      linux.rs             # X11: xrandr/xinput;Wayland 提示
      macos.rs             # 尽力而为
```

## 核心数据模型(state.rs)

```rust
pub struct DisplayInfo {
  pub gdi_name: String,        // \\.\DISPLAY2
  pub iface_path: String,      // \??\DISPLAY#LTN0001#...#{monitor guid}(Digimon 用)
  pub edid_name: String,       // "LTM TV"
  pub w: i32, pub h: i32,      // 当前方向下的分辨率
  pub refresh: u32,
  pub pos: (i32, i32),
  pub rotation: u32,           // 0/90/180/270
  pub primary: bool,
  pub scale_percent: u32,
}
pub struct TouchInfo {
  pub interface_path: String,  // \??\HID#VID_..&PID_..#<inst>#{hid guid}
  pub vid_pid: String,         // VID_1D50&PID_8572
  pub product: String,
  pub current_display: Option<String>, // 实际映射到的 gdi_name(GetPointerDeviceRects 交集)
  pub digimon_value: Option<String>,   // 注册表当前存的显示器路径
}
pub struct Settings {
  pub tv_match: String,        // "ltm tv"
  pub auto_repair: bool,
  pub start_hidden: bool,
  pub hotkey_enabled: bool,
  pub orientation_prefs: BTreeMap<String, u32>,      // edid_name -> 方向(方向绑定)
  pub touch_prefs: BTreeMap<String, String>,         // vid_pid -> edid_name(触控档案)
}
```

## 并发模型

- `Arc<Mutex<UiState>>`:displays/touches/settings/status/log 环形缓冲。
- `mpsc::Sender<Command>`:UI 线程与托盘菜单线程均投递(`Rotate{gdi,ori}` / `Bind{touch,target}` / `Unbind{touch}` / `Refresh` / `Repair` / `Identify` / `Exit` / `SetAutoRepair` …)。
- **worker 线程**收 Command → 调 platform → 更新 UiState → `ctx.request_repaint()`。
- **watcher 线程**(windows)发 `Command::Refresh`。egui update() 每帧 drain receiver。
- 托盘菜单事件:`MenuEvent::receiver()` 由 worker 线程转发为 Command。

## platform::mod trait(异步由 worker 承担,trait 全同步)

```rust
pub trait Platform: Send {
  fn list_displays(&self) -> Result<Vec<DisplayInfo>>;
  fn set_rotation(&self, gdi: &str, rotation: u32) -> Result<()>;      // ChangeDisplaySettingsEx(+swap w/h);失败回退 SetDisplayConfig
  fn list_touch(&self) -> Result<Vec<TouchInfo>>;                      // RawInput + GetPointerDevices + Digimon 现值
  fn bind_touch(&self, iface: &str, monitor_iface: &str) -> Result<()>;// 写 Digimon + pnputil restart + 验证
  fn unbind_touch(&self, iface: &str) -> Result<()>;                   // 删 Digimon + pnputil restart
  fn launch_wizard(&self) -> Result<()>;                               // multidigimon -touch
  fn is_elevated(&self) -> bool;
  fn supports_touch_binding(&self) -> bool;                            // linux: xinput 存在; macos: false
}
```

## Windows 实现要点(windows.rs)

全部细节见 research/windows-touch-mapping.md(已实机验证的数据格式)。骨架:

```rust
pub struct WindowsPlatform;
impl Platform for WindowsPlatform {
  fn list_displays(&self) -> Result<Vec<DisplayInfo>> {
    // QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS) → 遍历 path:
    //   GET_SOURCE_NAME → viewGdiDeviceName;GET_TARGET_NAME → monitorDevicePath + monitorFriendlyDeviceName
    //   rotation = path.targetInfo.rotation
    //   EnumDisplaySettingsExW(gdi, ENUM_CURRENT_SETTINGS) → w/h/freq/pos(注意旋转坐标)
    //   primary = MonitorFromPoint({0,0}) 的 szDevice == gdi
    //   DPI: MonitorFromPoint(中心) + GetDpiForMonitor(MDT_EFFECTIVE_DPI)
  }
  fn set_rotation(&self, gdi, rotation) {
    // EnumDisplaySettingsExW → dm.dmDisplayOrientation=DMDO_*;横纵切换时 swap dmPelsWidth/Height
    // ChangeDisplaySettingsExW(gdi, &dm, CDS_UPDATEREGISTRY);非 0 → Err
  }
  fn list_touch(&self) {
    // GetRawInputDeviceList → usagePage 0x0D, usage∈{1,4} → RIDI_DEVICENAME + 注册表 DeviceDesc
    // GetPointerDevices(type==3) + GetPointerDeviceRects → 按产品名匹配 → current_display
    // RegEnumValueW 枚举 Digimon → digimon_value
  }
  fn bind_touch(&self, iface, monitor_iface) {
    // RegSetValueExW(HKLM\SOFTWARE\Microsoft\Wisp\Pen\Digimon, name="20-"+iface, REG_SZ, data=monitor_iface)
    // pnputil /restart-device <InstanceId(去 \\?\ 与 #{...})>
    // sleep 1.5s → 重新 list_touch 验证 current_display == 目标
  }
}
```

提权:main() 若 `!is_elevated && env TOUCHBIND_NO_ELEVATE != 1` → ShellExecuteW "runas" 重启自身后退出。
watcher:隐藏顶层窗口线程(RegisterDeviceNotification GUID_DEVINTERFACE_HID/MONITOR + WM_DISPLAYCHANGE + RegisterHotKey Ctrl+Alt+R)→ Command::Refresh / Rotate。

## GUI(app.rs,全中文,深色)

- `egui::Visuals::dark()` 微调(青色强调)。
- 顶部:状态徽章(✅ 正常 / ⚠ N 处异常)+ [刷新] [识别显示器] [自动修复 toggle]。
- 显示器卡片网格:名称、主屏/触控徽章、分辨率@刷新率、位置、方向、缩放;按钮 `[横向][90°][180°][270°]` `[⟲][⟳]`;`☑ 记住此方向`(方向绑定)。
- 触控设备区:每设备一行:产品名(VID/PID)→ 当前映射显示器 + 状态;`[绑定到 ▾]` 下拉全部显示器、`[解绑]`、`[系统向导]`(fallback)。
- 折叠区:设置(tv_match、自启开关、启动隐藏、热键开关、导入旧档案、打开配置目录)。
- 底部:日志滚动区。
- 关闭窗口 → 隐藏(ViewportCommand::Visible(false)),托盘退出才真退。

## 托盘菜单(tray.rs)

```
打开 TouchBind
---
显示器 ▸ (每屏子菜单: 横向/90°/180°/270° | 再转90°)
触控屏 ▸ (每设备: 绑定到 ▸ 每屏 / 解绑)
一键校验并修复
---
开机自启 ✓
自动修复 ✓
识别显示器
---
退出
```
tooltip:"TouchBind:正常" / "TouchBind:触控绑定异常"。托盘左键单击 = 打开面板。

## 配置文件

- `%APPDATA%\touchbind\config.json`(dirs::config_dir)。
- 导入:GUI 按钮选文件 / 启动时自动探测 exe 同目录与脚本目录的 `TouchTV-Binding.json`。

## CLI

`touchbind --list`(显示器+触控+绑定状态)/`--check`(仅状态,exit code 0/1)/`--repair`/`--rotate "<gdi|edid>" <deg>`。GUI 子系统 + AttachConsole(ATTACH_PARENT_PROCESS) 输出。

## 风险与回退

- windows-rs 具体 API 模块路径与版本差异 → 以 docs.rs 为准、编译期修正(Cargo.toml 用 `windows = { version = "0.6x", features = [...] }`,编译不过就按报错调整 feature/路径)。
- ChangeDisplaySettingsEx 非主屏失败 → 回退 SetDisplayConfig 路径(见 research §6)。
- egui 多 viewport 识别浮层不稳 → 降级为日志+tooltip(P2)。
- 触控设备 productString 匹配不到 → current_display 显示"未知",不影响绑定功能。
