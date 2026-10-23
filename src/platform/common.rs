//! 平台无关纯逻辑:接口路径规范化/比较、EDID/VID-PID 提取、Digimon 值名格式化、
//! 方向几何换算。无 FFI、无 IO,可全平台单测。
//!
//! 本模块从 `legacy/touchbind/src/platform/common.rs` 原样移植,语义保持不变;
//! 设备接口路径前缀的实机依据见 [`normalize_iface_path`] 注释。

/// Digimon 绑定值的统一前缀(`20-` + 触控 HID 接口路径)。
/// 以下 Digimon/路径工具函数仅被 cfg(windows) 平台后端引用,并供全平台单测。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const DIGIMON_PREFIX: &str = "20-";

/// 把接口路径的 `\??\`(NT 内核形式)前缀统一成 Win32 规范形式 `\\?\`,
/// 并转小写。仅用于比较/拼接;依据实机 reg query:Digimon 现值均为 `\\?\` 格式,
/// 写入统一 `\\?\` 可避免产生重复绑定值;读取时两种前缀等价。
pub fn normalize_iface_path(s: &str) -> String {
    let s = if let Some(rest) = s.strip_prefix("\\??\\") {
        format!("\\\\?\\{rest}")
    } else {
        s.to_string()
    };
    s.to_ascii_lowercase()
}

/// 接口路径宽松比较(统一 `\\?\` / `\??\`,忽略大小写)。
pub fn paths_equal(a: &str, b: &str) -> bool {
    normalize_iface_path(a) == normalize_iface_path(b)
}

/// 把 `\??\` / `\\?\` 前缀统一成 `\\?\`;无前缀时补上。
/// 用于生成 Digimon 值名/值数据(multidigimon 实际写法)。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn to_digimon_prefix(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("\\??\\") {
        format!("\\\\?\\{}", rest)
    } else if path.starts_with("\\\\?\\") {
        path.to_string()
    } else {
        format!("\\\\?\\{}", path)
    }
}

/// 从接口路径(去掉 `\\?\` / `\??\` 前缀与 `#{guid}` 后缀)提取设备实例 ID。
/// 例:`\\?\HID#VID_1D50&PID_8572#8&10381e67&0&0000#{4d1e...}`
/// → `HID\VID_1D50&PID_8572\8&10381e67&0&0000`(pnputil /restart-device 用)。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn interface_path_to_instance_id(iface: &str) -> String {
    let s = iface.trim_start_matches("\\\\?\\");
    let s = s.trim_start_matches("\\??\\");
    let body = match s.find("#{") {
        Some(pos) => &s[..pos],
        None => s,
    };
    body.replace('#', "\\")
}

/// 从任意包含 `HID#VID_xxxx&PID_xxxx#` 的字符串提取 VID/PID 段(大写)。
/// 例:`\\?\HID#VID_1D50&PID_8572#8&...#{...}` → `VID_1D50&PID_8572`
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn vidpid_from_hid_path(s: &str) -> Option<String> {
    let lower = s.to_ascii_lowercase();
    let hid = lower.find("hid#")? + 4;
    let rest = &lower[hid..];
    let end = rest.find('#')?;
    let seg = &rest[..end];
    if seg.contains("vid_") && seg.contains("pid_") {
        Some(seg.to_ascii_uppercase())
    } else {
        None
    }
}

/// 从显示器接口路径提取 EDID 型号段。
/// 例:`\\?\DISPLAY#LTN0001#5&36cc228&3&UID769#{e6f0...}` → `LTN0001`
pub fn edid_from_monitor_path(path: &str) -> Option<String> {
    let lower = path.to_ascii_lowercase();
    let pos = lower.find("display#")? + "display#".len();
    let rest = &path[pos..];
    let end = rest.find('#')?;
    let model = &rest[..end];
    if model.is_empty() {
        None
    } else {
        Some(model.to_string())
    }
}

/// Digimon 绑定值名:`20-` + 规范 `\\?\` 形式的触控 HID 接口路径。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn digimon_value_name(hid_iface: &str) -> String {
    format!("{DIGIMON_PREFIX}{}", to_digimon_prefix(hid_iface))
}

/// 值名是否形如 Digimon 绑定值(`20-` 前缀)。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn is_digimon_value_name(name: &str) -> bool {
    name.starts_with(DIGIMON_PREFIX)
}

/// 方向几何:面板物理朝向(0° 时的横/竖)在给定旋转角下的有效方向。
/// 90°/270° 旋转会交换横竖;0°/180° 保持。
pub fn effective_landscape(native_landscape: bool, rot: u32) -> bool {
    match rot {
        90 | 270 => !native_landscape,
        _ => native_landscape,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR_PATH: &str =
        "\\\\?\\DISPLAY#LTN0001#5&36cc228&3&UID769#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
    const MONITOR_PATH_NT: &str =
        "\\??\\DISPLAY#LTN0001#5&36cc228&3&UID769#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
    const HID_PATH: &str =
        "\\\\?\\HID#VID_1D50&PID_8572#8&10381e67&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";

    #[test]
    fn paths_equal_unifies_prefix_and_case() {
        assert!(paths_equal(MONITOR_PATH, MONITOR_PATH_NT));
        assert!(paths_equal(
            MONITOR_PATH,
            &MONITOR_PATH.to_ascii_lowercase()
        ));
        assert!(!paths_equal(
            MONITOR_PATH,
            MONITOR_PATH.replace("LTN0001", "AAA0001").as_str()
        ));
        // 无前缀路径也可比较(不等价于带前缀)
        assert!(!paths_equal("HID#VID_1D50", HID_PATH));
    }

    #[test]
    fn normalize_iface_path_unifies_prefix() {
        assert_eq!(
            normalize_iface_path(MONITOR_PATH_NT),
            MONITOR_PATH.to_ascii_lowercase()
        );
        assert_eq!(normalize_iface_path("\\\\?\\ABC"), "\\\\?\\abc");
    }

    #[test]
    fn to_digimon_prefix_normalizes_or_adds() {
        assert_eq!(to_digimon_prefix("\\??\\A"), "\\\\?\\A");
        assert_eq!(to_digimon_prefix("\\\\?\\A"), "\\\\?\\A");
        assert_eq!(to_digimon_prefix("A"), "\\\\?\\A");
    }

    #[test]
    fn edid_from_monitor_path_parses_model() {
        assert_eq!(
            edid_from_monitor_path(MONITOR_PATH),
            Some("LTN0001".to_string())
        );
        assert_eq!(
            edid_from_monitor_path(MONITOR_PATH_NT),
            Some("LTN0001".to_string())
        );
        assert_eq!(edid_from_monitor_path("\\\\.\\DISPLAY2"), None);
        assert_eq!(edid_from_monitor_path("DISPLAY#"), None);
    }

    #[test]
    fn vidpid_from_hid_path_parses_segment() {
        assert_eq!(
            vidpid_from_hid_path(HID_PATH),
            Some("VID_1D50&PID_8572".to_string())
        );
        assert_eq!(
            vidpid_from_hid_path(HID_PATH.to_ascii_lowercase().as_str()),
            Some("VID_1D50&PID_8572".to_string())
        );
        assert_eq!(vidpid_from_hid_path("\\\\?\\HID#VID_1D50#x#{g}"), None);
        assert_eq!(vidpid_from_hid_path("no device here"), None);
    }

    #[test]
    fn interface_path_to_instance_id_strips_prefix_and_guid() {
        assert_eq!(
            interface_path_to_instance_id(HID_PATH),
            "HID\\VID_1D50&PID_8572\\8&10381e67&0&0000"
        );
        assert_eq!(
            interface_path_to_instance_id(&format!("\\??\\{}", &HID_PATH[4..])),
            "HID\\VID_1D50&PID_8572\\8&10381e67&0&0000"
        );
    }

    #[test]
    fn digimon_value_name_uses_canonical_prefix() {
        let name = digimon_value_name(HID_PATH);
        assert!(name.starts_with("20-\\\\?\\HID#VID_1D50&PID_8572#"));
        // NT 前缀形式也应生成相同的规范值名
        let nt = format!("\\??\\{}", &HID_PATH[4..]);
        assert_eq!(name, digimon_value_name(&nt));
        assert!(is_digimon_value_name(&name));
        assert!(!is_digimon_value_name("SomeOtherValue"));
    }

    #[test]
    fn effective_landscape_swaps_only_for_quarter_turns() {
        // 原生横屏面板
        assert!(effective_landscape(true, 0));
        assert!(effective_landscape(true, 180));
        assert!(!effective_landscape(true, 90));
        assert!(!effective_landscape(true, 270));
        // 原生竖屏面板(如 1080x2160 的 tv)在 90/270 后是横向
        assert!(!effective_landscape(false, 0));
        assert!(effective_landscape(false, 270));
    }
}
