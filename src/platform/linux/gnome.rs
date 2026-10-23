//! GNOME Wayland 后端:Mutter DisplayConfig(D-Bus)+ GSettings 触控映射。

use std::collections::BTreeMap;
use std::time::Duration;

use crate::core::capability::{Access, Capabilities};
use crate::core::error::{CoreError, Result};
use crate::core::model::{Display, DisplayId, Mode, Rotation, TouchDevice, TouchDeviceId};
use crate::platform::{run_command, Platform};

use super::gnome_parse::{self, ApplyLogical, GnomeState};
use super::kde_parse;
use super::parse::is_touchscreen_name;

const TIMEOUT: Duration = Duration::from_secs(10);
const MUTTER_SERVICE: &str = "org.gnome.Mutter";
const MUTTER_PATH: &str = "/org/gnome/Mutter/DisplayConfig";
const MUTTER_INTERFACE: &str = "org.gnome.Mutter.DisplayConfig";
const TOUCH_SCHEMA: &str = "org.gnome.desktop.peripherals.touchscreen";

pub struct GnomePlatform;

impl GnomePlatform {
    pub fn new() -> Self {
        Self
    }

    fn state(&self) -> Result<GnomeState> {
        let json = run_command(
            "busctl",
            &[
                "--user",
                "--json=short",
                "call",
                MUTTER_SERVICE,
                MUTTER_PATH,
                MUTTER_INTERFACE,
                "GetCurrentState",
            ],
            TIMEOUT,
        )?;
        gnome_parse::parse_get_current_state(&json).map_err(CoreError::Platform)
    }

    fn apply(&self, state: &GnomeState, logicals: &[ApplyLogical]) -> Result<()> {
        match self.apply_once(state, logicals) {
            Ok(()) => Ok(()),
            Err(first) => {
                // Mutter 的 serial 在热插拔/并发修改后会过期;重读一次再重试。
                log::warn!("ApplyMonitorsConfig 失败，重读 serial 后重试: {first}");
                let fresh = self.state()?;
                self.apply_once(&fresh, logicals).map_err(|second| {
                    CoreError::Platform(format!(
                        "ApplyMonitorsConfig 失败: {second} (首次: {first})"
                    ))
                })
            }
        }
    }

    fn apply_once(&self, state: &GnomeState, logicals: &[ApplyLogical]) -> Result<()> {
        let serial = state.serial.to_string();
        let payload = gnome_parse::apply_gvariant(logicals);
        run_command(
            "busctl",
            &[
                "--user",
                "call",
                MUTTER_SERVICE,
                MUTTER_PATH,
                MUTTER_INTERFACE,
                "ApplyMonitorsConfig",
                "uua(iiduba(ssa{sv}))a{sv}",
                &serial,
                "2",
                &payload,
                "@a{sv} {}",
            ],
            TIMEOUT,
        )?;
        Ok(())
    }

    fn logical_for<'a>(
        logicals: &'a mut [ApplyLogical],
        connector: &str,
    ) -> Result<&'a mut ApplyLogical> {
        logicals
            .iter_mut()
            .find(|logical| {
                logical
                    .monitors
                    .iter()
                    .any(|(current, _)| current == connector)
            })
            .ok_or_else(|| CoreError::NotFound(connector.to_string()))
    }

    fn touch_schema(device: &TouchDeviceId) -> String {
        format!(
            "{TOUCH_SCHEMA}:/org/gnome/desktop/peripherals/touchscreens/{}:{}/",
            device.vendor_id, device.product_id
        )
    }

    fn read_binding(&self, device: &TouchDeviceId) -> Result<Option<Vec<String>>> {
        let output = run_command(
            "gsettings",
            &["get", &Self::touch_schema(device), "output"],
            TIMEOUT,
        )?;
        let values = gnome_parse::parse_gsettings_string_array(&output);
        if values.len() >= 3 {
            Ok(Some(values[..3].to_vec()))
        } else {
            Ok(None)
        }
    }
}

impl Default for GnomePlatform {
    fn default() -> Self {
        Self::new()
    }
}

fn proc_touch_devices() -> Vec<(String, String, String)> {
    let text = std::fs::read_to_string("/proc/bus/input/devices").unwrap_or_default();
    let devices = kde_parse::parse_proc_input_devices(&text);
    let mut unique: BTreeMap<(String, String, String), ()> = BTreeMap::new();

    for device in devices.values() {
        if is_touchscreen_name(&device.name) {
            unique.insert(
                (
                    device.vendor.clone(),
                    device.product.clone(),
                    device.name.clone(),
                ),
                (),
            );
        }
    }
    unique.into_keys().collect()
}

fn transform_for(rotation: Rotation) -> u32 {
    match rotation {
        Rotation::R0 => 0,
        Rotation::R90 => 1,
        Rotation::R180 => 2,
        Rotation::R270 => 3,
    }
}

impl Platform for GnomePlatform {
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
            "GNOME Wayland：显示通过 Mutter DisplayConfig，触控通过 GSettings".to_string(),
            "GNOME 的触控映射按 vendor:product 存储，注销后保留".to_string(),
        ];
        capabilities
    }

    fn list_displays(&self) -> Result<Vec<Display>> {
        Ok(self.state()?.to_displays())
    }

    fn list_modes(&self, id: &DisplayId) -> Result<Vec<Mode>> {
        self.list_displays()?
            .into_iter()
            .find(|display| display.id.connector == id.connector)
            .map(|display| display.available_modes)
            .ok_or_else(|| CoreError::NotFound(id.connector.clone()))
    }

    fn set_mode(&self, id: &DisplayId, mode: &Mode) -> Result<()> {
        let state = self.state()?;
        let monitor = state
            .monitors
            .iter()
            .find(|monitor| monitor.connector == id.connector)
            .ok_or_else(|| CoreError::NotFound(id.connector.clone()))?;
        let mode_id = monitor
            .modes
            .iter()
            .find(|candidate| {
                candidate.mode.width == mode.width
                    && candidate.mode.height == mode.height
                    && (candidate.mode.refresh_hz - mode.refresh_hz).abs() < 0.6
            })
            .map(|candidate| candidate.id.clone())
            .ok_or_else(|| {
                CoreError::NotFound(format!(
                    "{} 没有 {}x{}@{} 模式",
                    id.connector, mode.width, mode.height, mode.refresh_hz
                ))
            })?;

        let mut logicals = state.to_apply_logicals();
        {
            let logical = Self::logical_for(&mut logicals, &id.connector)?;
            for (connector, current) in &mut logical.monitors {
                if connector == &id.connector {
                    *current = mode_id.clone();
                }
            }
        }
        self.apply(&state, &logicals)
    }

    fn set_rotation(&self, id: &DisplayId, rotation: Rotation) -> Result<()> {
        let state = self.state()?;
        let mut logicals = state.to_apply_logicals();
        Self::logical_for(&mut logicals, &id.connector)?.transform = transform_for(rotation);
        self.apply(&state, &logicals)
    }

    fn set_scale(&self, id: &DisplayId, scale: f32) -> Result<()> {
        if !scale.is_finite() || scale <= 0.0 {
            return Err(CoreError::Invalid(format!("非法缩放倍率 {scale}")));
        }
        let state = self.state()?;
        let mut logicals = state.to_apply_logicals();
        Self::logical_for(&mut logicals, &id.connector)?.scale = scale;
        self.apply(&state, &logicals)
    }

    fn set_primary(&self, id: &DisplayId) -> Result<()> {
        let state = self.state()?;
        let mut logicals = state.to_apply_logicals();
        let target = logicals
            .iter()
            .position(|logical| {
                logical
                    .monitors
                    .iter()
                    .any(|(connector, _)| connector == &id.connector)
            })
            .ok_or_else(|| CoreError::NotFound(id.connector.clone()))?;

        for (index, logical) in logicals.iter_mut().enumerate() {
            logical.primary = index == target;
        }
        self.apply(&state, &logicals)
    }

    fn apply_layout(&self, positions: &[(DisplayId, (i32, i32))]) -> Result<()> {
        if positions.is_empty() {
            return Ok(());
        }
        let state = self.state()?;
        let mut logicals = state.to_apply_logicals();
        for (id, (x, y)) in positions {
            let logical = Self::logical_for(&mut logicals, &id.connector)?;
            logical.x = *x;
            logical.y = *y;
        }
        self.apply(&state, &logicals)
    }

    fn list_touch(&self) -> Result<Vec<TouchDevice>> {
        let displays = self.list_displays()?;
        let mut out = Vec::new();

        for (vendor, product, name) in proc_touch_devices() {
            let device = TouchDeviceId {
                vendor_id: vendor.clone(),
                product_id: product.clone(),
                name: name.clone(),
                path: Some(format!("gsettings:{vendor}:{product}")),
            };
            let bound_display = self
                .read_binding(&device)
                .ok()
                .flatten()
                .and_then(|triple| {
                    displays
                        .iter()
                        .find(|display| {
                            display.id.edid_vendor.as_deref() == Some(triple[0].as_str())
                                && display.id.edid_product.as_deref() == Some(triple[1].as_str())
                                && display.id.edid_serial.as_deref() == Some(triple[2].as_str())
                        })
                        .map(|display| display.id.clone())
                });

            out.push(TouchDevice {
                id: device,
                bound_display,
                pending_verify: false,
            });
        }
        Ok(out)
    }

    fn bind_touch(&self, device: &TouchDeviceId, display: &DisplayId) -> Result<()> {
        let vendor = display
            .edid_vendor
            .as_deref()
            .ok_or_else(|| CoreError::Unsupported("GNOME 触控绑定需要显示器 vendor".to_string()))?;
        let product = display.edid_product.as_deref().ok_or_else(|| {
            CoreError::Unsupported("GNOME 触控绑定需要显示器 product".to_string())
        })?;
        let serial = display
            .edid_serial
            .as_deref()
            .ok_or_else(|| CoreError::Unsupported("GNOME 触控绑定需要显示器 serial".to_string()))?;

        let value = format!(
            "['{}', '{}', '{}']",
            gnome_parse::escape_gvariant_string(vendor),
            gnome_parse::escape_gvariant_string(product),
            gnome_parse::escape_gvariant_string(serial)
        );
        run_command(
            "gsettings",
            &["set", &Self::touch_schema(device), "output", &value],
            TIMEOUT,
        )?;
        Ok(())
    }

    fn unbind_touch(&self, device: &TouchDeviceId) -> Result<()> {
        run_command(
            "gsettings",
            &["set", &Self::touch_schema(device), "output", "[]"],
            TIMEOUT,
        )?;
        Ok(())
    }

    fn is_elevated(&self) -> bool {
        true
    }
}
