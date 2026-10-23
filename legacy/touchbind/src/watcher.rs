//! Windows 变更监视:独立线程上的隐藏顶层窗口。
//! - WM_DISPLAYCHANGE → 显示拓扑变化
//! - RegisterDeviceNotification(GUID_DEVINTERFACE_HID / GUID_DEVINTERFACE_MONITOR)→ WM_DEVICECHANGE
//! - 全局热键表(store::HotkeyBinding)→ WM_HOTKEY → command_for_action → Command
//!   (worker 经 set_hotkeys 更新表;重载经 WM_APP 自定义消息跨线程通知)
//!
//! 显示拓扑/设备事件经 500ms 节流后发送 Command::Refresh 给 worker。

use crate::state::Command;
use crate::store::HotkeyAction;

/// HotkeyAction → worker Command 的纯映射(全平台可单测;动作与命令一一对应,
/// 置顶切换等"需要运行时状态"的逻辑由 worker 侧处理)。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))] // 仅热键线程(Windows)消费
pub fn command_for_action(action: HotkeyAction) -> Command {
    match action {
        HotkeyAction::RotateTouch90 => Command::RotateTouch90,
        HotkeyAction::RotateTouchLeft => Command::RotateTouchLeft,
        HotkeyAction::RotateTouchRight => Command::RotateTouchRight,
        HotkeyAction::RotateTouch0 => Command::RotateTouch0,
        HotkeyAction::RotateTouch180 => Command::RotateTouch180,
        HotkeyAction::ToggleAlwaysOnTop => Command::ToggleAlwaysOnTop,
        HotkeyAction::Identify => Command::Identify,
        HotkeyAction::Repair => Command::Repair,
        HotkeyAction::CycleProfile => Command::CycleProfile,
    }
}

#[cfg(target_os = "windows")]
pub mod imp {
    use std::cell::{Cell, RefCell};
    use std::sync::mpsc::Sender;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use windows::core::w;
    use windows::Win32::Devices::Display::GUID_DEVINTERFACE_MONITOR;
    use windows::Win32::Devices::HumanInterfaceDevice::GUID_DEVINTERFACE_HID;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, PostMessageW,
        PostQuitMessage, RegisterClassW, RegisterDeviceNotificationW, TranslateMessage,
        DBT_DEVICEARRIVAL, DBT_DEVICEREMOVECOMPLETE, DBT_DEVTYP_DEVICEINTERFACE,
        DEVICE_NOTIFY_WINDOW_HANDLE, DEV_BROADCAST_DEVICEINTERFACE_W, MSG, WINDOW_EX_STYLE,
        WINDOW_STYLE, WM_APP, WM_DESTROY, WM_DEVICECHANGE, WM_DISPLAYCHANGE, WM_HOTKEY, WNDCLASSW,
    };

    use crate::platform::common::hotkeys::modifier_flags;
    use crate::state::Command;
    use crate::store::{HotkeyAction, HotkeyBinding};

    /// 自定义消息:通知 wndproc 全量重载热键表(WM_APP 段保留给应用私有消息)
    const WM_APP_RELOAD_HOTKEYS: u32 = WM_APP + 1;
    /// 热键 id 上限(id = 表下标 + 1);重载前注销也清理到该上限
    const MAX_HOTKEY_IDS: i32 = 32;

    thread_local! {
        static TX: RefCell<Option<Sender<Command>>> = const { RefCell::new(None) };
        static LAST_EVENT: Cell<Instant> = Cell::new(Instant::now() - Duration::from_secs(3600));
    }

    /// watcher 隐藏窗口句柄(isize 存储,跨线程可取;未创建时为空)
    static WATCHER_HWND: OnceLock<isize> = OnceLock::new();
    /// 当前热键表(worker 经 set_hotkeys 更新,wndproc 重载时读取)
    static HOTKEY_TABLE: Mutex<Vec<HotkeyBinding>> = Mutex::new(Vec::new());

    /// 全量替换热键表并通知 watcher 线程重注册(跨线程安全:仅 PostMessage)。
    /// 窗口尚未创建时(启动竞态)表先暂存,watcher 建窗后会按当前表注册。
    pub fn set_hotkeys(hotkeys: Vec<HotkeyBinding>) {
        if let Ok(mut table) = HOTKEY_TABLE.lock() {
            *table = hotkeys;
        }
        if let Some(&hwnd) = WATCHER_HWND.get() {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(hwnd as *mut core::ffi::c_void)),
                    WM_APP_RELOAD_HOTKEYS,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    pub fn spawn(cmd_tx: Sender<Command>) {
        std::thread::spawn(move || {
            if let Err(e) = unsafe { run(cmd_tx) } {
                crate::logging::warn(&format!("变更监视线程退出: {e}"));
            }
        });
    }

    fn throttled_send(cmd: Command) {
        let now = Instant::now();
        if now.duration_since(LAST_EVENT.get()) < Duration::from_millis(500) {
            return;
        }
        LAST_EVENT.set(now);
        TX.with(|tx| {
            if let Some(tx) = tx.borrow().as_ref() {
                let _ = tx.send(cmd);
            }
        });
    }

    /// 热键 id → 启用的绑定动作(id = 表内下标 + 1;禁用项/越界 id 忽略)。
    fn action_for_id(id: i32) -> Option<HotkeyAction> {
        if id <= 0 {
            return None;
        }
        let table = HOTKEY_TABLE.lock().ok()?;
        table
            .get(id as usize - 1)
            .filter(|hk| hk.enabled)
            .map(|hk| hk.action)
    }

    /// 全量重载:注销全部热键 id 后按当前表重注册(id = 下标 + 1)。
    /// 禁用项不注册;单个注册失败(组合键被占用等)仅告警并继续其余热键。
    fn reload_hotkeys(hwnd: HWND) {
        for id in 1..=MAX_HOTKEY_IDS {
            let _ = unsafe { UnregisterHotKey(Some(hwnd), id) };
        }
        let table = HOTKEY_TABLE.lock().map(|t| t.clone()).unwrap_or_default();
        let enabled_total = table.iter().filter(|hk| hk.enabled).count();
        let mut registered = 0usize;
        for (i, hk) in table.iter().enumerate() {
            let id = i as i32 + 1;
            if id > MAX_HOTKEY_IDS {
                crate::logging::warn(&format!("热键表超过 {MAX_HOTKEY_IDS} 项,多余项已忽略"));
                break;
            }
            if !hk.enabled {
                continue;
            }
            let mods = HOT_KEY_MODIFIERS(modifier_flags(&hk.modifiers));
            match unsafe { RegisterHotKey(Some(hwnd), id, mods, hk.vk) } {
                Ok(()) => registered += 1,
                Err(e) => crate::logging::warn(&format!(
                    "注册热键 {:?}(vk 0x{:02X})失败(可能被占用): {e}",
                    hk.action, hk.vk
                )),
            }
        }
        crate::logging::info(&format!("全局热键:已注册 {registered}/{enabled_total} 个"));
    }

    unsafe extern "system" fn wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_DISPLAYCHANGE => {
                throttled_send(Command::Refresh);
                LRESULT(0)
            }
            WM_DEVICECHANGE => {
                if wparam.0 as u32 == DBT_DEVICEARRIVAL
                    || wparam.0 as u32 == DBT_DEVICEREMOVECOMPLETE
                {
                    throttled_send(Command::Refresh);
                }
                LRESULT(0)
            }
            WM_APP_RELOAD_HOTKEYS => {
                reload_hotkeys(hwnd);
                LRESULT(0)
            }
            WM_HOTKEY => {
                if let Some(action) = action_for_id(wparam.0 as i32) {
                    TX.with(|tx| {
                        if let Some(tx) = tx.borrow().as_ref() {
                            let _ = tx.send(crate::watcher::command_for_action(action));
                        }
                    });
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    unsafe fn register_dev_notify(hwnd: HWND, guid: windows::core::GUID) {
        let mut dbc = DEV_BROADCAST_DEVICEINTERFACE_W {
            dbcc_size: std::mem::size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32,
            dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE.0,
            dbcc_reserved: 0,
            dbcc_classguid: guid,
            dbcc_name: [0; 1],
        };
        if let Err(e) = RegisterDeviceNotificationW(
            windows::Win32::Foundation::HANDLE(hwnd.0),
            &mut dbc as *mut _ as *const std::ffi::c_void,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        ) {
            crate::logging::warn(&format!("RegisterDeviceNotification 失败: {e}"));
        }
    }

    unsafe fn run(cmd_tx: Sender<Command>) -> Result<(), String> {
        let hmodule = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let hinstance = windows::Win32::Foundation::HINSTANCE(hmodule.0);
        let class_name = w!("TouchBindWatcherWnd");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinstance,
            lpszClassName: class_name,
            ..Default::default()
        };
        let atom = RegisterClassW(&wc);
        if atom == 0 {
            return Err(format!(
                "RegisterClassW 失败,错误码 {}",
                windows::Win32::Foundation::GetLastError().0
            ));
        }
        // 注意:必须是不带 HWND_MESSAGE 的普通(隐藏)顶层窗口,
        // message-only 窗口收不到 RegisterDeviceNotification。
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("TouchBind watcher"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance),
            None,
        )
        .map_err(|e| format!("CreateWindowExW 失败: {e}"))?;
        TX.with(|tx| *tx.borrow_mut() = Some(cmd_tx));
        let _ = WATCHER_HWND.set(hwnd.0 as isize);

        register_dev_notify(hwnd, GUID_DEVINTERFACE_HID);
        register_dev_notify(hwnd, GUID_DEVINTERFACE_MONITOR);
        // 建窗后按当前表注册热键(覆盖 set_hotkeys 先于建窗的启动竞态;
        // 之后的表变更走 WM_APP_RELOAD_HOTKEYS 重载)
        reload_hotkeys(hwnd);

        let mut msg = MSG::default();
        loop {
            let r = GetMessageW(&mut msg, None, 0, 0);
            if r.0 == 0 || r.0 == -1 {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        Ok(())
    }
}

#[cfg(target_os = "windows")]
pub use imp::set_hotkeys;
#[cfg(target_os = "windows")]
pub use imp::spawn;

#[cfg(not(target_os = "windows"))]
pub fn set_hotkeys(_hotkeys: Vec<crate::store::HotkeyBinding>) {}

#[cfg(not(target_os = "windows"))]
pub fn spawn(_cmd_tx: std::sync::mpsc::Sender<crate::state::Command>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_for_action_maps_all_actions() {
        assert!(matches!(
            command_for_action(HotkeyAction::RotateTouch90),
            Command::RotateTouch90
        ));
        assert!(matches!(
            command_for_action(HotkeyAction::RotateTouchLeft),
            Command::RotateTouchLeft
        ));
        assert!(matches!(
            command_for_action(HotkeyAction::RotateTouchRight),
            Command::RotateTouchRight
        ));
        assert!(matches!(
            command_for_action(HotkeyAction::RotateTouch0),
            Command::RotateTouch0
        ));
        assert!(matches!(
            command_for_action(HotkeyAction::RotateTouch180),
            Command::RotateTouch180
        ));
        assert!(matches!(
            command_for_action(HotkeyAction::ToggleAlwaysOnTop),
            Command::ToggleAlwaysOnTop
        ));
        assert!(matches!(
            command_for_action(HotkeyAction::Identify),
            Command::Identify
        ));
        assert!(matches!(
            command_for_action(HotkeyAction::Repair),
            Command::Repair
        ));
        assert!(matches!(
            command_for_action(HotkeyAction::CycleProfile),
            Command::CycleProfile
        ));
    }
}
