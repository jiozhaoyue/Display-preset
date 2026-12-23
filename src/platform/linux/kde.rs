//! KDE Plasma Wayland 后端: 显示走 `kscreen-doctor`, 触控走 KWin D-Bus。

use std::collections::HashMap;
use std::time::Duration;

use crate::core::capability::{Access, Capabilities};
use crate::core::error::{CoreError, Result};
use crate::core::model::{Display, DisplayId, Mode, Rotation, TouchDevice, TouchDeviceId};
use crate::platform::{run_command, Platform};

use super::kde_parse::{self, KscreenOutput, ProcInputDevice};
use super::parse::is_touchscreen_name;

const TIMEOUT: Duration = Duration::from_secs(10);
const KWIN_SERVICE: &str = "org.kde.KWin";
const INPUT_INTERFACE: &str = "org.kde.KWin.InputDevice";

pub struct KdePlatform;

impl KdePlatform {
    pub fn new() -> Self {
        Self
    }

    fn kscreen_outputs(&self) -> Result<Vec<KscreenOutput>> {
        let text = run_command("kscreen-doctor", &["-o"], TIMEOUT)?;
        Ok(kde_parse::parse_kscreen_output(&text))
    }

    fn display_output(&self, id: &DisplayId) -> Result<KscreenOutput> {
        self.kscreen_outputs()?
            .into_iter()
            .find(|output| output.name == id.connector)
            .ok_or_else(|| CoreError::NotFound(id.connector.clone()))
    }

    fn kwin_paths(&self) -> Result<Vec<String>> {
        match run_command("busctl", &["--user", "tree", KWIN_SERVICE], TIMEOUT) {
            Ok(tree) => {
                let paths = kde_parse::parse_kwin_paths(&tree);
                if paths.is_empty() {
                    Ok(fallback_kwin_paths())
                } else {
                    Ok(paths)
                }
            }
            Err(CoreError::Unsupported(_)) => Err(CoreError::Unsupported(
                "busctl 不可用；KDE Wayland 触控映射需要 systemd/busctl".to_string(),
            )),
            Err(_) => Ok(fallback_kwin_paths()),
        }
    }

    fn busctl_get_string(&self, path: &str, property: &str) -> Option<String> {
        let output = run_command(
            "busctl",
            &[
                "--user",
                "get-property",
                KWIN_SERVICE,
                path,
                INPUT_INTERFACE,
                property,
            ],
            TIMEOUT,
        )
        .ok()?;
        kde_parse::parse_busctl_string(&output)
    }

    fn busctl_get_bool(&self, path: &str, property: &str) -> Option<bool> {
        let output = run_command(
            "busctl",
            &[
                "--user",
                "get-property",
                KWIN_SERVICE,
                path,
                INPUT_INTERFACE,
                property,
            ],
            TIMEOUT,
        )
        .ok()?;
        kde_parse::parse_busctl_bool(&output)
    }

    fn busctl_set_string(&self, path: &str, property: &str, value: &str) -> Result<()> {
        run_command(
            "busctl",
            &[
                "--user",
                "set-property",
                KWIN_SERVICE,
                path,
                INPUT_INTERFACE,
                property,
                "s",
                value,
            ],
            TIMEOUT,
        )?;
        Ok(())
    }
}

impl Default for KdePlatform {
    fn default() -> Self {
        Self::new()
    }
}

fn fallback_kwin_paths() -> Vec<String> {
    (0..32)
        .map(|index| format!("/org/kde/KWin/InputDevice/event{index}"))
        .collect()
}

fn kwin_path(device: &TouchDeviceId) -> Result<String> {
    if let Some(path) = &device.path {
        if let Some(path) = path.strip_prefix("kwin:") {
            if !path.is_empty() {
                return Ok(path.to_string());
            }
        }
    }
    Err(CoreError::Invalid(
        "KDE 触控设备缺少 KWin 对象路径".to_string(),
    ))
}

impl Platform for KdePlatform {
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
        capabilities.autostart = Access::ReadWrite;
        capabilities.notes = vec![
            "KDE Wayland：显示操作通过 kscreen-doctor，触控映射通过 KWin D-Bus".to_string(),
            "注销后 KWin 会重置触控 outputName，后台守护自动重放绑定".to_string(),
        ];
        capabilities
    }

    fn list_displays(&self) -> Result<Vec<Display>> {
        Ok(self
            .kscreen_outputs()?
            .into_iter()
            .filter(|output| output.enabled && output.connected)
            .map(KscreenOutput::into_display)
            .collect())
    }

    fn list_modes(&self, id: &DisplayId) -> Result<Vec<Mode>> {
        Ok(self
            .display_output(id)?
            .modes
            .into_iter()
            .map(|mode| mode.mode)
            .collect())
    }

    fn set_mode(&self, id: &DisplayId, mode: &Mode) -> Result<()> {
        let output = self.display_output(id)?;
        let found = output
            .modes
            .iter()
            .find(|candidate| {
                candidate.mode.width == mode.width
                    && candidate.mode.height == mode.height
                    && (candidate.mode.refresh_hz - mode.refresh_hz).abs() < 0.6
            })
            .ok_or_else(|| {
                CoreError::NotFound(format!(
                    "{} 没有 {}x{}@{} 模式",
                    id.connector, mode.width, mode.height, mode.refresh_hz
                ))
            })?;

        let argument = format!("output.{}.mode.{}", id.connector, found.id);
        run_command("kscreen-doctor", &[&argument], TIMEOUT)?;
        Ok(())
    }

    fn set_rotation(&self, id: &DisplayId, rotation: Rotation) -> Result<()> {
        let value = match rotation {
            Rotation::R0 => "none",
            Rotation::R90 => "left",
            Rotation::R180 => "inverted",
            Rotation::R270 => "right",
        };
        let argument = format!("output.{}.rotation.{value}", id.connector);
        run_command("kscreen-doctor", &[&argument], TIMEOUT)?;
        Ok(())
    }

    fn set_scale(&self, id: &DisplayId, scale: f32) -> Result<()> {
        if !scale.is_finite() || scale <= 0.0 {
            return Err(CoreError::Invalid(format!("非法缩放倍率 {scale}")));
        }
        let argument = format!("output.{}.scale.{}", id.connector, scale);
        run_command("kscreen-doctor", &[&argument], TIMEOUT)?;
        Ok(())
    }

    fn set_primary(&self, id: &DisplayId) -> Result<()> {
        let argument = format!("output.{}.primary", id.connector);
        run_command("kscreen-doctor", &[&argument], TIMEOUT)?;
        Ok(())
    }

    fn apply_layout(&self, positions: &[(DisplayId, (i32, i32))]) -> Result<()> {
        if positions.is_empty() {
            return Ok(());
        }

        let arguments: Vec<String> = positions
            .iter()
            .map(|(id, (x, y))| format!("output.{}.position.{x},{y}", id.connector))
            .collect();
        let refs: Vec<&str> = arguments.iter().map(String::as_str).collect();
        run_command("kscreen-doctor", &refs, TIMEOUT)?;
        Ok(())
    }

    fn list_touch(&self) -> Result<Vec<TouchDevice>> {
        let displays = self.list_displays()?;
        let proc_map: HashMap<String, ProcInputDevice> =
            std::fs::read_to_string("/proc/bus/input/devices")
                .map(|text| kde_parse::parse_proc_input_devices(&text))
                .unwrap_or_default();

        // 优先用 /proc/bus/input/devices 预筛候选触控 eventN，避免每轮轮询对全部键鼠 fork busctl。
        let fast_candidates: Vec<String> = proc_map
            .iter()
            .filter(|(_, info)| is_touchscreen_name(&info.name))
            .map(|(event, _)| format!("/org/kde/KWin/InputDevice/{event}"))
            .collect();

        let paths = if fast_candidates.is_empty() {
            self.kwin_paths()?
        } else {
            fast_candidates
        };

        let mut out = Vec::new();
        for path in paths {
            let is_touch = self.busctl_get_bool(&path, "touch").unwrap_or(false);
            let kwin_name = self.busctl_get_string(&path, "name");
            let event = path.rsplit('/').next().unwrap_or("").to_string();
            let info = proc_map.get(&event);

            let effective_name = kwin_name
                .clone()
                .filter(|n| !n.is_empty())
                .or_else(|| info.map(|entry| entry.name.clone()))
                .unwrap_or_else(|| event.clone());

            if !is_touch && !is_touchscreen_name(&effective_name) {
                continue;
            }
            // 若 KWin 对象不存在（如 /proc 残留），busctl get-property outputName 会返回 None。
            let Some(output_name) = self.busctl_get_string(&path, "outputName") else {
                continue;
            };

            let bound_display = if output_name.is_empty() {
                None
            } else {
                displays
                    .iter()
                    .find(|display| display.id.connector == output_name)
                    .map(|display| display.id.clone())
                    .or_else(|| Some(DisplayId::from_connector(output_name)))
            };

            out.push(TouchDevice {
                id: TouchDeviceId {
                    vendor_id: info.map(|entry| entry.vendor.clone()).unwrap_or_default(),
                    product_id: info.map(|entry| entry.product.clone()).unwrap_or_default(),
                    name: effective_name,
                    path: Some(format!("kwin:{path}")),
                },
                bound_display,
                pending_verify: false,
            });
        }
        Ok(out)
    }

    fn bind_touch(&self, device: &TouchDeviceId, display: &DisplayId) -> Result<()> {
        let path = kwin_path(device)?;
        self.busctl_set_string(&path, "outputName", &display.connector)
    }

    fn unbind_touch(&self, device: &TouchDeviceId) -> Result<()> {
        let path = kwin_path(device)?;
        self.busctl_set_string(&path, "outputName", "")
    }

    fn is_elevated(&self) -> bool {
        true
    }
}
