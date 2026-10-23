//! X11 后端:通过 `xrandr` / `xinput` 子进程完成显示与触控操作。
//!
//! 不链接 libX11;所有命令都带 `LC_ALL=C` 与超时(见 `platform::run_command`)。

use std::time::Duration;

use crate::core::capability::{Access, Capabilities};
use crate::core::error::{CoreError, Result};
use crate::core::model::{Display, DisplayId, Mode, Rotation, TouchDevice, TouchDeviceId};
use crate::platform::{run_command, Platform};

use super::parse;

const TIMEOUT: Duration = Duration::from_secs(10);

pub struct X11Platform;

impl X11Platform {
    pub fn new() -> Self {
        Self
    }
}

impl Default for X11Platform {
    fn default() -> Self {
        Self::new()
    }
}

impl Platform for X11Platform {
    fn capabilities(&self) -> Capabilities {
        let mut capabilities = Capabilities::unsupported();
        capabilities.displays = Access::ReadWrite;
        capabilities.modes = Access::ReadWrite;
        capabilities.rotation = Access::ReadWrite;
        capabilities.scale = Access::ReadWrite;
        capabilities.primary = Access::ReadWrite;
        capabilities.layout = Access::ReadWrite;
        capabilities.touch_binding = Access::ReadWrite;
        capabilities.touch_auto_repair = Access::ReadWrite;
        // XDG autostart 与桌面无关，Linux 后端统一可写。
        capabilities.autostart = Access::ReadWrite;
        capabilities.notes = vec![
            "X11 触控映射通过 xinput，注销后需重新应用".to_string(),
            "Wayland 会话请使用对应桌面后端（KDE / GNOME / Sway / Hyprland）".to_string(),
        ];
        capabilities
    }

    fn list_displays(&self) -> Result<Vec<Display>> {
        let text = run_command("xrandr", &["--query"], TIMEOUT)?;
        Ok(parse::parse_xrandr(&text))
    }

    fn list_modes(&self, id: &DisplayId) -> Result<Vec<Mode>> {
        self.list_displays()?
            .into_iter()
            .find(|display| display.id.connector == id.connector)
            .map(|display| display.available_modes)
            .ok_or_else(|| CoreError::NotFound(id.connector.clone()))
    }

    fn set_mode(&self, id: &DisplayId, mode: &Mode) -> Result<()> {
        let mode_name = format!("{}x{}", mode.width, mode.height);
        let refresh = mode.refresh_hz.round() as u32;
        if refresh > 0 {
            let refresh = refresh.to_string();
            run_command(
                "xrandr",
                &[
                    "--output",
                    &id.connector,
                    "--mode",
                    &mode_name,
                    "--rate",
                    &refresh,
                ],
                TIMEOUT,
            )?;
        } else {
            run_command(
                "xrandr",
                &["--output", &id.connector, "--mode", &mode_name],
                TIMEOUT,
            )?;
        }
        Ok(())
    }

    fn set_rotation(&self, id: &DisplayId, rotation: Rotation) -> Result<()> {
        let value = match rotation {
            Rotation::R0 => "normal",
            Rotation::R90 => "left",
            Rotation::R180 => "inverted",
            Rotation::R270 => "right",
        };
        run_command(
            "xrandr",
            &["--output", &id.connector, "--rotate", value],
            TIMEOUT,
        )?;
        Ok(())
    }

    fn set_scale(&self, id: &DisplayId, scale: f32) -> Result<()> {
        if !scale.is_finite() || scale <= 0.0 {
            return Err(CoreError::Invalid(format!("非法缩放倍率 {scale}")));
        }
        let value = format!("{scale}x{scale}");
        run_command(
            "xrandr",
            &["--output", &id.connector, "--scale", &value],
            TIMEOUT,
        )?;
        Ok(())
    }

    fn set_primary(&self, id: &DisplayId) -> Result<()> {
        run_command("xrandr", &["--output", &id.connector, "--primary"], TIMEOUT)?;
        Ok(())
    }

    fn apply_layout(&self, positions: &[(DisplayId, (i32, i32))]) -> Result<()> {
        if positions.is_empty() {
            return Ok(());
        }

        // 一次 xrandr 调用携带全部 --output/--pos,避免分步应用产生中间拓扑。
        let mut owned: Vec<String> = Vec::with_capacity(positions.len() * 4);
        for (id, (x, y)) in positions {
            owned.push("--output".to_string());
            owned.push(id.connector.clone());
            owned.push("--pos".to_string());
            owned.push(format!("{x}x{y}"));
        }
        let args: Vec<&str> = owned.iter().map(String::as_str).collect();
        run_command("xrandr", &args, TIMEOUT)?;
        Ok(())
    }

    fn list_touch(&self) -> Result<Vec<TouchDevice>> {
        let text = run_command("xinput", &["list", "--long"], TIMEOUT)?;
        Ok(parse::parse_xinput_long(&text))
    }

    fn bind_touch(&self, device: &TouchDeviceId, display: &DisplayId) -> Result<()> {
        let identifier = touch_identifier(device)?;
        run_command(
            "xinput",
            &["map-to-output", &identifier, &display.connector],
            TIMEOUT,
        )?;
        Ok(())
    }

    fn unbind_touch(&self, device: &TouchDeviceId) -> Result<()> {
        let identifier = touch_identifier(device)?;
        // 重置为恒等变换矩阵 = 恢复整桌映射。
        run_command(
            "xinput",
            &[
                "set-prop",
                &identifier,
                "Coordinate Transformation Matrix",
                "1",
                "0",
                "0",
                "0",
                "1",
                "0",
                "0",
                "0",
                "1",
            ],
            TIMEOUT,
        )?;
        Ok(())
    }

    fn is_elevated(&self) -> bool {
        true
    }
}

fn touch_identifier(device: &TouchDeviceId) -> Result<String> {
    if let Some(path) = &device.path {
        if let Some(id) = path.strip_prefix("xinput:") {
            if !id.is_empty() {
                return Ok(id.to_string());
            }
        }
    }
    if !device.name.trim().is_empty() {
        return Ok(device.name.clone());
    }
    Err(CoreError::Invalid(
        "触控设备既没有 xinput id 也没有名称".to_string(),
    ))
}
