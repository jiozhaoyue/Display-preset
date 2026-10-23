//! 开机自启:
//! - Windows:计划任务 `schtasks /Create /TN TouchBind /SC ONLOGON /RL HIGHEST`(免 UAC 提权自启)
//! - Linux:`~/.config/autostart/touchbind.desktop`
//! - macOS:~/Library/LaunchAgents/com.touchbind.plist

#[cfg(target_os = "windows")]
pub fn set_enabled(enable: bool) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let task = || {
        let mut c = std::process::Command::new("schtasks");
        c.creation_flags(CREATE_NO_WINDOW);
        c
    };
    if enable {
        let exe = std::env::current_exe()
            .map_err(|e| format!("获取 exe 路径失败: {e}"))?
            .to_string_lossy()
            .to_string();
        let tr = format!("\"{exe}\"");
        let out = task()
            .args([
                "/Create",
                "/TN",
                "TouchBind",
                "/TR",
                &tr,
                "/SC",
                "ONLOGON",
                "/RL",
                "HIGHEST",
                "/F",
            ])
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            let msg = format!(
                "{} {}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            return Err(format!(
                "schtasks /Create 失败(需要管理员权限): {}",
                msg.trim()
            ));
        }
        Ok(())
    } else {
        let out = task()
            .args(["/Delete", "/TN", "TouchBind", "/F"])
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() && query_enabled() {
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
        .args(["/Query", "/TN", "TouchBind"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
pub fn set_enabled(enable: bool) -> Result<(), String> {
    let dir = dirs::home_dir()
        .ok_or("找不到 HOME")?
        .join(".config/autostart");
    let path = dir.join("touchbind.desktop");
    if enable {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let content = format!(
            "[Desktop Entry]\nType=Application\nName=TouchBind\nExec=\"{}\"\nX-GNOME-Autostart-enabled=true\n",
            exe.display()
        );
        std::fs::write(&path, content).map_err(|e| e.to_string())?;
    } else {
        let _ = std::fs::remove_file(&path);
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn query_enabled() -> bool {
    dirs::home_dir()
        .map(|h| h.join(".config/autostart/touchbind.desktop").exists())
        .unwrap_or(false)
}

#[cfg(target_os = "macos")]
pub fn set_enabled(enable: bool) -> Result<(), String> {
    let home = dirs::home_dir().ok_or("找不到 HOME")?;
    let dir = home.join("Library/LaunchAgents");
    let path = dir.join("com.touchbind.plist");
    if enable {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let content = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>Label</key><string>com.touchbind</string><key>ProgramArguments</key><array><string>{}</string></array><key>RunAtLoad</key><true/></dict></plist>\n",
            exe.display()
        );
        std::fs::write(&path, content).map_err(|e| e.to_string())?;
    } else {
        let _ = std::fs::remove_file(&path);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn query_enabled() -> bool {
    dirs::home_dir()
        .map(|h| h.join("Library/LaunchAgents/com.touchbind.plist").exists())
        .unwrap_or(false)
}
