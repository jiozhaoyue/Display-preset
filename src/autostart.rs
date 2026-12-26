//! 开机自启管理。
//!
//! - Windows: 计划任务 `schtasks /SC ONLOGON /RL HIGHEST`（登录后免 UAC 提权启动）；
//! - Linux: 统一管理 `systemd --user display-rig.service` 与 XDG autostart，自动去重防止双启；
//! - macOS: 不在支持范围，明确返回错误。

use std::path::Path;

/// Linux XDG autostart 桌面项内容。纯函数，便于各平台单测。
pub fn desktop_entry(exe: &Path, start_minimized: bool) -> String {
    let arg = if start_minimized { "--tray" } else { "--gui" };
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Display Rig\n\
         Exec=\"{}\" {}\n\
         Icon=display-rig\n\
         X-GNOME-Autostart-enabled=true\n",
        exe.display(),
        arg
    )
}

// ---------- Windows ----------

#[cfg(target_os = "windows")]
pub fn set_enabled(enable: bool, start_minimized: bool) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    /// 不弹控制台窗口。
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let task = || {
        let mut command = std::process::Command::new("schtasks");
        command.creation_flags(CREATE_NO_WINDOW);
        command
    };

    if enable {
        let exe = std::env::current_exe()
            .map_err(|error| format!("获取可执行文件路径失败: {error}"))?
            .to_string_lossy()
            .to_string();
        let task_run = if start_minimized {
            format!("\"{exe}\" --tray")
        } else {
            format!("\"{exe}\"")
        };
        let output = task()
            .args([
                "/Create",
                "/TN",
                "Display Rig",
                "/TR",
                &task_run,
                "/SC",
                "ONLOGON",
                "/RL",
                "HIGHEST",
                "/F",
            ])
            .output()
            .map_err(|error| error.to_string())?;
        if !output.status.success() {
            let message = format!(
                "{} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return Err(format!(
                "schtasks /Create 失败(需要管理员权限): {}",
                message.trim()
            ));
        }
        Ok(())
    } else {
        let output = task()
            .args(["/Delete", "/TN", "Display Rig", "/F"])
            .output()
            .map_err(|error| error.to_string())?;
        if !output.status.success() && query_enabled() {
            return Err("schtasks /Delete 失败(需要管理员权限)".to_string());
        }
        Ok(())
    }
}

#[cfg(target_os = "windows")]
pub fn query_enabled() -> bool {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    std::process::Command::new("schtasks")
        .args(["/Query", "/TN", "Display Rig"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

#[cfg(target_os = "windows")]
pub fn backend_label() -> &'static str {
    if query_enabled() {
        "Windows 计划任务"
    } else {
        "未启用"
    }
}

// ---------- Linux ----------

#[cfg(target_os = "linux")]
fn autostart_dir() -> Option<std::path::PathBuf> {
    directories::BaseDirs::new().map(|base| base.config_dir().join("autostart"))
}

#[cfg(target_os = "linux")]
fn xdg_desktop_path() -> Option<std::path::PathBuf> {
    autostart_dir().map(|dir| dir.join("display-rig.desktop"))
}

#[cfg(target_os = "linux")]
fn has_systemd_unit_file() -> bool {
    if Path::new("/usr/lib/systemd/user/display-rig.service").exists()
        || Path::new("/etc/systemd/user/display-rig.service").exists()
    {
        return true;
    }
    directories::BaseDirs::new()
        .map(|base| {
            base.config_dir()
                .join("systemd/user/display-rig.service")
                .exists()
        })
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn is_systemd_service_enabled() -> bool {
    std::process::Command::new("systemctl")
        .args(["--user", "is-enabled", "display-rig.service"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn set_systemd_service_enabled(enable: bool) -> bool {
    let action = if enable { "enable" } else { "disable" };
    std::process::Command::new("systemctl")
        .args(["--user", action, "display-rig.service"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
pub fn set_enabled(enable: bool, start_minimized: bool) -> Result<(), String> {
    let desktop_path = xdg_desktop_path().ok_or("找不到配置目录")?;

    if !enable {
        let _ = std::fs::remove_file(&desktop_path);
        if is_systemd_service_enabled() {
            let _ = set_systemd_service_enabled(false);
        }
        return Ok(());
    }

    // 静默进托盘且系统已安装 display-rig.service：优先走 systemd 用户服务，并清理 XDG 自启项防止双启。
    if start_minimized && has_systemd_unit_file() && set_systemd_service_enabled(true) {
        let _ = std::fs::remove_file(&desktop_path);
        return Ok(());
    }

    // 否则走 XDG autostart，并禁用 systemd 服务防止双启。
    if is_systemd_service_enabled() {
        let _ = set_systemd_service_enabled(false);
    }
    let dir = autostart_dir().ok_or("找不到配置目录")?;
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    std::fs::write(&desktop_path, desktop_entry(&exe, start_minimized))
        .map_err(|error| error.to_string())?;
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn query_enabled() -> bool {
    let xdg = xdg_desktop_path().map(|p| p.exists()).unwrap_or(false);
    xdg || is_systemd_service_enabled()
}

#[cfg(target_os = "linux")]
pub fn backend_label() -> &'static str {
    let systemd = is_systemd_service_enabled();
    let xdg = xdg_desktop_path().map(|p| p.exists()).unwrap_or(false);
    match (systemd, xdg) {
        (true, true) => "systemd + XDG（将自动去重）",
        (true, false) => "systemd 用户服务",
        (false, true) => "XDG 自启项",
        (false, false) => "未启用",
    }
}

// ---------- macOS ----------

#[cfg(target_os = "macos")]
pub fn set_enabled(_enable: bool, _start_minimized: bool) -> Result<(), String> {
    Err("macOS 暂不支持开机自启".to_string())
}

#[cfg(target_os = "macos")]
pub fn query_enabled() -> bool {
    false
}

#[cfg(target_os = "macos")]
pub fn backend_label() -> &'static str {
    "不支持"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_entry_respects_start_minimized() {
        let tray = desktop_entry(Path::new("/usr/bin/display-rig"), true);
        assert!(tray.starts_with("[Desktop Entry]\n"));
        assert!(tray.contains("Type=Application\n"));
        assert!(tray.contains("Name=Display Rig\n"));
        assert!(tray.contains("Exec=\"/usr/bin/display-rig\" --tray\n"));
        assert!(tray.contains("X-GNOME-Autostart-enabled=true\n"));

        let gui = desktop_entry(Path::new("/usr/bin/display-rig"), false);
        assert!(gui.contains("Exec=\"/usr/bin/display-rig\" --gui\n"));
    }
}
