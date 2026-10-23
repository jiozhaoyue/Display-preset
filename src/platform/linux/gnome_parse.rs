//! GNOME Wayland(Mutter DisplayConfig)的纯解析与 GVariant 构造。
//!
//! 输入是 `busctl --json=short call ... GetCurrentState` 的 JSON;输出是
//! 平台无关的 `GnomeState`。`ApplyMonitorsConfig` 的参数是 GVariant 文本,
//! 这里只负责生成字符串,实际 D-Bus 调用在 `gnome.rs`。

use serde_json::Value;

use crate::core::model::{Display, DisplayId, Geometry, Mode, Rotation};

#[derive(Debug, Clone, PartialEq)]
pub struct GnomeMode {
    pub id: String,
    pub mode: Mode,
    pub current: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GnomeMonitor {
    pub connector: String,
    pub vendor: String,
    pub product: String,
    pub serial: String,
    pub modes: Vec<GnomeMode>,
}

impl GnomeMonitor {
    pub fn current_mode_id(&self) -> String {
        self.modes
            .iter()
            .find(|mode| mode.current)
            .or_else(|| self.modes.first())
            .map(|mode| mode.id.clone())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GnomeLogical {
    pub x: i32,
    pub y: i32,
    pub scale: f32,
    pub transform: u32,
    pub primary: bool,
    /// GetCurrentState 的逻辑监视器只带 connector/vendor/product/serial。
    pub monitors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GnomeState {
    pub serial: u32,
    pub monitors: Vec<GnomeMonitor>,
    pub logical: Vec<GnomeLogical>,
}

/// ApplyMonitorsConfig 需要 (connector, mode_id) 而不是完整的显示器描述。
#[derive(Debug, Clone, PartialEq)]
pub struct ApplyLogical {
    pub x: i32,
    pub y: i32,
    pub scale: f32,
    pub transform: u32,
    pub primary: bool,
    pub monitors: Vec<(String, String)>,
}

impl GnomeState {
    pub fn to_displays(&self) -> Vec<Display> {
        let mut out = Vec::new();
        for logical in &self.logical {
            for connector in &logical.monitors {
                let Some(monitor) = self
                    .monitors
                    .iter()
                    .find(|monitor| monitor.connector == *connector)
                else {
                    continue;
                };

                let current_id = monitor.current_mode_id();
                let current_mode = monitor
                    .modes
                    .iter()
                    .find(|mode| mode.id == current_id)
                    .map(|mode| mode.mode.clone())
                    .or_else(|| monitor.modes.first().map(|mode| mode.mode.clone()));

                let mut modes: Vec<Mode> =
                    monitor.modes.iter().map(|mode| mode.mode.clone()).collect();
                modes.sort_by(|left, right| {
                    left.width
                        .cmp(&right.width)
                        .then(left.height.cmp(&right.height))
                        .then(
                            left.refresh_hz
                                .partial_cmp(&right.refresh_hz)
                                .unwrap_or(std::cmp::Ordering::Equal),
                        )
                });
                modes.dedup_by(|left, right| {
                    left.width == right.width
                        && left.height == right.height
                        && (left.refresh_hz - right.refresh_hz).abs() < 0.01
                });

                out.push(Display {
                    id: DisplayId {
                        connector: monitor.connector.clone(),
                        edid_vendor: non_empty(&monitor.vendor),
                        edid_product: non_empty(&monitor.product),
                        edid_serial: non_empty(&monitor.serial),
                        interface_path: None,
                    },
                    name: if monitor.product.is_empty() {
                        monitor.connector.clone()
                    } else {
                        monitor.product.clone()
                    },
                    enabled: true,
                    primary: logical.primary,
                    rotation: rotation_from_transform(logical.transform),
                    scale: logical.scale,
                    geometry: Geometry {
                        x: logical.x,
                        y: logical.y,
                    },
                    current_mode,
                    available_modes: modes,
                });
            }
        }
        out
    }

    pub fn to_apply_logicals(&self) -> Vec<ApplyLogical> {
        self.logical
            .iter()
            .map(|logical| ApplyLogical {
                x: logical.x,
                y: logical.y,
                scale: logical.scale,
                transform: logical.transform,
                primary: logical.primary,
                monitors: logical
                    .monitors
                    .iter()
                    .filter_map(|connector| {
                        self.monitors
                            .iter()
                            .find(|monitor| monitor.connector == *connector)
                            .map(|monitor| (monitor.connector.clone(), monitor.current_mode_id()))
                    })
                    .collect(),
            })
            .collect()
    }
}

fn non_empty(value: &str) -> Option<String> {
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

pub fn parse_get_current_state(json: &str) -> Result<GnomeState, String> {
    let root: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or("missing data")?;

    let serial = data
        .first()
        .and_then(Value::as_u64)
        .ok_or("missing serial")? as u32;
    let raw_monitors = data
        .get(1)
        .and_then(Value::as_array)
        .ok_or("missing monitors")?;
    let raw_logical = data
        .get(2)
        .and_then(Value::as_array)
        .ok_or("missing logical monitors")?;

    let mut monitors = Vec::new();
    for raw in raw_monitors {
        let array = raw.as_array().ok_or("monitor entry is not an array")?;
        let spec = array
            .first()
            .and_then(Value::as_array)
            .ok_or("missing monitor spec")?;

        let connector = string_at(spec, 0).ok_or("missing connector")?;
        let vendor = string_at(spec, 1).unwrap_or_default();
        let product = string_at(spec, 2).unwrap_or_default();
        let serial = string_at(spec, 3).unwrap_or_default();
        let modes = array
            .get(1)
            .and_then(Value::as_array)
            .map(|modes| modes.iter().filter_map(parse_mode).collect())
            .unwrap_or_default();

        monitors.push(GnomeMonitor {
            connector,
            vendor,
            product,
            serial,
            modes,
        });
    }

    let mut logical = Vec::new();
    for raw in raw_logical {
        let array = raw
            .as_array()
            .ok_or("logical monitor entry is not an array")?;
        let x = array.first().and_then(Value::as_i64).ok_or("missing x")? as i32;
        let y = array.get(1).and_then(Value::as_i64).ok_or("missing y")? as i32;
        let scale = array
            .get(2)
            .and_then(Value::as_f64)
            .ok_or("missing scale")? as f32;
        let transform = array
            .get(3)
            .and_then(Value::as_u64)
            .ok_or("missing transform")? as u32;
        let primary = array.get(4).and_then(Value::as_bool).unwrap_or(false);
        let monitors = array
            .get(5)
            .and_then(Value::as_array)
            .ok_or("missing logical monitors")?
            .iter()
            .filter_map(|entry| {
                entry
                    .as_array()
                    .and_then(|spec| spec.first())
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .collect();

        logical.push(GnomeLogical {
            x,
            y,
            scale,
            transform,
            primary,
            monitors,
        });
    }

    Ok(GnomeState {
        serial,
        monitors,
        logical,
    })
}

fn parse_mode(value: &Value) -> Option<GnomeMode> {
    let array = value.as_array()?;
    let id = array.first()?.as_str()?.to_string();
    let width = array.get(1)?.as_u64()? as u32;
    let height = array.get(2)?.as_u64()? as u32;
    let refresh = array.get(3)?.as_f64()? as f32;
    let current = array
        .get(6)
        .and_then(Value::as_object)
        .and_then(|properties| properties.get("is-current"))
        .map(variant_bool)
        .unwrap_or(false);

    Some(GnomeMode {
        id,
        mode: Mode::new(width, height, refresh),
        current,
    })
}

fn variant_bool(value: &Value) -> bool {
    value
        .as_bool()
        .or_else(|| value.get("data").and_then(Value::as_bool))
        .unwrap_or(false)
}

fn string_at(array: &[Value], index: usize) -> Option<String> {
    array.get(index)?.as_str().map(str::to_string)
}

pub fn rotation_from_transform(transform: u32) -> Rotation {
    match transform {
        1 | 5 => Rotation::R90,
        2 | 6 => Rotation::R180,
        3 | 7 => Rotation::R270,
        _ => Rotation::R0,
    }
}

/// 生成 `ApplyMonitorsConfig` 的逻辑监视器 GVariant 文本。
pub fn apply_gvariant(logicals: &[ApplyLogical]) -> String {
    let items: Vec<String> = logicals
        .iter()
        .map(|logical| {
            let monitors: Vec<String> = logical
                .monitors
                .iter()
                .map(|(connector, mode_id)| {
                    format!(
                        "('{}','{}',@a{{sv}} {{}})",
                        escape_gvariant_string(connector),
                        escape_gvariant_string(mode_id)
                    )
                })
                .collect();
            format!(
                "({},{},{},{},{},[{}],@a{{sv}} {{}})",
                logical.x,
                logical.y,
                logical.scale,
                logical.transform,
                logical.primary,
                monitors.join(",")
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

pub fn escape_gvariant_string(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\'', "\\'")
}

/// 解析 `gsettings get ... output` 的字符串数组:`['DEL', 'X', 'Y']`。
pub fn parse_gsettings_string_array(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = value.chars().peekable();

    while let Some(character) = chars.next() {
        if character != '\'' {
            continue;
        }
        let mut item = String::new();
        while let Some(character) = chars.next() {
            match character {
                '\\' => {
                    if let Some(next) = chars.next() {
                        item.push(next);
                    }
                }
                '\'' => break,
                _ => item.push(character),
            }
        }
        out.push(item);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATE: &str = r#"{"type":"(ua((ssss)a(siiddada{sv})a{sv})a(iiduba(ssss)a{sv})a{sv})","data":[7,[[["HDMI-1","DEL","DELL S2722QC","59PKLD3"],[["1920x1080@60.000",1920,1080,60.0,1.0,[1.0],{"is-current":{"type":"b","data":true},"is-preferred":{"type":"b","data":true}}],["1280x720@60.000",1280,720,60.0,1.0,[1.0],{}]],{}]],[[0,0,1.0,0,true,[["HDMI-1","DEL","DELL S2722QC","59PKLD3"]],{}]],{}]}"#;

    #[test]
    fn parses_current_state_into_displays() {
        let state = parse_get_current_state(STATE).expect("parse");
        assert_eq!(state.serial, 7);
        assert_eq!(state.monitors.len(), 1);
        assert_eq!(state.logical.len(), 1);

        let displays = state.to_displays();
        assert_eq!(displays.len(), 1);
        let display = &displays[0];
        assert_eq!(display.id.connector, "HDMI-1");
        assert_eq!(display.id.edid_vendor.as_deref(), Some("DEL"));
        assert_eq!(display.id.edid_product.as_deref(), Some("DELL S2722QC"));
        assert_eq!(display.id.edid_serial.as_deref(), Some("59PKLD3"));
        assert!(display.primary);
        assert_eq!(display.current_mode, Some(Mode::new(1920, 1080, 60.0)));
        assert_eq!(display.available_modes.len(), 2);
    }

    #[test]
    fn builds_apply_payload_with_mode_ids() {
        let state = parse_get_current_state(STATE).expect("parse");
        let logicals = state.to_apply_logicals();
        let payload = apply_gvariant(&logicals);
        assert!(payload.contains("('HDMI-1','1920x1080@60.000',@a{sv} {})"));
        assert!(payload.starts_with("[(0,0,1,"));
    }

    #[test]
    fn maps_transform_to_rotation() {
        assert_eq!(rotation_from_transform(0), Rotation::R0);
        assert_eq!(rotation_from_transform(1), Rotation::R90);
        assert_eq!(rotation_from_transform(2), Rotation::R180);
        assert_eq!(rotation_from_transform(3), Rotation::R270);
    }

    #[test]
    fn parses_gsettings_arrays() {
        assert_eq!(
            parse_gsettings_string_array("['DEL', 'DELL S2722QC', '59PKLD3']"),
            vec!["DEL", "DELL S2722QC", "59PKLD3"]
        );
        assert!(parse_gsettings_string_array("@as []").is_empty());
    }
}
