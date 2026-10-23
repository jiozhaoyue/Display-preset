//! Hyprland 后端:通过 `hyprctl` JSON 读、`keyword` 写。

use std::collections::HashMap;
use std::time::Duration;

use crate::core::capability::{Access, Capabilities};
use crate::core::error::{CoreError, Result};
use crate::core::model::{Display, DisplayId, Mode, Rotation, TouchDevice, TouchDeviceId};
use crate::platform::{run_command, Platform};

use super::kde_parse;
use super::wlroots_parse;

const TIMEOUT: Duration = Duration::from_secs(10);

pub struct HyprlandPlatform;

impl HyprlandPlatform {
    pub fn new() -> Self {
        Self
    }

    fn monitors(&self) -> Result<Vec<Display>> {
        let json = run_command("hyprctl", &["monitors", "-j"], TIMEOUT)?;
        wlroots_parse::parse_hyprland_monitors(&json).map_err(CoreError::Platform)
    }

    fn monitor(&self, id: &DisplayId) -> Result<Display> {
        self.monitors()?
            .into_iter()
            .find(|display| display.id.connector == id.connector)
            .ok_or_else(|| CoreError::NotFound(id.connector.clone()))
    }
}

impl Default for HyprlandPlatform {
    fn default() -> Self {
        Self::new()
    }
}

fn transform_for(rotation: Rotation) -> u32 {
    match rotation {
        Rotation::R0 => 0,
        Rotation::R90 => 1,
        Rotation::R180 => 2,
        Rotation::R270 => 3,
    }
}

fn monitor_rule(
    display: &Display,
    mode: &Mode,
    scale: f32,
    transform: u32,
    x: i32,
    y: i32,
) -> String {
    format!(
        "{},{}x{}@{},{}x{},{},transform,{}",
        display.id.connector, mode.width, mode.height, mode.refresh_hz, x, y, scale, transform
    )
}

fn proc_names() -> HashMap<String, (String, String)> {
    let text = std::fs::read_to_string("/proc/bus/input/devices").unwrap_or_default();
    let devices = kde_parse::parse_proc_input_devices(&text);
    let mut out = HashMap::new();
    for device in devices.values() {
        out.entry(device.name.clone())
            .or_insert_with(|| (device.vendor.clone(), device.product.clone()));
    }
    out
}

impl Platform for HyprlandPlatform {
    fn capabilities(&self) -> Capabilities {
        let mut capabilities = Capabilities::unsupported();
        capabilities.displays = Access::ReadWrite;
        capabilities.modes = Access::ReadWrite;
        capabilities.rotation = Access::ReadWrite;
        capabilities.scale = Access::ReadWrite;
        capabilities.primary = Access::Unsupported;
        capabilities.layout = Access::ReadWrite;
        capabilities.touch_binding = Access::ReadWrite;
        capabilities.touch_auto_repair = Access::ReadWrite;
        // XDG autostart 与桌面无关，Linux 后端统一可写。
        capabilities.autostart = Access::ReadWrite;
        capabilities.notes = vec![
            "Hyprland 没有 primary 概念，主屏项只读".to_string(),
            "Hyprland 的触控 output 是全局设置，多触控设备时受限".to_string(),
        ];
        capabilities
    }

    fn list_displays(&self) -> Result<Vec<Display>> {
        self.monitors()
    }

    fn list_modes(&self, id: &DisplayId) -> Result<Vec<Mode>> {
        self.monitor(id).map(|display| display.available_modes)
    }

    fn set_mode(&self, id: &DisplayId, mode: &Mode) -> Result<()> {
        let display = self.monitor(id)?;
        let rule = monitor_rule(
            &display,
            mode,
            display.scale,
            transform_for(display.rotation),
            display.geometry.x,
            display.geometry.y,
        );
        run_command("hyprctl", &["keyword", "monitor", &rule], TIMEOUT)?;
        Ok(())
    }

    fn set_rotation(&self, id: &DisplayId, rotation: Rotation) -> Result<()> {
        let display = self.monitor(id)?;
        let mode = display
            .current_mode
            .clone()
            .ok_or_else(|| CoreError::NotFound("缺少当前模式".to_string()))?;
        let rule = monitor_rule(
            &display,
            &mode,
            display.scale,
            transform_for(rotation),
            display.geometry.x,
            display.geometry.y,
        );
        run_command("hyprctl", &["keyword", "monitor", &rule], TIMEOUT)?;
        Ok(())
    }

    fn set_scale(&self, id: &DisplayId, scale: f32) -> Result<()> {
        if !scale.is_finite() || scale <= 0.0 {
            return Err(CoreError::Invalid(format!("非法缩放倍率 {scale}")));
        }
        let display = self.monitor(id)?;
        let mode = display
            .current_mode
            .clone()
            .ok_or_else(|| CoreError::NotFound("缺少当前模式".to_string()))?;
        let rule = monitor_rule(
            &display,
            &mode,
            scale,
            transform_for(display.rotation),
            display.geometry.x,
            display.geometry.y,
        );
        run_command("hyprctl", &["keyword", "monitor", &rule], TIMEOUT)?;
        Ok(())
    }

    fn apply_layout(&self, positions: &[(DisplayId, (i32, i32))]) -> Result<()> {
        for (id, (x, y)) in positions {
            let display = self.monitor(id)?;
            let mode = display
                .current_mode
                .clone()
                .ok_or_else(|| CoreError::NotFound("缺少当前模式".to_string()))?;
            let rule = monitor_rule(
                &display,
                &mode,
                display.scale,
                transform_for(display.rotation),
                *x,
                *y,
            );
            run_command("hyprctl", &["keyword", "monitor", &rule], TIMEOUT)?;
        }
        Ok(())
    }

    fn list_touch(&self) -> Result<Vec<TouchDevice>> {
        let json = run_command("hyprctl", &["devices", "-j"], TIMEOUT)?;
        wlroots_parse::parse_hyprland_devices(&json, &proc_names()).map_err(CoreError::Platform)
    }

    fn bind_touch(&self, _device: &TouchDeviceId, display: &DisplayId) -> Result<()> {
        // Hyprland 目前只暴露全局 touchdevice output;多设备场景会互相覆盖。
        run_command(
            "hyprctl",
            &["keyword", "input:touchdevice:output", &display.connector],
            TIMEOUT,
        )?;
        Ok(())
    }

    fn unbind_touch(&self, _device: &TouchDeviceId) -> Result<()> {
        run_command(
            "hyprctl",
            &["keyword", "input:touchdevice:output", ""],
            TIMEOUT,
        )?;
        Ok(())
    }

    fn is_elevated(&self) -> bool {
        true
    }
}
