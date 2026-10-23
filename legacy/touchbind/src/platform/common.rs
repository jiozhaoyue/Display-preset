//! 平台无关纯逻辑:接口路径规范化/比较、EDID/VID-PID 提取、Digimon 值名格式化、
//! 方向几何换算。无 FFI、无 IO,可全平台单测(FFI 依据见 platform/windows.rs 模块注释)。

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
    let s = iface
        .trim_start_matches("\\\\?\\")
        .trim_start_matches("\\??\\");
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

/// 全局热键的 Win32 参数纯映射(design §4):修饰键字符串 → MOD_* 位标志、
/// 按键标签 → 虚拟键码。无 FFI、无 IO,可全平台单测;watcher(Windows)把
/// 位标志包成 `HOT_KEY_MODIFIERS` 后传给 RegisterHotKey。
pub mod hotkeys {
    /// MOD_ALT(Win32 SDK 值)
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))] // 仅 watcher(Windows)消费
    pub const MOD_ALT: u32 = 0x0001;
    /// MOD_CONTROL
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub const MOD_CONTROL: u32 = 0x0002;
    /// MOD_SHIFT
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub const MOD_SHIFT: u32 = 0x0004;
    /// MOD_WIN
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub const MOD_WIN: u32 = 0x0008;

    /// 方向键虚拟键码(VK_LEFT / VK_UP / VK_RIGHT / VK_DOWN)
    pub const VK_LEFT: u32 = 0x25;
    pub const VK_UP: u32 = 0x26;
    pub const VK_RIGHT: u32 = 0x27;
    pub const VK_DOWN: u32 = 0x28;

    /// 修饰键字符串("ctrl"/"alt"/"shift"/"win",大小写不敏感)→ MOD_* 位标志。
    /// 未知修饰键忽略(对旧/新配置间的差异向前兼容)。
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))] // 仅 watcher(Windows)消费
    pub fn modifier_flags(modifiers: &[String]) -> u32 {
        let mut flags = 0u32;
        for m in modifiers {
            match m.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => flags |= MOD_CONTROL,
                "alt" => flags |= MOD_ALT,
                "shift" => flags |= MOD_SHIFT,
                "win" | "windows" | "super" | "meta" => flags |= MOD_WIN,
                _ => {}
            }
        }
        flags
    }

    /// 按键标签 → Win32 虚拟键码。单字符按大写 ASCII(字母 A-Z / 数字 0-9 的
    /// VK 码即大写 ASCII 码);另支持方向键等命名键与 F1-F24。未知 → None。
    pub fn vk_from_label(label: &str) -> Option<u32> {
        let l = label.trim().to_ascii_lowercase();
        if l.chars().count() == 1 {
            let c = l.chars().next().unwrap().to_ascii_uppercase();
            if c.is_ascii_uppercase() || c.is_ascii_digit() {
                return Some(c as u32);
            }
            return None;
        }
        match l.as_str() {
            "left" => Some(VK_LEFT),
            "up" => Some(VK_UP),
            "right" => Some(VK_RIGHT),
            "down" => Some(VK_DOWN),
            "tab" => Some(0x09),
            "enter" | "return" => Some(0x0D),
            "escape" | "esc" => Some(0x1B),
            "space" => Some(0x20),
            "pageup" => Some(0x21),
            "pagedown" => Some(0x22),
            "end" => Some(0x23),
            "home" => Some(0x24),
            "insert" => Some(0x2D),
            "delete" => Some(0x2E),
            "backspace" => Some(0x08),
            // F1 = 0x70,依次递增(VK_F1..VK_F24)
            f if f.starts_with('f') => f[1..]
                .parse::<u32>()
                .ok()
                .filter(|n| (1..=24).contains(n))
                .map(|n| 0x70 + n - 1),
            _ => None,
        }
    }

    /// 虚拟键码 → 人读键名(热键表格展示用,[`vk_from_label`] 的逆):
    /// 方向键用箭头符号,字母/数字用大写字符,F 键与命名键同标签约定,
    /// 未认识的码以十六进制兜底(保证任何热键都有可读文本)。
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))] // 仅 GUI 热键表格消费
    pub fn label_from_vk(vk: u32) -> String {
        match vk {
            VK_LEFT => "←".to_string(),
            VK_UP => "↑".to_string(),
            VK_RIGHT => "→".to_string(),
            VK_DOWN => "↓".to_string(),
            0x08 => "Backspace".to_string(),
            0x09 => "Tab".to_string(),
            0x0D => "Enter".to_string(),
            0x1B => "Esc".to_string(),
            0x20 => "Space".to_string(),
            0x21 => "PageUp".to_string(),
            0x22 => "PageDown".to_string(),
            0x23 => "End".to_string(),
            0x24 => "Home".to_string(),
            0x2D => "Insert".to_string(),
            0x2E => "Delete".to_string(),
            // 字母 A-Z 与数字 0-9 的 VK 码即大写 ASCII 码
            0x30..=0x39 | 0x41..=0x5A => char::from_u32(vk).unwrap_or('?').to_string(),
            // VK_F1..VK_F24
            0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
            other => format!("0x{other:02X}"),
        }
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

    #[test]
    fn to_digimon_prefix_normalizes_or_adds() {
        assert_eq!(to_digimon_prefix("\\??\\A"), "\\\\?\\A");
        assert_eq!(to_digimon_prefix("\\\\?\\A"), "\\\\?\\A");
        assert_eq!(to_digimon_prefix("A"), "\\\\?\\A");
    }

    // ---------- 全局热键纯映射 ----------

    fn mods(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn hotkey_modifier_flags_map_and_ignore_unknown() {
        use hotkeys::*;
        assert_eq!(
            modifier_flags(&mods(&["ctrl", "alt"])),
            MOD_CONTROL | MOD_ALT
        );
        assert_eq!(modifier_flags(&mods(&["CTRL"])), MOD_CONTROL);
        assert_eq!(modifier_flags(&mods(&["Control"])), MOD_CONTROL);
        assert_eq!(
            modifier_flags(&mods(&["shift", "win"])),
            MOD_SHIFT | MOD_WIN
        );
        assert_eq!(modifier_flags(&mods(&[])), 0);
        // 未知修饰键忽略
        assert_eq!(modifier_flags(&mods(&["hyper"])), 0);
        assert_eq!(
            modifier_flags(&mods(&["ctrl", "hyper", "alt"])),
            MOD_CONTROL | MOD_ALT
        );
    }

    #[test]
    fn hotkey_vk_from_label_letters_digits_and_named() {
        use hotkeys::*;
        // 字母/数字 = 大写 ASCII 码
        assert_eq!(vk_from_label("r"), Some(0x52));
        assert_eq!(vk_from_label("T"), Some(0x54));
        assert_eq!(vk_from_label("5"), Some(0x35));
        assert_eq!(vk_from_label("f"), Some(0x46));
        // 方向键
        assert_eq!(vk_from_label("left"), Some(VK_LEFT));
        assert_eq!(vk_from_label("UP"), Some(VK_UP));
        assert_eq!(vk_from_label("Right"), Some(VK_RIGHT));
        assert_eq!(vk_from_label("down"), Some(VK_DOWN));
        // 命名键与功能键
        assert_eq!(vk_from_label("space"), Some(0x20));
        assert_eq!(vk_from_label("tab"), Some(0x09));
        assert_eq!(vk_from_label("esc"), Some(0x1B));
        assert_eq!(vk_from_label("f1"), Some(0x70));
        assert_eq!(vk_from_label("F5"), Some(0x74));
        assert_eq!(vk_from_label("f24"), Some(0x87));
        // 非法标签
        assert_eq!(vk_from_label(""), None);
        assert_eq!(vk_from_label("f25"), None);
        assert_eq!(vk_from_label("§"), None);
        assert_eq!(vk_from_label("nope"), None);
    }

    #[test]
    fn hotkey_label_from_vk_covers_all_bindable_keys() {
        use hotkeys::*;
        // 方向键用箭头符号(PRD R3 表述:Ctrl+Alt+←)
        assert_eq!(label_from_vk(VK_LEFT), "←");
        assert_eq!(label_from_vk(VK_UP), "↑");
        assert_eq!(label_from_vk(VK_RIGHT), "→");
        assert_eq!(label_from_vk(VK_DOWN), "↓");
        // 字母/数字大写
        assert_eq!(label_from_vk(0x52), "R");
        assert_eq!(label_from_vk(0x35), "5");
        // F 键
        assert_eq!(label_from_vk(0x70), "F1");
        assert_eq!(label_from_vk(0x74), "F5");
        assert_eq!(label_from_vk(0x87), "F24");
        // 命名键
        assert_eq!(label_from_vk(0x20), "Space");
        assert_eq!(label_from_vk(0x2E), "Delete");
        // 未认识码十六进制兜底
        assert_eq!(label_from_vk(0xB3), "0xB3");
        // 与 vk_from_label 互逆(所有可录入标签往返一致;箭头符号仅用于展示,
        // 不参与标签解析,故不在往返列表内)
        for label in [
            "r",
            "T",
            "5",
            "space",
            "tab",
            "enter",
            "esc",
            "pageup",
            "pagedown",
            "end",
            "home",
            "insert",
            "delete",
            "backspace",
            "f1",
            "f12",
            "f24",
        ] {
            let vk = vk_from_label(label).unwrap();
            assert_eq!(
                vk_from_label(&label_from_vk(vk)),
                Some(vk),
                "label: {label}"
            );
        }
    }
}
