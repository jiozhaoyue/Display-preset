//! 系统托盘:图标 + 动态菜单(显示器旋转 / 触控绑定 / 自启 / 修复)+ tooltip。
//! 菜单事件通过全局 channel(muda)转发为 Command。

use std::sync::OnceLock;
use std::time::Duration;

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::state::{command_from_menu_id, Command, SharedState, TrayCommand, UiState};

static TRAY_STATE: OnceLock<SharedState> = OnceLock::new();

/// 解码 assets/tray.png 为 RGBA。
pub fn icon_rgba() -> (Vec<u8>, u32, u32) {
    let bytes = include_bytes!("../assets/tray.png");
    match image::load_from_memory(bytes) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            (rgba.into_raw(), w, h)
        }
        Err(_) => {
            // 兜底:1x1 青色像素
            (vec![0, 229, 208, 255], 1, 1)
        }
    }
}

pub fn tray_icon() -> tray_icon::Icon {
    let (rgba, w, h) = icon_rgba();
    tray_icon::Icon::from_rgba(rgba, w, h).expect("托盘图标解码失败")
}

pub fn egui_icon() -> egui::IconData {
    let (rgba, w, h) = icon_rgba();
    egui::IconData {
        width: w,
        height: h,
        rgba,
    }
}

pub fn spawn_tray(
    state: SharedState,
    cmd_tx: std::sync::mpsc::Sender<Command>,
    tray_rx: std::sync::mpsc::Receiver<TrayCommand>,
) {
    let _ = TRAY_STATE.set(state.clone());
    std::thread::spawn(move || {
        let tooltip = initial_tooltip(&state.lock().unwrap());
        let menu = build_menu(&state.lock().unwrap());
        let tray = TrayIconBuilder::new()
            .with_id("touchbind-tray")
            .with_icon(tray_icon())
            .with_tooltip(tooltip)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_menu_on_right_click(true)
            .build();
        match tray {
            Ok(tray) => run_loop(tray, state, cmd_tx, tray_rx),
            Err(e) => {
                crate::logging::error(&format!("托盘初始化失败(继续以窗口模式运行): {e}"));
                if let Ok(mut st) = state.lock() {
                    st.tray_missing = true;
                }
                // 托盘不可用时仍需消费命令,避免 channel 堵塞
                loop {
                    let _ = tray_rx.recv();
                }
            }
        }
    });
}

fn initial_tooltip(st: &UiState) -> String {
    if st.issues.is_empty() {
        "TouchBind:正常".to_string()
    } else {
        format!("TouchBind:{} 处异常", st.issues.len())
    }
}

fn run_loop(
    tray: TrayIcon,
    state: SharedState,
    cmd_tx: std::sync::mpsc::Sender<Command>,
    tray_rx: std::sync::mpsc::Receiver<TrayCommand>,
) {
    let mut tooltip = initial_tooltip(&state.lock().unwrap());
    #[cfg(target_os = "windows")]
    let mut watchdog = TrayWatchdog::new();
    loop {
        // 1) worker 发来的更新
        while let Ok(cmd) = tray_rx.try_recv() {
            match cmd {
                TrayCommand::Update => {
                    let st = state.lock().unwrap();
                    let tip = if st.issues.is_empty() {
                        "TouchBind:正常".to_string()
                    } else {
                        format!("TouchBind:{} 处异常", st.issues.len())
                    };
                    if tip != tooltip {
                        tooltip = tip;
                        let _ = tray.set_tooltip(Some(&tooltip));
                    }
                    drop(st);
                    let menu = build_menu(&state.lock().unwrap());
                    tray.set_menu(Some(Box::new(menu)));
                }
                TrayCommand::Notify(msg) => {
                    // tray-icon 0.24 无气泡 API:tooltip 短暂提示 + 日志
                    crate::logging::info(&format!("托盘通知: {msg}"));
                    let _ = tray.set_tooltip(Some(&msg));
                    std::thread::sleep(Duration::from_millis(1200));
                    let _ = tray.set_tooltip(Some(&tooltip));
                }
            }
        }
        // 2) 托盘点击(左键打开窗口)
        poll_global_events(|cmd| {
            let _ = cmd_tx.send(cmd);
        });
        // 3) Windows 消息泵(托盘窗口消息)
        #[cfg(target_os = "windows")]
        pump_windows_messages();
        // 4) 托盘注册 watchdog(登录竞态自愈,见 TrayWatchdog 注释)
        #[cfg(target_os = "windows")]
        watchdog.step(&tray, &state);
        #[cfg(not(target_os = "windows"))]
        std::thread::sleep(Duration::from_millis(40));
        #[cfg(target_os = "windows")]
        std::thread::sleep(Duration::from_millis(20));
    }
}

// ---------- 托盘注册 watchdog(F1) ----------

/// tray-icon 0.24.x 在创建时若 `Shell_NotifyIconW(NIM_ADD)` 失败会**静默吞掉**
/// (crate 注释:等 TaskbarCreated 重挂)。登录自启与 explorer 竞态时广播早已错过,
/// 图标将永远缺失且 `build()` 仍返回 Ok。
///
/// 自愈方式:周期性用 `Shell_NotifyIconGetRect`(tray.rect())探测图标是否已注册;
/// 缺失时向托盘窗口 Post `TaskbarCreated` 消息(RegisterWindowMessage 值系统全局
/// 一致)——crate 的窗口过程对该消息执行 remove + register,即一次真正的 NIM_ADD。
/// 注:`set_visible` 只是 NIM_MODIFY(NIS_HIDDEN),救不回未注册的图标,不能用它。
#[cfg(target_os = "windows")]
struct TrayWatchdog {
    registered_ever: bool,
    consecutive_failures: u32,
    last_probe: Option<std::time::Instant>,
    started: std::time::Instant,
}

#[cfg(target_os = "windows")]
impl TrayWatchdog {
    fn new() -> Self {
        Self {
            registered_ever: false,
            consecutive_failures: 0,
            last_probe: None,
            started: std::time::Instant::now(),
        }
    }

    /// 探测节奏:前 60 秒(登录竞态窗口)高频,之后低频兜底。
    fn probe_interval(elapsed: Duration) -> Duration {
        if elapsed < Duration::from_secs(60) {
            Duration::from_secs(2)
        } else {
            Duration::from_secs(30)
        }
    }

    /// 连续失败多少次后置 tray_missing(让 GUI 显示横幅)。
    fn should_flag_missing(consecutive_failures: u32) -> bool {
        consecutive_failures >= 3
    }

    fn probe_due(&self, now: std::time::Instant) -> bool {
        match self.last_probe {
            None => true,
            Some(t) => {
                now.duration_since(t) >= Self::probe_interval(now.duration_since(self.started))
            }
        }
    }

    fn step(&mut self, tray: &TrayIcon, state: &SharedState) {
        let now = std::time::Instant::now();
        if !self.probe_due(now) {
            return;
        }
        self.last_probe = Some(now);

        if tray.rect().is_some() {
            if !self.registered_ever || self.consecutive_failures > 0 {
                crate::logging::info("托盘图标已注册(任务栏探测成功)");
            }
            self.registered_ever = true;
            self.consecutive_failures = 0;
            self.set_tray_missing(state, false);
        } else {
            self.consecutive_failures += 1;
            if self.consecutive_failures == 1 || self.consecutive_failures.is_multiple_of(5) {
                crate::logging::warn("托盘图标未注册,请求任务栏重挂…");
            }
            self.request_reregister();
            if Self::should_flag_missing(self.consecutive_failures) {
                self.set_tray_missing(state, true);
            }
        }
    }

    /// 广播 TaskbarCreated(与 explorer 重建任务栏时的行为一致;crate 窗口过程
    /// 收到后 remove + register,即一次真正的 NIM_ADD)。
    fn request_reregister(&self) {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, HWND_BROADCAST};
        static TASKBAR_RESTART: OnceLock<u32> = OnceLock::new();
        let msg = *TASKBAR_RESTART.get_or_init(|| unsafe {
            windows::Win32::UI::WindowsAndMessaging::RegisterWindowMessageA(windows::core::s!(
                "TaskbarCreated"
            ))
        });
        unsafe {
            let _ = PostMessageW(Some(HWND_BROADCAST), msg, WPARAM(0), LPARAM(0));
        }
    }

    fn set_tray_missing(&self, state: &SharedState, missing: bool) {
        if let Ok(mut st) = state.lock() {
            if st.tray_missing != missing {
                st.tray_missing = missing;
            }
        }
    }
}

#[cfg(target_os = "windows")]
#[test]
fn watchdog_probe_interval_aggressive_then_relaxed() {
    assert_eq!(
        TrayWatchdog::probe_interval(Duration::from_secs(5)),
        Duration::from_secs(2)
    );
    assert_eq!(
        TrayWatchdog::probe_interval(Duration::from_secs(59)),
        Duration::from_secs(2)
    );
    assert_eq!(
        TrayWatchdog::probe_interval(Duration::from_secs(61)),
        Duration::from_secs(30)
    );
}

#[cfg(target_os = "windows")]
#[test]
fn watchdog_flags_missing_after_three_failures() {
    assert!(!TrayWatchdog::should_flag_missing(0));
    assert!(!TrayWatchdog::should_flag_missing(2));
    assert!(TrayWatchdog::should_flag_missing(3));
}

/// worker 线程每轮调用:把托盘菜单/点击事件转换为 Command。
pub fn poll_global_events(mut f: impl FnMut(Command)) {
    let menu_rx = MenuEvent::receiver();
    while let Ok(ev) = menu_rx.try_recv() {
        let id = ev.id.0.clone();
        let cmd = resolve_menu_id(&id);
        if let Some(cmd) = cmd {
            f(cmd);
        }
    }
    let click_rx = TrayIconEvent::receiver();
    while let Ok(ev) = click_rx.try_recv() {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = ev
        {
            f(Command::ShowWindow);
        }
    }
}

/// 菜单 ID → Command(开关型菜单项需要读取当前状态取反)。
fn resolve_menu_id(id: &str) -> Option<Command> {
    match id {
        "autostart-toggle" => {
            let cur = TRAY_STATE
                .get()
                .and_then(|s| s.lock().ok())
                .and_then(|s| s.autostart_enabled)
                .unwrap_or(false);
            Some(Command::EnableAutostart(!cur))
        }
        "autorepair-toggle" => {
            let cur = TRAY_STATE
                .get()
                .and_then(|s| s.lock().ok())
                .map(|s| s.settings.auto_repair)
                .unwrap_or(false);
            Some(Command::SetAutoRepair(!cur))
        }
        _ => command_from_menu_id(id),
    }
}

#[cfg(target_os = "windows")]
fn pump_windows_messages() {
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
    };
    unsafe {
        let mut msg = MSG::default();
        loop {
            let r = PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE);
            if !r.as_bool() {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    // 抑制未使用告警
    let _ = (HWND::default(), WPARAM(0), LPARAM(0), LRESULT(0));
}

// ---------- 菜单构建 ----------

/// 菜单显示器项标签:友好名(主标识)+ 主屏徽标(R2:托盘统一友好名)。
fn display_label(st: &UiState, d: &crate::state::DisplayInfo) -> String {
    let mut label = st.display_name(&d.gdi_name);
    if d.primary {
        label.push_str(" [主屏]");
    }
    label
}

fn build_menu(st: &UiState) -> Menu {
    let menu = Menu::new();
    let _ = menu.append(&MenuItem::with_id("open", "打开 TouchBind", true, None));
    let _ = menu.append(&PredefinedMenuItem::separator());

    // 显示器 ▸
    let displays = Submenu::with_id("menu-displays", "显示器", !st.displays.is_empty());
    for d in &st.displays {
        let sub = Submenu::with_id(format!("disp|{}", d.gdi_name), display_label(st, d), true);
        for deg in [0u32, 90, 180, 270] {
            let txt = d.orientation_label_for(deg);
            let label = if d.rotation == deg {
                format!("✓ {txt}")
            } else {
                txt
            };
            let _ = sub.append(&MenuItem::with_id(
                format!("rotate|{}|{deg}", d.gdi_name),
                label,
                d.rotation != deg,
                None,
            ));
        }
        let _ = sub.append(&PredefinedMenuItem::separator());
        let next = (d.rotation + 90) % 360;
        let _ = sub.append(&MenuItem::with_id(
            format!("rotate|{}|{next}", d.gdi_name),
            "再转 90°",
            true,
            None,
        ));
        let _ = displays.append(&sub);
    }
    let _ = menu.append(&displays);

    // 触控屏 ▸
    if crate::platform::create().supports_touch_binding() {
        let touches = Submenu::with_id("menu-touch", "触控屏", !st.touches.is_empty());
        for t in &st.touches {
            let bound = match &t.current_display {
                Some(gdi) => {
                    let name = st.display_name(gdi);
                    if st
                        .displays
                        .iter()
                        .find(|d| d.gdi_name == *gdi)
                        .map(|d| st.is_tv(d))
                        .unwrap_or(false)
                    {
                        format!("已绑定 tv({name})")
                    } else {
                        format!("已绑定 {name}")
                    }
                }
                None => "未绑定".to_string(),
            };
            let label = format!(
                "{}({}) — {bound}",
                if t.product.is_empty() {
                    "触控设备"
                } else {
                    &t.product
                },
                t.vid_pid
            );
            let sub = Submenu::with_id(format!("touch|{}", t.vid_pid), label, true);
            for d in &st.displays {
                let _ = sub.append(&MenuItem::with_id(
                    format!("bind|{}|{}", t.interface_path, d.iface_path),
                    format!("绑定到 {}", display_label(st, d)),
                    true,
                    None,
                ));
            }
            let _ = sub.append(&PredefinedMenuItem::separator());
            let _ = sub.append(&MenuItem::with_id(
                format!("unbind|{}", t.interface_path),
                "解绑",
                t.digimon_value.is_some(),
                None,
            ));
            let _ = touches.append(&sub);
        }
        let _ = menu.append(&touches);
    }

    let _ = menu.append(&MenuItem::with_id("repair", "一键校验并修复", true, None));

    // 场景 ▸(应用 = 载入方向记忆 + 触控档案并热生效)
    if !st.settings.profiles.is_empty() {
        let profiles = Submenu::with_id("menu-profiles", "场景", true);
        for name in st.settings.profiles.keys() {
            let _ = profiles.append(&MenuItem::with_id(
                format!("profile|{name}"),
                format!("应用「{name}」"),
                true,
                None,
            ));
        }
        let _ = menu.append(&profiles);
    }

    let _ = menu.append(&PredefinedMenuItem::separator());

    let autostart = st.autostart_enabled.unwrap_or(false);
    let _ = menu.append(&CheckMenuItem::with_id(
        "autostart-toggle",
        "开机自启",
        true,
        autostart,
        None,
    ));
    let _ = menu.append(&CheckMenuItem::with_id(
        "autorepair-toggle",
        "自动修复",
        true,
        st.settings.auto_repair,
        None,
    ));
    // 主窗口始终置顶(R4):encode top|1/0,点击经 command_from_menu_id 转
    // SetAlwaysOnTop(置顶时 id 为 top|0 = 关,反之 top|1 = 开);
    // SetAlwaysOnTop 处理后会发 TrayCommand::Update 重建菜单,勾选态随之刷新
    let _ = menu.append(&CheckMenuItem::with_id(
        format!("top|{}", if st.settings.always_on_top { 0 } else { 1 }),
        "📌 始终置顶",
        true,
        st.settings.always_on_top,
        None,
    ));
    let _ = menu.append(&MenuItem::with_id("identify", "识别显示器", true, None));
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&MenuItem::with_id("exit", "退出", true, None));
    menu
}
