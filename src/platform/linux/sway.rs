//! Sway 后端:通过 `swaymsg` IPC(JSON 读、命令写)。

use std::time::Duration;

use crate::core::capability::{Access, Capabilities};
use crate::core::error::{CoreError, Result};
use crate::core::model::{Display, DisplayId, Mode, Rotation, TouchDevice, TouchDeviceId};
use crate::platform::{run_command, Platform};

use super::wlroots_parse;

const TIMEOUT: Duration = Duration::from_secs(10);

pub struct SwayPlatform;

impl SwayPlatform {
    pub fn new() -> Self {
        Self
    }

    fn displays(&self) -> Result<Vec<Display>> {
        let json = run_command("swaymsg", &["-t", "get_outputs", "-r"], TIMEOUT)?;
        wlroots_parse::parse_sway_outputs(&json).map_err(CoreError::Platform)
    }
}

impl Default for SwayPlatform {
    fn default() -> Self {
        Self::new()
    }
}

fn sway_identifier(device: &TouchDeviceId) -> Result<String> {
    if let Some(path) = &device.path {
        if let Some(identifier) = path.strip_prefix("sway:") {
            if !identifier.is_empty() {
                return Ok(identifier.to_string());
            }
        }
    }
    if !device.name.trim().is_empty() {
        return Ok(device.name.clone());
    }
    Err(CoreError::Invalid(
        "Sway 触控设备缺少 identifier".to_string(),
    ))
}

impl Platform for SwayPlatform {
    fn capabilities(&self) -> Capabilities {
        let mut capabilities = Capabilities::unsupported();
        capabilities.displays = Access::ReadWrite;
        capabilities.modes = Access::ReadWrite;
        capabilities.rotation = Access::ReadWrite;
        capabilities.scale = Access::ReadWrite;
        capabilities.primary = Access::ReadOnly;
        capabilities.layout = Access::ReadWrite;
        capabilities.touch_binding = Access::ReadWrite;
        capabilities.touch_auto_repair = Access::ReadWrite;
        // XDG autostart 与桌面无关，Linux 后端统一可写。
        capabilities.autostart = Access::ReadWrite;
        capabilities.notes = vec![
            "Sway：显示/触控通过 swaymsg IPC；Sway 没有主屏写入语义".to_string(),
            "重载 Sway 配置后需要重新应用触控映射".to_string(),
        ];
        capabilities
    }

    fn list_displays(&self) -> Result<Vec<Display>> {
        self.displays()
    }

    fn list_modes(&self, id: &DisplayId) -> Result<Vec<Mode>> {
        self.displays()?
            .into_iter()
            .find(|display| display.id.connector == id.connector)
            .map(|display| display.available_modes)
            .ok_or_else(|| CoreError::NotFound(id.connector.clone()))
    }

    fn set_mode(&self, id: &DisplayId, mode: &Mode) -> Result<()> {
        let command = format!(
            "output {} mode {}x{}@{}Hz",
            id.connector, mode.width, mode.height, mode.refresh_hz
        );
        run_command("swaymsg", &[&command], TIMEOUT)?;
        Ok(())
    }

    fn set_rotation(&self, id: &DisplayId, rotation: Rotation) -> Result<()> {
        let value = match rotation {
            Rotation::R0 => "normal",
            Rotation::R90 => "90",
            Rotation::R180 => "180",
            Rotation::R270 => "270",
        };
        let command = format!("output {} transform {value}", id.connector);
        run_command("swaymsg", &[&command], TIMEOUT)?;
        Ok(())
    }

    fn set_scale(&self, id: &DisplayId, scale: f32) -> Result<()> {
        if !scale.is_finite() || scale <= 0.0 {
            return Err(CoreError::Invalid(format!("非法缩放倍率 {scale}")));
        }
        let command = format!("output {} scale {scale}", id.connector);
        run_command("swaymsg", &[&command], TIMEOUT)?;
        Ok(())
    }

    fn apply_layout(&self, positions: &[(DisplayId, (i32, i32))]) -> Result<()> {
        if positions.is_empty() {
            return Ok(());
        }

        let mut command = String::new();
        for (id, (x, y)) in positions {
            command.push_str(&format!("output {} position {x} {y}; ", id.connector));
        }
        let command = command.trim_end_matches("; ").to_string();
        run_command("swaymsg", &[&command], TIMEOUT)?;
        Ok(())
    }

    fn list_touch(&self) -> Result<Vec<TouchDevice>> {
        let json = run_command("swaymsg", &["-t", "get_inputs", "-r"], TIMEOUT)?;
        wlroots_parse::parse_sway_inputs(&json).map_err(CoreError::Platform)
    }

    fn bind_touch(&self, device: &TouchDeviceId, display: &DisplayId) -> Result<()> {
        let identifier = sway_identifier(device)?;
        let command = format!("input {} map_to_output {}", identifier, display.connector);
        run_command("swaymsg", &[&command], TIMEOUT)?;
        Ok(())
    }

    fn unbind_touch(&self, device: &TouchDeviceId) -> Result<()> {
        let identifier = sway_identifier(device)?;
        let command = format!("input {identifier} map_to_output");
        run_command("swaymsg", &[&command], TIMEOUT)?;
        Ok(())
    }

    fn is_elevated(&self) -> bool {
        true
    }
}
