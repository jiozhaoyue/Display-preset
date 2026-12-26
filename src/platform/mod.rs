//! Platform abstraction and backends.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::core::capability::Capabilities;
use crate::core::error::{CoreError, Result};
use crate::core::model::{Display, DisplayId, Mode, Rotation, TouchDevice, TouchDeviceId};

pub mod common;
pub mod linux;
pub mod mock;
pub mod unsupported;

#[cfg(target_os = "windows")]
pub mod windows;
#[cfg(target_os = "windows")]
pub mod windows_runtime;

// ---------- 进程级运行时(单实例 / 唤起面板) ----------
// GUI 入口调用;非 Windows 平台暂不提供单实例语义,返回"继续运行"的空实现。

/// 返回 true 表示本进程可以继续持有主窗口;false 表示已有实例在运行。
#[cfg(target_os = "windows")]
pub fn try_single_instance() -> bool {
    windows_runtime::try_single_instance()
}

#[cfg(target_os = "linux")]
pub fn try_single_instance() -> bool {
    linux::ipc::try_single_instance()
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn try_single_instance() -> bool {
    true
}

/// 通知已在运行的实例显示主窗口。返回 false 表示没有可通知的实例。
#[cfg(target_os = "windows")]
pub fn notify_existing_instance() -> bool {
    windows_runtime::notify_show_panel()
}

#[cfg(target_os = "linux")]
pub fn notify_existing_instance() -> bool {
    linux::ipc::notify_show()
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn notify_existing_instance() -> bool {
    false
}

/// 通知守护进程重新加载配置与预设。
#[cfg(target_os = "linux")]
pub fn notify_daemon_reload() {
    let _ = linux::ipc::send_signal("RELOAD");
}

#[cfg(not(target_os = "linux"))]
pub fn notify_daemon_reload() {}

/// 通知后台守护进程退出。
#[cfg(target_os = "linux")]
pub fn notify_daemon_quit() {
    let _ = linux::ipc::send_signal("QUIT");
}

#[cfg(not(target_os = "linux"))]
pub fn notify_daemon_quit() {}

/// 在系统文件管理器中打开指定目录。
pub fn open_folder(path: &std::path::Path) -> std::result::Result<(), String> {
    let _ = std::fs::create_dir_all(path);
    #[cfg(target_os = "linux")]
    let status = Command::new("xdg-open").arg(path).spawn();
    #[cfg(target_os = "windows")]
    let status = Command::new("explorer").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let status = Command::new("open").arg(path).spawn();
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    let status: std::io::Result<std::process::Child> = Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "unsupported platform",
    ));
    status.map(|_| ()).map_err(|e| e.to_string())
}

/// 检查后台守护进程是否已在运行。
#[cfg(target_os = "linux")]
pub fn is_daemon_running() -> bool {
    linux::ipc::is_daemon_running()
}

#[cfg(not(target_os = "linux"))]
pub fn is_daemon_running() -> bool {
    false
}

/// 在后台线程监听"唤起面板"信号;每次收到信号调用 `on_show`。
#[cfg(target_os = "windows")]
pub fn spawn_show_listener(on_show: impl Fn() + Send + 'static) {
    let _ = windows_runtime::spawn_show_panel_listener(on_show);
}

#[cfg(target_os = "linux")]
pub fn spawn_show_listener(on_show: impl Fn() + Send + 'static) {
    linux::ipc::spawn_listener(move |_| on_show());
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn spawn_show_listener(_on_show: impl Fn() + Send + 'static) {}

/// 守护进程监听通用 IPC 信号（SHOW / RELOAD / QUIT）。
#[cfg(target_os = "linux")]
pub fn spawn_ipc_listener(on_signal: impl Fn(&str) + Send + 'static) {
    linux::ipc::spawn_listener(on_signal);
}

#[cfg(target_os = "windows")]
pub fn spawn_ipc_listener(on_signal: impl Fn(&str) + Send + 'static) {
    let _ = windows_runtime::spawn_show_panel_listener(move || on_signal("SHOW"));
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn spawn_ipc_listener(_on_signal: impl Fn(&str) + Send + 'static) {}

#[cfg(target_os = "linux")]
pub fn cleanup_ipc() {
    linux::ipc::cleanup_socket();
}

#[cfg(not(target_os = "linux"))]
pub fn cleanup_ipc() {}

/// Returns the backend for the current OS and session.
///
/// Windows: CCD/GDI + Digimon. Linux: X11 via xrandr/xinput; Wayland dispatches
/// to the KDE / GNOME / Sway / Hyprland backends, and unknown desktops get an
/// explicit unsupported backend. Other platforms (macOS 引导版): all-unsupported
/// 后端,能力矩阵如实、写操作返回退出码 3,绝不回退到带假数据的 MockPlatform。
pub fn platform() -> Box<dyn Platform> {
    #[cfg(target_os = "windows")]
    {
        Box::new(windows::WindowsPlatform)
    }
    #[cfg(target_os = "linux")]
    {
        linux::detect()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        Box::new(unsupported::UnsupportedPlatform::new(
            "当前平台的显示管理与触控绑定暂未支持(macOS 为 v1.1 只读引导:可编译、可启动、能力矩阵如实;CoreGraphics 集成留待后续决策)。",
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlatformEvent {
    TopologyChanged,
    TouchChanged,
    CommandFinished { ok: bool, message: String },
}

pub trait Platform: Send + Sync {
    fn capabilities(&self) -> Capabilities;
    fn list_displays(&self) -> Result<Vec<Display>>;
    fn list_modes(&self, id: &DisplayId) -> Result<Vec<Mode>>;

    fn set_mode(&self, _id: &DisplayId, _mode: &Mode) -> Result<()> {
        Err(CoreError::Unsupported("set display mode".into()))
    }

    fn set_rotation(&self, _id: &DisplayId, _rotation: Rotation) -> Result<()> {
        Err(CoreError::Unsupported("set display rotation".into()))
    }

    fn set_scale(&self, _id: &DisplayId, _scale: f32) -> Result<()> {
        Err(CoreError::Unsupported("set display scale".into()))
    }

    /// 缩放支持档位(倍率,1.0 = 96dpi = 100%)。空表 = 平台无法获取或修改。
    fn list_scale_options(&self, _id: &DisplayId) -> Result<Vec<f32>> {
        Ok(Vec::new())
    }

    fn set_primary(&self, _id: &DisplayId) -> Result<()> {
        Err(CoreError::Unsupported("set primary display".into()))
    }

    fn apply_layout(&self, _positions: &[(DisplayId, (i32, i32))]) -> Result<()> {
        Err(CoreError::Unsupported("apply display layout".into()))
    }

    fn list_touch(&self) -> Result<Vec<TouchDevice>>;
    fn bind_touch(&self, _device: &TouchDeviceId, _display: &DisplayId) -> Result<()> {
        Err(CoreError::Unsupported("bind touch device".into()))
    }

    fn unbind_touch(&self, _device: &TouchDeviceId) -> Result<()> {
        Err(CoreError::Unsupported("unbind touch device".into()))
    }

    fn is_elevated(&self) -> bool {
        false
    }

    fn poll_events(&self) -> Vec<PlatformEvent> {
        Vec::new()
    }
}

/// Runs an external command with a clean C locale and a hard timeout.
pub fn run_command(program: &str, args: &[&str], timeout: Duration) -> Result<String> {
    let mut child = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                CoreError::Unsupported(format!("{program} is not installed"))
            } else {
                CoreError::Platform(format!("cannot start {program}: {error}"))
            }
        })?;

    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut stdout = String::new();
                let mut stderr = String::new();
                if let Some(mut pipe) = child.stdout.take() {
                    let _ = pipe.read_to_string(&mut stdout);
                }
                if let Some(mut pipe) = child.stderr.take() {
                    let _ = pipe.read_to_string(&mut stderr);
                }

                if status.success() {
                    return Ok(stdout);
                }

                return Err(CoreError::Platform(format!(
                    "{program} failed: {}",
                    stderr.trim()
                )));
            }
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(CoreError::Timeout(format!(
                        "{program} did not finish within {timeout:?}"
                    )));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => {
                return Err(CoreError::Platform(format!(
                    "cannot wait for {program}: {error}"
                )));
            }
        }
    }
}
