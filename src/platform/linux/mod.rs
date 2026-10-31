//! Linux 平台:X11 后端与纯解析器。
//!
//! `parse` 不依赖 FFI/子进程,可在所有平台单测;`x11` 只经 `run_command`
//! 调用 `xrandr` / `xinput`,不链接任何 X11 库。

pub mod gnome_parse;
pub mod kde_parse;
pub mod parse;
pub mod wlroots_parse;

// 未识别会话的兜底后端移至 `platform::unsupported`,与 macOS 引导版共用。
#[cfg(target_os = "linux")]
pub mod gnome;
#[cfg(target_os = "linux")]
pub mod hyprland;
#[cfg(target_os = "linux")]
pub mod kde;
#[cfg(target_os = "linux")]
pub mod sway;
#[cfg(target_os = "linux")]
pub mod x11;

/// 根据会话环境选择 Linux 后端。
///
/// X11 走 xrandr/xinput；Wayland 按桌面分别走 KDE / GNOME / wlroots，
/// 未识别的桌面返回明确不支持的只读后端。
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
        if desktop.contains("KDE") {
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
    } else {
        Box::new(
            UnsupportedPlatform::new(
                "未检测到 DISPLAY；请在图形会话中运行，或使用 --capabilities 查看能力。",
            )
            .with_xdg_autostart(),
        )
    }
}
