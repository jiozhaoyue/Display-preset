//! KDE Wayland 命令输出的纯解析逻辑。
//!
//! - `kscreen-doctor -o`:显示器列表、模式、几何、缩放、旋转
//! - `busctl --user tree/get-property`:KWin InputDevice 对象与属性
//! - `/proc/bus/input/devices`:eventN ↔ VID/PID/名称
//!
//! 这些函数不依赖 D-Bus 或子进程,可在所有平台单测。

use std::collections::HashMap;

use crate::core::model::{Display, DisplayId, Geometry, Mode, Rotation};

#[derive(Debug, Clone, PartialEq)]
pub struct KscreenMode {
    pub id: u32,
    pub mode: Mode,
    pub current: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct KscreenOutput {
    pub name: String,
    pub enabled: bool,
    pub connected: bool,
    pub primary: bool,
    pub modes: Vec<KscreenMode>,
    pub geometry: Geometry,
    pub scale: f32,
    pub rotation: Rotation,
}

impl KscreenOutput {
    pub fn current_mode(&self) -> Mode {
        self.modes
            .iter()
            .find(|mode| mode.current)
            .or_else(|| self.modes.first())
            .map(|mode| mode.mode.clone())
            .unwrap_or_else(|| Mode::new(0, 0, 0.0))
    }

    pub fn into_display(self) -> Display {
        let mut modes: Vec<Mode> = self.modes.iter().map(|mode| mode.mode.clone()).collect();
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

        let current = self.current_mode();

        Display {
            id: DisplayId {
                connector: self.name.clone(),
                edid_vendor: None,
                edid_product: Some(self.name.clone()),
                edid_serial: None,
                interface_path: None,
            },
            name: self.name,
            enabled: self.enabled,
            primary: self.primary,
            rotation: self.rotation,
            scale: self.scale,
            geometry: self.geometry,
            current_mode: Some(current),
            available_modes: modes,
        }
    }
}

pub fn parse_kscreen_output(text: &str) -> Vec<KscreenOutput> {
    let mut out = Vec::new();
    let mut current: Option<KscreenOutput> = None;

    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("Output: ") {
            if let Some(done) = current.take() {
                out.push(done);
            }
            let name = rest
                .split_once(' ')
                .map(|(_, name)| name)
                .unwrap_or(rest)
                .trim()
                .to_string();
            current = Some(KscreenOutput {
                name,
                enabled: false,
                connected: false,
                primary: false,
                modes: Vec::new(),
                geometry: Geometry { x: 0, y: 0 },
                scale: 1.0,
                rotation: Rotation::R0,
            });
            continue;
        }

        let Some(output) = current.as_mut() else {
            continue;
        };
        let line = line.trim();

        match line {
            "enabled" => output.enabled = true,
            "disabled" => output.enabled = false,
            "connected" => output.connected = true,
            "disconnected" => output.connected = false,
            _ => {
                if let Some(rest) = line.strip_prefix("priority ") {
                    output.primary = rest.trim() == "1";
                } else if let Some(rest) = line.strip_prefix("Modes:") {
                    output.modes = parse_modes(rest);
                } else if let Some(rest) = line.strip_prefix("Geometry:") {
                    if let Some(geometry) = parse_geometry(rest.trim()) {
                        output.geometry = geometry;
                    }
                } else if let Some(rest) = line.strip_prefix("Scale:") {
                    if let Ok(scale) = rest.trim().parse::<f32>() {
                        output.scale = scale;
                    }
                } else if let Some(rest) = line.strip_prefix("Rotation:") {
                    output.rotation = parse_rotation(rest.trim());
                }
            }
        }
    }

    if let Some(done) = current {
        out.push(done);
    }
    out
}

fn parse_modes(rest: &str) -> Vec<KscreenMode> {
    let mut out = Vec::new();
    for token in rest.split_whitespace() {
        let Some((id, spec)) = token.split_once(':') else {
            continue;
        };
        let Ok(id) = id.parse::<u32>() else {
            continue;
        };
        let current = spec.contains('*');
        let spec = spec.trim_end_matches(['*', '!', '+']);
        let Some((size, refresh)) = spec.split_once('@') else {
            continue;
        };
        let Some((width, height)) = size.split_once('x') else {
            continue;
        };
        let (Ok(width), Ok(height)) = (width.parse::<u32>(), height.parse::<u32>()) else {
            continue;
        };
        let Ok(refresh) = refresh.parse::<f32>() else {
            continue;
        };
        out.push(KscreenMode {
            id,
            mode: Mode::new(width, height, refresh),
            current,
        });
    }
    out
}

/// `Geometry: 0,0 1920x1080` → 位置 `(0,0)`。
fn parse_geometry(rest: &str) -> Option<Geometry> {
    let position = rest.split_whitespace().next()?;
    let (x, y) = position.split_once(',')?;
    Some(Geometry {
        x: x.parse().ok()?,
        y: y.parse().ok()?,
    })
}

/// KScreen Rotation:none=1, left=2, inverted=4, right=8。
fn parse_rotation(value: &str) -> Rotation {
    match value {
        "1" | "normal" | "none" => Rotation::R0,
        "2" | "left" => Rotation::R90,
        "4" | "inverted" => Rotation::R180,
        "8" | "right" => Rotation::R270,
        _ => Rotation::R0,
    }
}

/// 从 `busctl --user tree org.kde.KWin` 提取 InputDevice 对象路径。
pub fn parse_kwin_paths(tree: &str) -> Vec<String> {
    let marker = "/org/kde/KWin/InputDevice/event";
    let mut paths: Vec<String> = tree
        .lines()
        .filter_map(|line| {
            let index = line.find(marker)?;
            let path = line[index..].split_whitespace().next()?;
            Some(path.to_string())
        })
        .collect();
    paths.sort();
    paths.dedup();
    paths
}

/// 解析 `busctl get-property ...` 的字符串输出:`s "HDMI-A-1"`。
pub fn parse_busctl_string(output: &str) -> Option<String> {
    let rest = output.trim().strip_prefix('s')?.trim();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcInputDevice {
    pub vendor: String,
    pub product: String,
    pub name: String,
}

/// 解析 `/proc/bus/input/devices`,返回 `eventN` → 设备信息。
pub fn parse_proc_input_devices(text: &str) -> HashMap<String, ProcInputDevice> {
    let mut out = HashMap::new();
    let mut vendor = String::new();
    let mut product = String::new();
    let mut name = String::new();

    for line in text.lines() {
        if line.starts_with("I:") {
            vendor.clear();
            product.clear();
            for token in line.split_whitespace() {
                if let Some(value) = token.strip_prefix("Vendor=") {
                    vendor = value.to_ascii_lowercase();
                } else if let Some(value) = token.strip_prefix("Product=") {
                    product = value.to_ascii_lowercase();
                }
            }
        } else if let Some(rest) = line.strip_prefix("N: Name=") {
            name = rest.trim().trim_matches('"').to_string();
        } else if let Some(rest) = line.strip_prefix("H: Handlers=") {
            if let Some(event) = rest
                .split_whitespace()
                .find(|handler| handler.starts_with("event"))
            {
                out.insert(
                    event.to_string(),
                    ProcInputDevice {
                        vendor: vendor.clone(),
                        product: product.clone(),
                        name: name.clone(),
                    },
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const KSCREEN: &str = "\
Output: 1 HDMI-A-1
\tenabled
\tconnected
\tpriority 1
\tModes: 1:1920x1080@60*! 2:1920x1080@50 3:1280x720@60
\tGeometry: 0,0 1920x1080
\tScale: 1
\tRotation: 1
Output: 2 DP-1
\tenabled
\tconnected
\tpriority 2
\tModes: 4:2560x1440@144*! 5:1920x1080@60
\tGeometry: 1920,0 2560x1440
\tScale: 1.5
\tRotation: 2
Output: 3 HDMI-A-2
\tdisabled
\tdisconnected
";

    #[test]
    fn parses_kscreen_outputs() {
        let outputs = parse_kscreen_output(KSCREEN);
        assert_eq!(outputs.len(), 3);

        let first = &outputs[0];
        assert_eq!(first.name, "HDMI-A-1");
        assert!(first.enabled && first.connected && first.primary);
        assert_eq!(first.current_mode(), Mode::new(1920, 1080, 60.0));
        assert_eq!(first.modes.len(), 3);
        assert_eq!(first.geometry, Geometry { x: 0, y: 0 });
        assert_eq!(first.rotation, Rotation::R0);

        let second = &outputs[1];
        assert_eq!(second.name, "DP-1");
        assert!(!second.primary);
        assert_eq!(second.current_mode(), Mode::new(2560, 1440, 144.0));
        assert_eq!(second.geometry, Geometry { x: 1920, y: 0 });
        assert!((second.scale - 1.5).abs() < f32::EPSILON);
        assert_eq!(second.rotation, Rotation::R90);
    }

    #[test]
    fn parses_kwin_object_paths() {
        let tree = "\
└─/org/kde/KWin
  ├─/org/kde/KWin/InputDevice
  │ ├─/org/kde/KWin/InputDevice/event0
  │ └─/org/kde/KWin/InputDevice/event15
  └─/org/kde/KWin/Screen
";
        let paths = parse_kwin_paths(tree);
        assert_eq!(
            paths,
            vec![
                "/org/kde/KWin/InputDevice/event0".to_string(),
                "/org/kde/KWin/InputDevice/event15".to_string(),
            ]
        );
    }

    #[test]
    fn parses_busctl_strings() {
        assert_eq!(
            parse_busctl_string("s \"ELAN Touchscreen\"\n"),
            Some("ELAN Touchscreen".to_string())
        );
        assert_eq!(parse_busctl_string("s \"\"\n"), Some(String::new()));
        assert_eq!(parse_busctl_string("u 1234\n"), None);
    }

    #[test]
    fn parses_proc_input_devices() {
        let text = "\
I: Bus=0018 Vendor=04f3 Product=2d4a Version=0100
N: Name=\"ELAN Touchscreen\"
H: Handlers=event15 mouse0

I: Bus=0011 Vendor=0002 Product=0001 Version=0000
N: Name=\"AT Keyboard\"
H: Handlers=sysrq kbd event3
";
        let devices = parse_proc_input_devices(text);
        let touch = devices.get("event15").expect("touch device");
        assert_eq!(touch.vendor, "04f3");
        assert_eq!(touch.product, "2d4a");
        assert_eq!(touch.name, "ELAN Touchscreen");
        assert!(devices.contains_key("event3"));
    }
}
