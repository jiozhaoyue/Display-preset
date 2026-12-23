//! Linux 平台: X11 与 Wayland 多桌面后端、纯解析器与 Unix IPC。

pub mod gnome_parse;
pub mod kde_parse;
pub mod parse;
pub mod wlroots_parse;

#[cfg(target_os = "linux")]
pub mod gnome;
#[cfg(target_os = "linux")]
pub mod hyprland;
#[cfg(target_os = "linux")]
pub mod ipc;
#[cfg(target_os = "linux")]
pub mod kde;
#[cfg(target_os = "linux")]
pub mod sway;
#[cfg(target_os = "linux")]
pub mod x11;

#[cfg(target_os = "linux")]
fn has_kwin_dbus() -> bool {
    std::process::Command::new("busctl")
        .args(["--user", "status", "org.kde.KWin"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// 根据会话环境选择 Linux 后端。
#[cfg(target_os = "linux")]
pub fn detect() -> Box<dyn crate::platform::Platform> {
    use crate::platform::unsupported::UnsupportedPlatform;

    let wayland = std::env::var("WAYLAND_DISPLAY")
        .map(|value| !value.is_empty())
        .unwrap_or(false)
        || std::env::var("XDG_SESSION_TYPE")
            .map(|value| value.eq_ignore_ascii_case("wayland"))
            .unwrap_or(false);
    let x11 = std::env::var("DISPLAY")
        .map(|value| !value.is_empty())
        .unwrap_or(false);

    if wayland {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .to_ascii_uppercase();
        if desktop.contains("KDE")
            || std::env::var_os("KDE_FULL_SESSION").is_some()
            || (desktop.is_empty() && has_kwin_dbus())
        {
            Box::new(kde::KdePlatform::new())
        } else if desktop.contains("GNOME") {
            Box::new(gnome::GnomePlatform::new())
        } else if desktop.contains("SWAY") || std::env::var_os("SWAYSOCK").is_some() {
            Box::new(sway::SwayPlatform::new())
        } else if desktop.contains("HYPRLAND")
            || std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
        {
            Box::new(hyprland::HyprlandPlatform::new())
        } else {
            Box::new(
                UnsupportedPlatform::new(
                    "未识别的 Wayland 桌面；已支持 KDE Plasma、GNOME、Sway、Hyprland。",
                )
                .with_xdg_autostart(),
            )
        }
    } else if x11 {
        Box::new(x11::X11Platform::new())
    } else if has_kwin_dbus() {
        Box::new(kde::KdePlatform::new())
    } else {
        Box::new(
            UnsupportedPlatform::new(
                "未检测到 DISPLAY；请在图形会话中运行，或使用 --capabilities 查看能力。",
            )
            .with_xdg_autostart(),
        )
    }
}
