//! Sway / Hyprland 的 JSON 解析。纯逻辑,可在所有平台单测。

use std::collections::HashMap;

use serde_json::Value;

use crate::core::model::{
    Display, DisplayId, Geometry, Mode, Rotation, TouchDevice, TouchDeviceId,
};

use super::parse::is_touchscreen_name;

pub fn parse_sway_outputs(json: &str) -> Result<Vec<Display>, String> {
    let root: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
    let outputs = root.as_array().ok_or("sway outputs is not an array")?;
    let mut result = Vec::new();

    for output in outputs {
        if !output
            .get("active")
            .and_then(Value::as_bool)
            .unwrap_or(true)
        {
            continue;
        }
        let connector = output
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if connector.is_empty() {
            continue;
        }

        let make = output
            .get("make")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let model = output
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let serial = output
            .get("serial")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let primary = output
            .get("primary")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let scale = output.get("scale").and_then(Value::as_f64).unwrap_or(1.0) as f32;
        let transform = output
            .get("transform")
            .and_then(Value::as_str)
            .unwrap_or("normal");

        let rect = output.get("rect");
        let x = rect
            .and_then(|rect| rect.get("x"))
            .and_then(Value::as_i64)
            .unwrap_or(0) as i32;
        let y = rect
            .and_then(|rect| rect.get("y"))
            .and_then(Value::as_i64)
            .unwrap_or(0) as i32;
        let width = rect
            .and_then(|rect| rect.get("width"))
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32;
        let height = rect
            .and_then(|rect| rect.get("height"))
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32;

        let mut modes: Vec<Mode> = output
            .get("modes")
            .and_then(Value::as_array)
            .map(|modes| {
                modes
                    .iter()
                    .filter_map(|mode| {
                        let width = mode.get("width")?.as_u64()? as u32;
                        let height = mode.get("height")?.as_u64()? as u32;
                        let refresh = normalize_sway_refresh(mode.get("refresh"))?;
                        Some(Mode::new(width, height, refresh))
                    })
                    .collect()
            })
            .unwrap_or_default();

        let current = output
            .get("current_mode")
            .and_then(|mode| {
                let width = mode.get("width")?.as_u64()? as u32;
                let height = mode.get("height")?.as_u64()? as u32;
                let refresh = normalize_sway_refresh(mode.get("refresh")).unwrap_or(0.0);
                Some(Mode::new(width, height, refresh))
            })
            .or_else(|| {
                if width > 0 && height > 0 {
                    Some(Mode::new(width, height, 0.0))
                } else {
                    None
                }
            });

        if let Some(mode) = &current {
            if !modes.iter().any(|candidate| candidate == mode) {
                modes.push(mode.clone());
            }
        }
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

        result.push(Display {
            id: DisplayId {
                connector: connector.clone(),
                edid_vendor: non_empty(make),
                edid_product: non_empty(model),
                edid_serial: non_empty(serial),
                interface_path: None,
            },
            name: if model.is_empty() {
                connector
            } else {
                model.to_string()
            },
            enabled: true,
            primary,
            rotation: rotation_from_transform_name(transform),
            scale,
            geometry: Geometry { x, y },
            current_mode: current,
            available_modes: modes,
        });
    }

    Ok(result)
}

fn normalize_sway_refresh(value: Option<&Value>) -> Option<f32> {
    let raw = value?.as_f64()?;
    // Sway 的 refresh 可能是 mHz(60000)也可能是 Hz(60)。
    let hz = if raw > 1000.0 { raw / 1000.0 } else { raw };
    Some(hz as f32)
}

fn non_empty(value: &str) -> Option<String> {
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

pub fn rotation_from_transform_name(transform: &str) -> Rotation {
    match transform {
        "90" | "flipped-90" => Rotation::R90,
        "180" | "flipped-180" => Rotation::R180,
        "270" | "flipped-270" => Rotation::R270,
        _ => Rotation::R0,
    }
}

pub fn parse_sway_inputs(json: &str) -> Result<Vec<TouchDevice>, String> {
    let root: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
    let inputs = root.as_array().ok_or("sway inputs is not an array")?;
    let mut result = Vec::new();

    for input in inputs {
        let name = input
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let kind = input
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if kind != "touch" && !is_touchscreen_name(&name) {
            continue;
        }
        if !is_touchscreen_name(&name) {
            continue;
        }

        let identifier = input
            .get("identifier")
            .and_then(Value::as_str)
            .unwrap_or(name.as_str())
            .to_string();
        let vendor = input.get("vendor").and_then(Value::as_u64).unwrap_or(0);
        let product = input.get("product").and_then(Value::as_u64).unwrap_or(0);

        result.push(TouchDevice {
            id: TouchDeviceId {
                vendor_id: format!("{vendor:04x}"),
                product_id: format!("{product:04x}"),
                name,
                path: Some(format!("sway:{identifier}")),
            },
            bound_display: None,
            pending_verify: false,
        });
    }

    Ok(result)
}

pub fn parse_hyprland_monitors(json: &str) -> Result<Vec<Display>, String> {
    let root: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
    let monitors = root.as_array().ok_or("hyprland monitors is not an array")?;
    let mut result = Vec::new();

    for monitor in monitors {
        if monitor
            .get("disabled")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            continue;
        }

        let connector = monitor
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if connector.is_empty() {
            continue;
        }

        let description = monitor
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let (vendor, product, serial) = split_description(description);

        let width = monitor.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
        let height = monitor.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
        let refresh = monitor
            .get("refreshRate")
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as f32;
        let x = monitor.get("x").and_then(Value::as_i64).unwrap_or(0) as i32;
        let y = monitor.get("y").and_then(Value::as_i64).unwrap_or(0) as i32;
        let scale = monitor.get("scale").and_then(Value::as_f64).unwrap_or(1.0) as f32;
        let transform = monitor
            .get("transform")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32;
        let current = Mode::new(width, height, refresh);

        let mut modes: Vec<Mode> = monitor
            .get("availableModes")
            .and_then(Value::as_array)
            .map(|modes| modes.iter().filter_map(parse_hyprland_mode).collect())
            .unwrap_or_default();
        if !modes.iter().any(|mode| mode == &current) {
            modes.push(current.clone());
        }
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

        result.push(Display {
            id: DisplayId {
                connector: connector.clone(),
                edid_vendor: non_empty(&vendor),
                edid_product: non_empty(&product),
                edid_serial: non_empty(&serial),
                interface_path: None,
            },
            name: if product.is_empty() {
                connector
            } else {
                product
            },
            enabled: true,
            primary: false,
            rotation: rotation_from_transform_number(transform),
            scale,
            geometry: Geometry { x, y },
            current_mode: Some(current),
            available_modes: modes,
        });
    }

    Ok(result)
}

fn parse_hyprland_mode(value: &Value) -> Option<Mode> {
    let text = value.as_str()?;
    // "1920x1080@60.00Hz"
    let (size, refresh) = text.split_once('@')?;
    let (width, height) = size.split_once('x')?;
    let refresh = refresh.trim_end_matches("Hz").trim();
    Some(Mode::new(
        width.parse().ok()?,
        height.parse().ok()?,
        refresh.parse().ok()?,
    ))
}

fn rotation_from_transform_number(transform: u32) -> Rotation {
    match transform {
        1 | 5 => Rotation::R90,
        2 | 6 => Rotation::R180,
        3 | 7 => Rotation::R270,
        _ => Rotation::R0,
    }
}

fn split_description(description: &str) -> (String, String, String) {
    let parts: Vec<&str> = description.split_whitespace().collect();
    match parts.as_slice() {
        [] => (String::new(), String::new(), String::new()),
        [only] => (String::new(), (*only).to_string(), String::new()),
        [vendor, rest @ ..] => {
            let serial = rest.last().copied().unwrap_or_default().to_string();
            let product = rest[..rest.len().saturating_sub(1)].join(" ");
            ((*vendor).to_string(), product, serial)
        }
    }
}

pub fn parse_hyprland_devices(
    json: &str,
    proc_names: &HashMap<String, (String, String)>,
) -> Result<Vec<TouchDevice>, String> {
    let root: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
    let touch = root
        .get("touch")
        .and_then(Value::as_array)
        .ok_or("hyprland devices has no touch array")?;

    let mut result = Vec::new();
    for device in touch {
        let name = device
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if !is_touchscreen_name(&name) {
            continue;
        }
        let (vendor, product) = proc_names
            .get(&name)
            .cloned()
            .unwrap_or_else(|| (String::new(), String::new()));

        result.push(TouchDevice {
            id: TouchDeviceId {
                vendor_id: vendor,
                product_id: product,
                name: name.clone(),
                path: Some(format!("hyprland:{name}")),
            },
            bound_display: None,
            pending_verify: false,
        });
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SWAY_OUTPUTS: &str = r#"[
      {"name":"HDMI-A-1","make":"DEL","model":"DELL S2722QC","serial":"59PKLD3","active":true,"primary":true,
       "rect":{"x":0,"y":0,"width":1920,"height":1080},
       "current_mode":{"width":1920,"height":1080,"refresh":60000},
       "modes":[{"width":1920,"height":1080,"refresh":60000},{"width":1280,"height":720,"refresh":60000}],
       "transform":"normal","scale":1.0},
      {"name":"DP-1","make":"","model":"","serial":"","active":false,
       "rect":{"x":0,"y":0,"width":0,"height":0},"transform":"normal","scale":1.0}
    ]"#;

    const SWAY_INPUTS: &str = r#"[
      {"identifier":"1234:5678:ELAN Touchscreen","name":"ELAN Touchscreen","type":"touch","vendor":1234,"product":5678},
      {"identifier":"1:1:AT Keyboard","name":"AT Keyboard","type":"keyboard","vendor":1,"product":1}
    ]"#;

    const HYPR_MONITORS: &str = r#"[
      {"id":0,"name":"HDMI-A-1","description":"DEL DELL S2722QC 59PKLD3","width":1920,"height":1080,
       "refreshRate":60.0,"x":0,"y":0,"scale":1.0,"transform":0,"disabled":false,
       "availableModes":["1920x1080@60.00Hz","1280x720@60.00Hz"]},
      {"id":1,"name":"DP-1","description":"","width":0,"height":0,"refreshRate":0.0,
       "x":0,"y":0,"scale":1.0,"transform":0,"disabled":true,"availableModes":[]}
    ]"#;

    const HYPR_DEVICES: &str = r#"{"mice":[],"keyboards":[],"tablets":[],"touch":[{"name":"ELAN Touchscreen","address":"abc"}]}"#;

    #[test]
    fn parses_sway_outputs_and_refresh_units() {
        let displays = parse_sway_outputs(SWAY_OUTPUTS).expect("parse");
        assert_eq!(displays.len(), 1);
        let display = &displays[0];
        assert_eq!(display.id.connector, "HDMI-A-1");
        assert_eq!(display.current_mode, Some(Mode::new(1920, 1080, 60.0)));
        assert_eq!(display.available_modes.len(), 2);
        assert!(display.primary);
    }

    #[test]
    fn parses_sway_touch_inputs() {
        let devices = parse_sway_inputs(SWAY_INPUTS).expect("parse");
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].id.name, "ELAN Touchscreen");
        assert_eq!(devices[0].id.vendor_id, "04d2");
        assert_eq!(devices[0].id.product_id, "162e");
    }

    #[test]
    fn parses_hyprland_monitors() {
        let displays = parse_hyprland_monitors(HYPR_MONITORS).expect("parse");
        assert_eq!(displays.len(), 1);
        let display = &displays[0];
        assert_eq!(display.id.edid_vendor.as_deref(), Some("DEL"));
        assert_eq!(display.id.edid_product.as_deref(), Some("DELL S2722QC"));
        assert_eq!(display.id.edid_serial.as_deref(), Some("59PKLD3"));
        assert_eq!(display.available_modes.len(), 2);
    }

    #[test]
    fn parses_hyprland_touch_devices() {
        let mut proc_names = HashMap::new();
        proc_names.insert(
            "ELAN Touchscreen".to_string(),
            ("04f3".to_string(), "2d4a".to_string()),
        );
        let devices = parse_hyprland_devices(HYPR_DEVICES, &proc_names).expect("parse");
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].id.vendor_id, "04f3");
        assert_eq!(
            devices[0].id.path.as_deref(),
            Some("hyprland:ELAN Touchscreen")
        );
    }
}
