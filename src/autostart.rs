//! 开机自启。
//!
//! - Windows:计划任务 `schtasks /SC ONLOGON /RL HIGHEST`(登录后免 UAC 提权启动);
//! - Linux:XDG autostart,`$XDG_CONFIG_HOME/autostart/display-rig.desktop`;
//! - macOS:不在 v1 范围,明确返回错误。

use std::path::Path;

/// Linux XDG autostart 桌面项内容。纯函数,便于单测(各平台均可编译)。
pub fn desktop_entry(exe: &Path) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Display Rig\n\
         Exec=\"{}\" --tray\n\
         X-GNOME-Autostart-enabled=true\n",
        exe.display()
    )
}

// ---------- Windows ----------

#[cfg(target_os = "windows")]
pub fn set_enabled(enable: bool) -> Result<(), String> {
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
        let task_run = format!("\"{exe}\" --tray");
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
        // 任务本就不存在时 /Delete 也会失败,此时查询确认后视为成功。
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

// ---------- Linux ----------

#[cfg(target_os = "linux")]
fn autostart_dir() -> Option<std::path::PathBuf> {
    // BaseDirs::config_dir() 已按 XDG_CONFIG_HOME → ~/.config 的顺序解析。
    directories::BaseDirs::new().map(|base| base.config_dir().join("autostart"))
}

#[cfg(target_os = "linux")]
pub fn set_enabled(enable: bool) -> Result<(), String> {
    let dir = autostart_dir().ok_or("找不到配置目录")?;
    let path = dir.join("display-rig.desktop");
    if enable {
        std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        let exe = std::env::current_exe().map_err(|error| error.to_string())?;
        std::fs::write(&path, desktop_entry(&exe)).map_err(|error| error.to_string())?;
    } else {
        let _ = std::fs::remove_file(&path);
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn query_enabled() -> bool {
    autostart_dir()
        .map(|dir| dir.join("display-rig.desktop").exists())
        .unwrap_or(false)
}

// ---------- macOS ----------

#[cfg(target_os = "macos")]
pub fn set_enabled(_enable: bool) -> Result<(), String> {
    Err("macOS 不在 v1 范围".to_string())
}

#[cfg(target_os = "macos")]
pub fn query_enabled() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_entry_contains_required_fields() {
        let entry = desktop_entry(Path::new("/opt/display-rig/display-rig"));
        assert!(entry.starts_with("[Desktop Entry]\n"));
        assert!(entry.contains("Type=Application\n"));
        assert!(entry.contains("Name=Display Rig\n"));
        assert!(entry.contains("Exec=\"/opt/display-rig/display-rig\" --tray\n"));
        assert!(entry.contains("X-GNOME-Autostart-enabled=true\n"));
    }
}
