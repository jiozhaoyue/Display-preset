//! 显示拓扑与触控设备轮询监视。
//!
//! 轮询间隔由 `Arc<AtomicU64>` 动态驱动，用户在设置页调整后无需重启即生效。

use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use crossbeam_channel::Sender;

use crate::core::model::{Display, TouchDevice};
use crate::platform::{Platform, PlatformEvent};

/// 默认轮询间隔（秒）。
pub const DEFAULT_POLL_SECS: u64 = 5;

/// 显示部分签名:连接名、启用状态、主屏标志、旋转角度、缩放、几何位置、当前模式。
fn display_signature(displays: &[Display]) -> String {
    let mut out = String::new();
    for display in displays {
        let mode = match &display.current_mode {
            Some(mode) => format!("{}x{}@{}", mode.width, mode.height, mode.refresh_hz),
            None => "-".to_string(),
        };
        let _ = writeln!(
            out,
            "display:{connector}|enabled={enabled}|primary={primary}|rotation={rotation}|scale={scale}|position={x},{y}|mode={mode}",
            connector = display.id.connector,
            enabled = display.enabled,
            primary = display.primary,
            rotation = display.rotation.degrees(),
            scale = display.scale,
            x = display.geometry.x,
            y = display.geometry.y,
        );
    }
    out
}

/// 触控部分签名:VID/PID、名称、设备路径、已绑定显示器的连接名。
fn touch_signature(touch: &[TouchDevice]) -> String {
    let mut out = String::new();
    for device in touch {
        let bound = match &device.bound_display {
            Some(display) => display.connector.as_str(),
            None => "-",
        };
        let _ = writeln!(
            out,
            "touch:{vendor}:{product}|name={name}|path={path}|bound={bound}|pending={pending}",
            vendor = device.id.vendor_id,
            product = device.id.product_id,
            name = device.id.name,
            path = device.id.path.as_deref().unwrap_or("-"),
            pending = device.pending_verify,
        );
    }
    out
}

/// 全量签名(显示 + 触控)。纯函数,便于单测比较轮询前后是否发生变化。
pub fn signature(displays: &[Display], touch: &[TouchDevice]) -> String {
    format!(
        "{}\n--touch--\n{}",
        display_signature(displays),
        touch_signature(touch)
    )
}

/// 启动轮询线程: 按 `poll_secs` 读取一次平台状态,变化时发送事件。
pub fn spawn(
    platform: Arc<dyn Platform>,
    tx: Sender<PlatformEvent>,
    poll_secs: Arc<AtomicU64>,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let mut last_displays: Option<String> = None;
        let mut last_touch: Option<String> = None;

        loop {
            let secs = poll_secs.load(Ordering::Relaxed).clamp(2, 60);
            for _ in 0..secs {
                std::thread::sleep(Duration::from_secs(1));
                let updated = poll_secs.load(Ordering::Relaxed).clamp(2, 60);
                if updated < secs {
                    break;
                }
            }

            let displays = match platform.list_displays() {
                Ok(displays) => displays,
                Err(error) => {
                    log::warn!("轮询显示器失败: {error}");
                    continue;
                }
            };
            let touch = match platform.list_touch() {
                Ok(touch) => touch,
                Err(error) => {
                    log::warn!("轮询触控设备失败: {error}");
                    continue;
                }
            };

            let displays_now = display_signature(&displays);
            let touch_now = touch_signature(&touch);

            if let Some(previous) = &last_displays {
                if *previous != displays_now && tx.send(PlatformEvent::TopologyChanged).is_err() {
                    return;
                }
            }
            if let Some(previous) = &last_touch {
                if *previous != touch_now && tx.send(PlatformEvent::TouchChanged).is_err() {
                    return;
                }
            }

            last_displays = Some(displays_now);
            last_touch = Some(touch_now);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::{DisplayId, Geometry, Mode, Rotation, TouchDeviceId};

    fn display(connector: &str) -> Display {
        Display {
            id: DisplayId::from_connector(connector),
            name: "测试显示器".into(),
            enabled: true,
            primary: true,
            rotation: Rotation::R0,
            scale: 1.0,
            geometry: Geometry { x: 0, y: 0 },
            current_mode: Some(Mode::new(1920, 1080, 60.0)),
            available_modes: Vec::new(),
        }
    }

    fn touch(vendor: &str, product: &str, bound: Option<&str>) -> TouchDevice {
        TouchDevice {
            id: TouchDeviceId {
                vendor_id: vendor.into(),
                product_id: product.into(),
                name: "触摸屏".into(),
                path: Some(format!("\\\\?\\HID#{vendor}#{product}")),
            },
            bound_display: bound.map(DisplayId::from_connector),
            pending_verify: false,
        }
    }

    #[test]
    fn signature_is_stable_for_identical_input() {
        let displays = vec![display("\\\\.\\DISPLAY1")];
        let touch = vec![touch("04f3", "2d4a", Some("\\\\.\\DISPLAY1"))];

        assert_eq!(
            signature(&displays, &touch),
            signature(&displays.clone(), &touch.clone())
        );
    }

    #[test]
    fn signature_changes_on_rotation() {
        let mut displays = vec![display("\\\\.\\DISPLAY1")];
        let before = signature(&displays, &[]);
        displays[0].rotation = Rotation::R90;
        assert_ne!(before, signature(&displays, &[]));
    }

    #[test]
    fn signature_changes_on_geometry() {
        let mut displays = vec![display("\\\\.\\DISPLAY1")];
        let before = signature(&displays, &[]);
        displays[0].geometry = Geometry { x: 1920, y: 0 };
        assert_ne!(before, signature(&displays, &[]));
    }

    #[test]
    fn signature_changes_on_bound_display() {
        let first = vec![touch("04f3", "2d4a", Some("\\\\.\\DISPLAY1"))];
        let second = vec![touch("04f3", "2d4a", Some("\\\\.\\DISPLAY2"))];
        assert_ne!(signature(&[], &first), signature(&[], &second));
    }

    #[test]
    fn signature_changes_on_mode_and_primary() {
        let mut displays = vec![display("\\\\.\\DISPLAY1")];
        let before = signature(&displays, &[]);
        displays[0].current_mode = Some(Mode::new(3840, 2160, 100.0));
        assert_ne!(before, signature(&displays, &[]));

        let before = signature(&displays, &[]);
        displays[0].primary = false;
        assert_ne!(before, signature(&displays, &[]));
    }
}
