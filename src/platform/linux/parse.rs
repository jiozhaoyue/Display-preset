//! X11 命令输出的纯解析逻辑。
//!
//! 输入是 `xrandr --query` / `xinput list --long` 的文本,输出是平台无关的
//! `Display` / `TouchDevice`。所有函数可在 Windows 上单测,不需要 X 服务器。

use crate::core::model::{
    Display, DisplayId, Geometry, Mode, Rotation, TouchDevice, TouchDeviceId,
};

#[derive(Debug, Clone, PartialEq)]
struct XrandrOutput {
    name: String,
    primary: bool,
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    rotation: Rotation,
    modes: Vec<Mode>,
    current_refresh: Option<f32>,
}

impl XrandrOutput {
    fn into_display(self) -> Display {
        let mut modes = self.modes;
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

        let current = Mode::new(self.width, self.height, self.current_refresh.unwrap_or(0.0));

        Display {
            id: DisplayId {
                connector: self.name.clone(),
                edid_vendor: None,
                edid_product: Some(self.name.clone()),
                edid_serial: None,
                interface_path: None,
            },
            name: self.name,
            enabled: true,
            primary: self.primary,
            rotation: self.rotation,
            scale: 1.0,
            geometry: Geometry {
                x: self.x,
                y: self.y,
            },
            current_mode: Some(current),
            available_modes: modes,
        }
    }
}

/// 解析 `xrandr --query`。只返回已连接且有几何信息的输出。
pub fn parse_xrandr(text: &str) -> Vec<Display> {
    let mut out = Vec::new();
    let mut current: Option<XrandrOutput> = None;

    for line in text.lines() {
        if line.contains(" connected") || line.contains(" disconnected") {
            if let Some(done) = current.take() {
                out.push(done.into_display());
            }
            if let Some((name, primary, (width, height, x, y), rotation)) = parse_header(line) {
                current = Some(XrandrOutput {
                    name,
                    primary,
                    width,
                    height,
                    x,
                    y,
                    rotation,
                    modes: Vec::new(),
                    current_refresh: None,
                });
            }
            continue;
        }

        let Some(output) = current.as_mut() else {
            continue;
        };
        for (mode, is_current) in parse_mode_line(line) {
            if is_current && output.current_refresh.is_none() {
                output.current_refresh = Some(mode.refresh_hz);
            }
            output.modes.push(mode);
        }
    }

    if let Some(done) = current {
        out.push(done.into_display());
    }
    out
}

type GeometryInfo = (u32, u32, i32, i32);
type HeaderInfo = (String, bool, GeometryInfo, Rotation);

fn parse_header(line: &str) -> Option<HeaderInfo> {
    let index = line.find(" connected")?;
    let name = line[..index].trim();
    if name.is_empty() {
        return None;
    }

    let rest = &line[index + " connected".len()..];
    let primary = rest.split_whitespace().any(|token| token == "primary");
    let geometry = rest.split_whitespace().find_map(parse_geometry)?;
    let rotation = parse_rotation(rest);

    Some((name.to_string(), primary, geometry, rotation))
}

/// 解析 `1920x1080+0+0` / `1920x1080+-1920+0`。
fn parse_geometry(token: &str) -> Option<GeometryInfo> {
    let plus = token.find('+')?;
    let (size, rest) = token.split_at(plus);
    let (width, height) = size.split_once('x')?;
    let width = width.parse::<u32>().ok()?;
    let height = height.parse::<u32>().ok()?;

    let rest = rest.strip_prefix('+')?;
    let (x, rest) = parse_coordinate(rest)?;
    let rest = rest.strip_prefix('+')?;
    let (y, _) = parse_coordinate(rest)?;

    Some((width, height, x, y))
}

fn parse_coordinate(input: &str) -> Option<(i32, &str)> {
    if let Some(rest) = input.strip_prefix('-') {
        let end = rest.find('+').unwrap_or(rest.len());
        let value = -rest[..end].parse::<i32>().ok()?;
        Some((value, &rest[end..]))
    } else {
        let end = input.find('+').unwrap_or(input.len());
        let value = input[..end].parse::<i32>().ok()?;
        Some((value, &input[end..]))
    }
}

/// 当前旋转是括号内的第一个词(`(normal left inverted right ...)`)。
fn parse_rotation(rest: &str) -> Rotation {
    let Some(start) = rest.find('(') else {
        return Rotation::R0;
    };
    let Some(end) = rest[start + 1..].find(')') else {
        return Rotation::R0;
    };
    let inner = &rest[start + 1..start + 1 + end];

    match inner.split_whitespace().next() {
        Some("left") => Rotation::R90,
        Some("inverted") => Rotation::R180,
        Some("right") => Rotation::R270,
        _ => Rotation::R0,
    }
}

/// 返回该行的所有 (模式, 是否当前模式)。
fn parse_mode_line(line: &str) -> Vec<(Mode, bool)> {
    let trimmed = line.trim_start();
    if !trimmed.starts_with(|c: char| c.is_ascii_digit()) {
        return Vec::new();
    }

    let Some(space) = trimmed.find(|c: char| c.is_whitespace()) else {
        return Vec::new();
    };
    let Some((width, height)) = trimmed[..space].split_once('x') else {
        return Vec::new();
    };
    let (Ok(width), Ok(height)) = (width.parse::<u32>(), height.parse::<u32>()) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for token in trimmed[space..].split_whitespace() {
        if token.contains("MHz") {
            continue;
        }
        let number = numeric_prefix(token);
        if number.is_empty() {
            continue;
        }
        let Ok(hz) = number.parse::<f32>() else {
            continue;
        };
        if (10.0..=500.0).contains(&hz) {
            out.push((Mode::new(width, height, hz), token.contains('*')));
        }
    }
    out
}

fn numeric_prefix(token: &str) -> String {
    token
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect()
}

/// 解析 `xinput list --long`。只保留 slave 指针设备中的触控屏。
pub fn parse_xinput_long(text: &str) -> Vec<TouchDevice> {
    let mut out = Vec::new();
    let mut current: Option<(String, String, String, String)> = None;

    for line in text.lines() {
        if let Some((id, name)) = parse_device_header(line) {
            if let Some((id, name, vendor, product)) = current.take() {
                push_touch_device(&mut out, id, name, vendor, product);
            }
            current = Some((id, name, String::new(), String::new()));
            continue;
        }

        if let Some((vendor, product)) = parse_product_id(line) {
            if let Some(entry) = current.as_mut() {
                entry.2 = vendor;
                entry.3 = product;
            }
        }
    }

    if let Some((id, name, vendor, product)) = current {
        push_touch_device(&mut out, id, name, vendor, product);
    }
    out
}

fn parse_device_header(line: &str) -> Option<(String, String)> {
    let id_position = line.find("id=")?;
    let id: String = line[id_position + 3..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if id.is_empty() {
        return None;
    }

    // master 设备是虚拟聚合设备;只接受 slave。
    if line.contains("[master") || !line.contains("[slave") {
        return None;
    }

    let name = clean_device_name(&line[..id_position]);
    if name.is_empty() {
        return None;
    }

    Some((id, name))
}

fn clean_device_name(raw: &str) -> String {
    let after_tree = raw.rsplit('↳').next().unwrap_or(raw);
    after_tree.trim().trim_matches('⎜').trim().to_string()
}

fn parse_product_id(line: &str) -> Option<(String, String)> {
    let marker = "Device Product ID:";
    let position = line.find(marker)?;
    let rest = line[position + marker.len()..].trim();
    let (vendor, product) = rest.split_once(':')?;

    let clean = |value: &str| value.trim().trim_start_matches("0x").to_ascii_lowercase();
    Some((clean(vendor), clean(product)))
}

/// 判断设备名是否像绝对坐标触控屏。
///
/// 触摸板(TouchPad/Trackpad)与虚拟设备虽然也可能含 "touch",但不能参与
/// 显示器绑定,必须排除。
pub fn is_touchscreen_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("touch")
        && !lower.contains("touchpad")
        && !lower.contains("trackpad")
        && !lower.contains("virtual")
}

fn push_touch_device(
    out: &mut Vec<TouchDevice>,
    id: String,
    name: String,
    vendor: String,
    product: String,
) {
    if !is_touchscreen_name(&name) {
        return;
    }

    out.push(TouchDevice {
        id: TouchDeviceId {
            vendor_id: vendor,
            product_id: product,
            name,
            path: Some(format!("xinput:{id}")),
        },
        // X11 没有直接查询"设备映射到哪个输出"的属性;M7 可从
        // Coordinate Transformation Matrix 推导,这里保守返回 None。
        bound_display: None,
        pending_verify: false,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUERY: &str = "\
Screen 0: minimum 320 x 200, current 5760 x 2160, maximum 16384 x 16384
HDMI-1 connected primary 3840x2160+0+0 (normal left inverted right x axis y axis) 600mm x 340mm
   3840x2160     60.00*+  59.94
   2560x1440     59.95
   1920x1080     60.00    50.00
DP-1 connected 1920x1080+3840+0 (left inverted right x axis y axis) 480mm x 270mm
   1920x1080     60.00*+
";

    #[test]
    fn parses_outputs_geometry_rotation_and_modes() {
        let displays = parse_xrandr(QUERY);
        assert_eq!(displays.len(), 2);

        let first = &displays[0];
        assert_eq!(first.id.connector, "HDMI-1");
        assert!(first.primary);
        assert_eq!(first.geometry, Geometry { x: 0, y: 0 });
        assert_eq!(first.rotation, Rotation::R0);
        assert_eq!(
            first.current_mode,
            Some(Mode::new(3840, 2160, 60.0)),
            "当前模式应取自带 * 的刷新率"
        );
        assert!(first.available_modes.contains(&Mode::new(1920, 1080, 50.0)));

        let second = &displays[1];
        assert_eq!(second.id.connector, "DP-1");
        assert!(!second.primary);
        assert_eq!(second.geometry, Geometry { x: 3840, y: 0 });
        assert_eq!(second.rotation, Rotation::R90);
    }

    #[test]
    fn parses_negative_positions() {
        let text = "eDP-1 connected 1920x1080+-1920+0 (normal left inverted right x axis y axis)\n   1920x1080     60.00*+\n";
        let displays = parse_xrandr(text);
        assert_eq!(displays.len(), 1);
        assert_eq!(displays[0].geometry, Geometry { x: -1920, y: 0 });
    }

    #[test]
    fn disconnected_outputs_do_not_leak_modes() {
        let text = "\
HDMI-1 connected 1920x1080+0+0 (normal left inverted right x axis y axis)
   1920x1080     60.00*+
DP-1 disconnected (normal left inverted right x axis y axis)
   2560x1440     60.00
";
        let displays = parse_xrandr(text);
        assert_eq!(displays.len(), 1);
        assert_eq!(displays[0].id.connector, "HDMI-1");
        assert!(!displays[0]
            .available_modes
            .contains(&Mode::new(2560, 1440, 60.0)));
    }

    #[test]
    fn parses_touch_devices_and_product_ids() {
        let text = "\
⎡ Virtual core pointer                    \tid=2\t[master pointer  (3)]
⎜   ↳ Virtual core XTEST pointer          \tid=4\t[slave  pointer  (2)]
⎜   ↳ ELAN Touchscreen                    \tid=15\t[slave  pointer  (2)]
\tDevice Product ID:\t04f3:2d4a
⎜   ↳ SynPS/2 Synaptics TouchPad          \tid=12\t[slave  pointer  (2)]
";
        let devices = parse_xinput_long(text);
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].id.name, "ELAN Touchscreen");
        assert_eq!(devices[0].id.vendor_id, "04f3");
        assert_eq!(devices[0].id.product_id, "2d4a");
        assert_eq!(devices[0].id.path.as_deref(), Some("xinput:15"));
    }

    #[test]
    fn ignores_virtual_touch_devices() {
        let text = "\
⎜   ↳ Virtual Touchscreen                 \tid=20\t[slave  pointer  (2)]
\tDevice Product ID:\t0000:0000
";
        assert!(parse_xinput_long(text).is_empty());
    }
}
