//! Windows 运行时集成:单实例互斥体、"唤起面板"跨实例事件、提权重启。
//!
//! 逻辑沿用 `legacy/touchbind` 的实机验证结论,仅把命名改为 Display Rig。
//! 热键(M8)与托盘不在此模块。

use std::sync::OnceLock;
use std::time::Duration;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::Security::{
    InitializeSecurityDescriptor, SetSecurityDescriptorDacl, PSECURITY_DESCRIPTOR,
    SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
    INFINITE, SYNCHRONIZATION_ACCESS_RIGHTS,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// SECURITY_DESCRIPTOR 的版本号恒为 1(windows crate 未导出对应常量)。
const SECURITY_DESCRIPTOR_REVISION: u32 = 1;
/// SYNCHRONIZE 访问权限位(OpenEventW 需要 EVENT_MODIFY_STATE | SYNCHRONIZE)。
const SYNCHRONIZE: u32 = 0x0010_0000;

const SHOW_PANEL_EVENT_NAME: PCWSTR = w!("Local\\DisplayRig.ShowPanel");

/// 单实例互斥体句柄(HANDLE 含裸指针、非 Send;句柄有意常驻进程生命周期)。
static SINGLE_INSTANCE_MUTEX: OnceLock<usize> = OnceLock::new();
/// "唤起面板"命名事件句柄(同上,存 usize 便于静态共享)。
static SHOW_PANEL_EVENT: OnceLock<usize> = OnceLock::new();

// ---------- 单实例 ----------

/// 返回 true 表示继续运行;false 表示已有实例在运行。
/// 注意:互斥体句柄有意不关闭——需在进程整个生命周期内存活以维持单实例语义。
pub fn try_single_instance() -> bool {
    unsafe {
        // 两次尝试:首个"已存在"可能来自正在退出的上一实例(提权重启交接、
        // 用户退出后立即重启)。此时若直接判定"已在运行",唤起事件的
        // SetEvent 会打到垂死实例上并静默退出,用户侧毫无反馈。
        // 等待其释放互斥体后重试一次,即可正常接管。
        for attempt in 0..2 {
            let Ok(handle) = CreateMutexW(None, false, w!("Local\\DisplayRig.SingleInstance"))
            else {
                return true; // 保守处理:创建失败不阻止启动
            };
            if GetLastError() != ERROR_ALREADY_EXISTS {
                // 首个实例:建立跨实例事件并常驻句柄。
                let _ = SINGLE_INSTANCE_MUTEX.set(handle.0 as usize);
                create_show_panel_event();
                return true;
            }
            // 未取得:本次句柄指向他人互斥体,先释放再重试。
            let _ = CloseHandle(handle);
            if attempt == 0 {
                std::thread::sleep(Duration::from_millis(500));
            }
        }
        false
    }
}

// ---------- 跨实例"唤起面板"信号 ----------

/// 创建自动复位命名事件,DACL 为 NULL(允许非提权实例向提权实例 SetEvent,
/// 反之亦然)。首实例启动时调用一次;句柄有意常驻进程生命周期。
fn create_show_panel_event() {
    unsafe {
        let mut sd = SECURITY_DESCRIPTOR::default();
        let psd = PSECURITY_DESCRIPTOR(&mut sd as *mut _ as *mut _);
        if InitializeSecurityDescriptor(psd, SECURITY_DESCRIPTOR_REVISION).is_err() {
            return;
        }
        // NULL DACL = 不限制访问(本地命名对象,风险可接受:仅用于唤醒面板)。
        if SetSecurityDescriptorDacl(psd, true, None, false).is_err() {
            return;
        }
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: psd.0,
            bInheritHandle: false.into(),
        };
        if let Ok(handle) = CreateEventW(
            Some(&sa as *const SECURITY_ATTRIBUTES),
            false,
            false,
            SHOW_PANEL_EVENT_NAME,
        ) {
            let _ = SHOW_PANEL_EVENT.set(handle.0 as usize);
        }
    }
}

/// 第二实例调用:唤醒运行中的实例显示面板。true = 已通知。
pub fn notify_show_panel() -> bool {
    unsafe {
        let Ok(handle) = OpenEventW(
            SYNCHRONIZATION_ACCESS_RIGHTS(EVENT_MODIFY_STATE.0 | SYNCHRONIZE),
            false,
            SHOW_PANEL_EVENT_NAME,
        ) else {
            return false;
        };
        let notified = SetEvent(handle).is_ok();
        let _ = CloseHandle(handle);
        notified
    }
}

/// 首实例启动监听:每收到一次信号调用一次 `on_show`。
/// 事件句柄不可用(创建失败或非首实例)时返回 false。
pub fn spawn_show_panel_listener(on_show: impl Fn() + Send + 'static) -> bool {
    let Some(raw) = SHOW_PANEL_EVENT.get().copied() else {
        return false;
    };
    std::thread::spawn(move || {
        // HANDLE 含裸指针、非 Send,故在监听线程内部构造。
        let handle = HANDLE(raw as *mut core::ffi::c_void);
        loop {
            let result = unsafe { WaitForSingleObject(handle, INFINITE) };
            if result != WAIT_OBJECT_0 {
                break;
            }
            on_show();
        }
    });
    true
}

// ---------- 提权重启 ----------

/// 以管理员身份重启自身;成功返回 true(调用方应立即退出)。
pub fn relaunch_elevated() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let exe = HSTRING::from(exe.as_os_str());
    let verb = HSTRING::from("runas");
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(exe.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    result.0 as usize > 32
}
