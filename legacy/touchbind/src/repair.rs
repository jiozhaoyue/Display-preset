//! 触控档案自动修复(R8):校验 触控(VID/PID)→显示器(EDID) 映射,失效则重放绑定。

use crate::platform::Platform;
use crate::state::{DisplayInfo, TouchInfo};
use crate::store::Settings;

#[derive(Debug, Default)]
pub struct RepairReport {
    pub actions: Vec<String>,
    pub failures: Vec<String>,
    pub changed: bool,
}

impl RepairReport {
    pub fn is_clean(&self) -> bool {
        self.actions.is_empty() && self.failures.is_empty()
    }
}

/// 按档案逐条校验并重放绑定。
/// 注意:只对"实际映射与档案不符"的设备动手;映射正确时绝不改注册表(避免副作用)。
pub fn auto_repair(
    platform: &dyn Platform,
    settings: &Settings,
    displays: &[DisplayInfo],
    touches: &[TouchInfo],
) -> RepairReport {
    let mut report = RepairReport::default();
    if !platform.supports_touch_binding() {
        return report;
    }
    for (vid_pid, target) in &settings.touch_prefs {
        // 目标显示器:先按 EDID 名称,再按接口路径片段
        let display = find_target_display(displays, target);
        let Some(display) = display else {
            report
                .failures
                .push(format!("档案目标显示器不在当前配置中: {target}"));
            continue;
        };
        let Some(touch) = touches.iter().find(|t| &t.vid_pid == vid_pid) else {
            report
                .failures
                .push(format!("档案触控设备不在线: {vid_pid}"));
            continue;
        };
        if touch.current_display.as_deref() == Some(display.gdi_name.as_str()) {
            continue; // 已是期望状态
        }
        // 注册表绑定已指向目标显示器 → 绝不重写值、绝不重启设备。
        // 运行时映射缺失(GetPointerDeviceRects 暂时不可用)多为设备重启中的瞬态;
        // 若在这里反复重绑,触控设备会被周期性断连重启。
        if touch
            .digimon_value
            .as_deref()
            .is_some_and(|v| crate::state::paths_equal(v, &display.iface_path))
        {
            report.failures.push(format!(
                "校验: {} 注册表已指向 {} 但运行时映射未就绪(等待设备恢复,不重写注册表)",
                if touch.product.is_empty() {
                    vid_pid.as_str()
                } else {
                    &touch.product
                },
                display.gdi_name
            ));
            continue;
        }
        // 动作文案用友好名(R2:自定义名 > EDID 名 > "显示器 N"),与 GUI/CLI 输出一致
        let name = crate::state::friendly_display_name(displays, settings, &display.gdi_name);
        report.actions.push(format!(
            "重绑 {} → {}({})",
            if touch.product.is_empty() {
                vid_pid.as_str()
            } else {
                &touch.product
            },
            name,
            display.gdi_name
        ));
        match platform.bind_touch(&touch.interface_path, &display.iface_path) {
            Ok(()) => report.changed = true,
            Err(e) => report
                .failures
                .push(format!("绑定 {} → {} 失败: {e}", vid_pid, name)),
        }
    }
    report
}

pub fn find_target_display<'a>(
    displays: &'a [DisplayInfo],
    target: &str,
) -> Option<&'a DisplayInfo> {
    let lower = target.to_ascii_lowercase();
    // 1) EDID 名称包含匹配
    for d in displays {
        if !d.edid_name.is_empty() && d.edid_name.to_ascii_lowercase().contains(&lower) {
            return Some(d);
        }
    }
    // 2) 显示器接口路径片段匹配(如旧档案遗留的 "DISPLAY#LTN0001"):
    //    先提取 EDID 型号段再匹配,避免 "display#" 这类通用前缀误配
    let model = crate::platform::common::edid_from_monitor_path(target);
    for d in displays {
        let iface_lower = d.iface_path.to_ascii_lowercase();
        if let Some(m) = &model {
            if iface_lower.contains(&m.to_ascii_lowercase()) {
                return Some(d);
            }
        } else if iface_lower.contains(&lower) {
            return Some(d);
        }
    }
    // 3) GDI 名精确匹配
    displays
        .iter()
        .find(|d| d.gdi_name.eq_ignore_ascii_case(target))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::mock::{mock_display, mock_touch, MockPlatform};

    const TV_IFACE: &str =
        r"\\?\DISPLAY#LTN0001#5&36cc228&3&UID769#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
    const PC_IFACE: &str =
        r"\\?\DISPLAY#GX217UR#5&1111&3&UID432#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
    const HID_NEW: &str =
        r"\\?\HID#VID_1D50&PID_8572#8&NEWINSTANCE&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    const HID_OLD: &str =
        r"\\?\HID#VID_1D50&PID_8572#8&OLDINSTANCE&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";

    fn settings_with_pref() -> Settings {
        let mut s = Settings::default();
        s.touch_prefs
            .insert("VID_1D50&PID_8572".into(), "LTM TV".into());
        s
    }

    fn displays() -> Vec<DisplayInfo> {
        vec![
            mock_display(r"\\.\DISPLAY1", PC_IFACE, "GX217UR", 3840, 2160, 0),
            mock_display(r"\\.\DISPLAY2", TV_IFACE, "LTM TV", 2160, 1080, 270),
        ]
    }

    /// 场景 1:换 USB 口/换实例 → 旧绑定失效 → 修复应重写注册表并重启设备。
    #[test]
    fn repair_rewrites_when_touch_instance_changed() {
        let p = MockPlatform::new()
            .with_displays_from(displays())
            .with_touch(mock_touch(HID_NEW, "VID_1D50&PID_8572", "touch"))
            .with_binding(HID_OLD, TV_IFACE);
        let displays = p.lock().displays.clone();
        let touches = p.list_touch().unwrap();
        let report = auto_repair(&p, &settings_with_pref(), &displays, &touches);
        assert!(report.changed, "应产生重写");
        assert_eq!(report.actions.len(), 1, "实际: {:?}", report.actions);
        assert!(report.actions[0].contains("重绑"));
        // 新实例路径的绑定已写入
        let binding = p.lock().bindings.get(HID_NEW).cloned();
        assert_eq!(binding.as_deref(), Some(TV_IFACE));
        // 设备重启恰好发生一次
        assert_eq!(p.lock().restart_count, 1);
        assert!(report.failures.is_empty(), "实际: {:?}", report.failures);
    }

    /// 场景 2:注册表已指向目标显示器但运行时映射未就绪 → 守卫跳过,
    /// 绝不重写注册表、绝不重启设备(否则触控设备会被周期性断连)。
    #[test]
    fn repair_guard_skips_when_registry_already_correct() {
        let p = MockPlatform::new()
            .with_displays_from(displays())
            .with_touch(mock_touch(HID_NEW, "VID_1D50&PID_8572", "touch"))
            .with_binding(HID_NEW, TV_IFACE);
        p.lock().runtime_lost.insert(HID_NEW.to_string());
        let displays = p.lock().displays.clone();
        let touches = p.list_touch().unwrap();
        let report = auto_repair(&p, &settings_with_pref(), &displays, &touches);
        assert!(!report.changed, "守卫场景不得改注册表");
        assert!(report.actions.is_empty(), "实际: {:?}", report.actions);
        assert_eq!(p.lock().restart_count, 0, "不得调用设备重启");
        assert_eq!(report.failures.len(), 1);
        assert!(
            report.failures[0].contains("不重写注册表"),
            "实际: {}",
            report.failures[0]
        );
    }

    /// 场景 3:错绑(绑定到别的显示器)→ 修复应重写为档案目标。
    #[test]
    fn repair_rewrites_wrong_binding() {
        let p = MockPlatform::new()
            .with_displays_from(displays())
            .with_touch(mock_touch(HID_NEW, "VID_1D50&PID_8572", "touch"))
            .with_binding(HID_NEW, PC_IFACE);
        // 确认初始为错绑状态
        let t = &p.list_touch().unwrap()[0];
        assert_eq!(t.current_display.as_deref(), Some(r"\\.\DISPLAY1"));
        let displays = p.lock().displays.clone();
        let touches = p.list_touch().unwrap();
        let report = auto_repair(&p, &settings_with_pref(), &displays, &touches);
        assert!(report.changed);
        assert_eq!(
            p.lock().bindings.get(HID_NEW).map(String::as_str),
            Some(TV_IFACE)
        );
        assert_eq!(p.lock().restart_count, 1);
        // 修复后映射指向 tv
        let t = &p.list_touch().unwrap()[0];
        assert_eq!(t.current_display.as_deref(), Some(r"\\.\DISPLAY2"));
    }

    /// 场景 4:档案设备不在线 / 目标显示器不在配置 → 仅告警,不崩溃、不动注册表。
    #[test]
    fn repair_warns_when_device_offline_or_target_missing() {
        // 设备离线
        let p = MockPlatform::new().with_displays_from(displays());
        let displays_now = p.lock().displays.clone();
        let touches_now = p.list_touch().unwrap();
        let report = auto_repair(&p, &settings_with_pref(), &displays_now, &touches_now);
        assert!(!report.changed);
        assert!(p.lock().restart_count == 0);
        assert_eq!(report.failures.len(), 1);
        assert!(
            report.failures[0].contains("不在线"),
            "实际: {}",
            report.failures[0]
        );

        // 目标显示器不存在
        let mut s = Settings::default();
        s.touch_prefs
            .insert("VID_1D50&PID_8572".into(), "GHOST".into());
        let p2 = MockPlatform::new()
            .with_displays_from(displays())
            .with_touch(mock_touch(HID_NEW, "VID_1D50&PID_8572", "touch"));
        let displays2 = p2.lock().displays.clone();
        let touches2 = p2.list_touch().unwrap();
        let report2 = auto_repair(&p2, &s, &displays2, &touches2);
        assert!(!report2.changed);
        assert_eq!(report2.failures.len(), 1);
        assert!(
            report2.failures[0].contains("不在当前配置中"),
            "实际: {}",
            report2.failures[0]
        );
    }

    /// 绑定正确(运行时映射也正常)→ 无任何动作。
    #[test]
    fn repair_is_noop_when_everything_correct() {
        let p = MockPlatform::new()
            .with_displays_from(displays())
            .with_touch(mock_touch(HID_NEW, "VID_1D50&PID_8572", "touch"))
            .with_binding(HID_NEW, TV_IFACE);
        let displays = p.lock().displays.clone();
        let touches = p.list_touch().unwrap();
        let report = auto_repair(&p, &settings_with_pref(), &displays, &touches);
        assert!(report.is_clean(), "实际: {:?}", report);
        assert_eq!(p.lock().restart_count, 0);
    }
}
