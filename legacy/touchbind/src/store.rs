//! 配置持久化(config.json,写入前轮换 .bak 备份、损坏时自动回退)
//! + 版本化导出/导入(touchbind-export-v1.json)+ 场景档案(Profiles)。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::logging;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// 触控屏匹配关键字(EDID 名称,不区分大小写),如 "ltm tv"
    pub tv_match: String,
    /// 触控档案自动修复
    pub auto_repair: bool,
    /// 方向记忆自动恢复
    pub auto_orientation: bool,
    /// 启动时隐藏主窗口(仅托盘)
    pub start_hidden: bool,
    /// 全局热键总开关(v0.1 遗留):已由 hotkeys 表逐项 enabled 取代,
    /// 字段仅为旧配置兼容保留,运行时不再读取
    pub hotkey_enabled: bool,
    /// 方向绑定:edid_name -> 方向(0/90/180/270)
    pub orientation_prefs: BTreeMap<String, u32>,
    /// 触控档案:vid_pid -> 目标显示器(edid_name 或显示器接口路径片段)
    pub touch_prefs: BTreeMap<String, String>,
    /// 场景档案:名称 -> 该场景下的方向记忆 + 触控档案
    pub profiles: BTreeMap<String, Profile>,
    /// 显示器自定义名:key = 显示器存储键(EDID 名,无 EDID 时为接口路径,
    /// 见 state.rs `DisplayInfo::name_key`);空串/空白视为未设置
    pub display_names: BTreeMap<String, String>,
    /// 全局热键表(空表由 normalize() 填默认;逐项 enabled 取代旧 hotkey_enabled)
    pub hotkeys: Vec<HotkeyBinding>,
    /// 主窗口始终置顶
    pub always_on_top: bool,
}

/// 全局热键动作(PRD R3;serde 小写命名,序列化形态即配置文件契约)。
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyAction {
    /// 触控屏旋转 +90°(保留 v0.1 的相对步进语义)
    RotateTouch90,
    /// 触控屏左转 90°
    RotateTouchLeft,
    /// 触控屏右转 90°
    RotateTouchRight,
    /// 触控屏转到 0°
    RotateTouch0,
    /// 触控屏转到 180°
    RotateTouch180,
    /// 主窗口置顶开关
    ToggleAlwaysOnTop,
    /// 识别显示器
    Identify,
    /// 一键校验修复
    Repair,
    /// 循环应用场景档案
    CycleProfile,
}

/// 单条全局热键绑定(PRD R3)。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct HotkeyBinding {
    pub action: HotkeyAction,
    /// 修饰键:"ctrl"|"alt"|"shift"|"win"(映射见 platform::common::hotkeys)
    pub modifiers: Vec<String>,
    /// Win32 虚拟键码(方向键 0x25-0x28;字母用大写 ASCII 码)
    pub vk: u32,
    /// 是否启用
    pub enabled: bool,
}

/// PRD R3 默认热键表(Ctrl+Alt + 字母 / 方向键)。
pub fn default_hotkeys() -> Vec<HotkeyBinding> {
    use crate::platform::common::hotkeys::vk_from_label;
    fn binding(action: HotkeyAction, key: &str) -> HotkeyBinding {
        HotkeyBinding {
            action,
            modifiers: ["ctrl", "alt"].iter().map(|s| s.to_string()).collect(),
            vk: vk_from_label(key).expect("默认热键键名必须是合法标签"),
            enabled: true,
        }
    }
    vec![
        binding(HotkeyAction::RotateTouch90, "r"),
        binding(HotkeyAction::RotateTouchLeft, "left"),
        binding(HotkeyAction::RotateTouchRight, "right"),
        binding(HotkeyAction::RotateTouch0, "up"),
        binding(HotkeyAction::RotateTouch180, "down"),
        binding(HotkeyAction::ToggleAlwaysOnTop, "t"),
        binding(HotkeyAction::Identify, "i"),
        binding(HotkeyAction::Repair, "f"),
        binding(HotkeyAction::CycleProfile, "p"),
    ]
}

/// 命名场景:方向记忆 + 触控档案的快照。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub orientation_prefs: BTreeMap<String, u32>,
    pub touch_prefs: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            tv_match: "ltm tv".to_string(),
            auto_repair: true,
            auto_orientation: true,
            start_hidden: false,
            hotkey_enabled: true,
            orientation_prefs: BTreeMap::new(),
            touch_prefs: BTreeMap::new(),
            profiles: BTreeMap::new(),
            display_names: BTreeMap::new(),
            hotkeys: Vec::new(),
            always_on_top: false,
        }
    }
}

/// 导出文件格式(touchbind-export-v1):version=1 且 app=touchbind 才接受导入。
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ExportFile {
    pub version: u32,
    pub app: String,
    pub exported_at: String,
    pub settings: Settings,
}

pub const EXPORT_VERSION: u32 = 1;
pub const EXPORT_APP: &str = "touchbind";
pub const EXPORT_FILENAME: &str = "touchbind-export-v1.json";

// ---------- 路径 ----------

pub fn config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("touchbind")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

pub fn bak_path() -> PathBuf {
    config_dir().join("config.json.bak")
}

// ---------- 读写(路径注入的纯函数) ----------

/// 归一化:空 tv_match 回退默认值;热键表为空时填默认表(兼容 v0.1 配置)。
pub fn normalize(mut settings: Settings) -> Settings {
    if settings.tv_match.trim().is_empty() {
        settings.tv_match = "ltm tv".to_string();
    }
    if settings.hotkeys.is_empty() {
        settings.hotkeys = default_hotkeys();
    }
    settings
}

/// 从指定路径读取 Settings。文件不存在 → Err;JSON 损坏 → Err。
pub fn load_from(path: &Path) -> Result<Settings, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("读取失败 {}: {e}", path.display()))?;
    let s: Settings = serde_json::from_str(&text).map_err(|e| format!("配置解析失败: {e}"))?;
    Ok(normalize(s))
}

/// 从指定路径写入 Settings(不轮换备份)。
pub fn save_to(path: &Path, settings: &Settings) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let text =
        serde_json::to_string_pretty(settings).map_err(|e| format!("序列化配置失败: {e}"))?;
    fs::write(path, text).map_err(|e| format!("写入失败 {}: {e}", path.display()))
}

/// 读应用配置:主文件损坏时自动回退 config.json.bak(路径注入版见 [`load_with_fallback`])。
pub fn load() -> Settings {
    // 主/备都不可用 → 默认值(首次运行或全新安装)
    load_with_fallback(&config_path(), &bak_path()).unwrap_or_default()
}

/// 主文件损坏时回退备份文件的完整策略(路径注入,可单测):
/// 主文件可读 → 直接用;主文件损坏 → 尝试 .bak;两者都不可用 → Err(由调用方回退默认值)。
pub fn load_with_fallback(main: &Path, bak: &Path) -> Result<Settings, String> {
    match load_from(main) {
        Ok(s) => Ok(s),
        Err(e) => {
            if main.exists() {
                logging::warn(&format!("配置加载失败({e}),尝试 .bak 备份"));
            }
            match load_from(bak) {
                Ok(s) => {
                    logging::info("已从 config.json.bak 恢复配置");
                    Ok(s)
                }
                Err(_) => Err(e),
            }
        }
    }
}

/// 保存应用配置:写之前把现有 config.json 轮换为 config.json.bak(路径注入版见 [`save_with_rotation`])。
pub fn save(settings: &Settings) {
    if let Err(e) = save_with_rotation(&config_path(), &bak_path(), settings) {
        logging::error(&format!("保存配置失败: {e}"));
    }
}

/// 带轮换的保存策略(路径注入,可单测):先把现有主文件 rename 成 .bak(原文件内容保留在
/// 备份里,即使随后写入失败也不会损坏原数据),再写主文件。
pub fn save_with_rotation(main: &Path, bak: &Path, settings: &Settings) -> Result<(), String> {
    if main.exists() {
        // Windows 上 rename 不能覆盖已存在目标,先移除旧 .bak
        let _ = fs::remove_file(bak);
        if let Err(e) = fs::rename(main, bak) {
            logging::warn(&format!("轮换配置备份失败: {e}"));
        }
    }
    save_to(main, settings)
}

// ---------- 导出 / 导入 ----------

/// 把 Settings 导出为版本化 JSON 文件。
pub fn export_to(path: &Path, settings: &Settings) -> Result<(), String> {
    let file = ExportFile {
        version: EXPORT_VERSION,
        app: EXPORT_APP.to_string(),
        exported_at: chrono::Local::now().to_rfc3339(),
        settings: settings.clone(),
    };
    let text = serde_json::to_string_pretty(&file).map_err(|e| format!("序列化导出失败: {e}"))?;
    fs::write(path, text).map_err(|e| format!("写入失败 {}: {e}", path.display()))
}

/// 从导出文件导入 Settings(整体替换语义:迁移到新机器 = 一条命令/一次点击)。
/// 校验 version==1 与 app 字段,其余格式拒绝。
pub fn import_from(path: &Path) -> Result<Settings, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("读取失败 {}: {e}", path.display()))?;
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("JSON 解析失败: {e}"))?;
    let version = value
        .get("version")
        .and_then(|v| v.as_u64())
        .ok_or("缺少 version 字段,不是 TouchBind 导出文件")?;
    if version != EXPORT_VERSION as u64 {
        return Err(format!(
            "不支持的导出版本: {version}(当前支持 {EXPORT_VERSION})"
        ));
    }
    let app = value
        .get("app")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    if !app.eq_ignore_ascii_case(EXPORT_APP) {
        return Err(format!("非 TouchBind 导出文件(app = \"{app}\")"));
    }
    let file: ExportFile =
        serde_json::from_value(value).map_err(|e| format!("导出文件内容无效: {e}"))?;
    Ok(normalize(file.settings))
}

// ---------- 场景档案(Profiles)----------

/// 把当前方向记忆 + 触控档案保存为命名场景(同名覆盖)。
pub fn save_profile(settings: &mut Settings, name: &str) {
    settings.profiles.insert(
        name.to_string(),
        Profile {
            orientation_prefs: settings.orientation_prefs.clone(),
            touch_prefs: settings.touch_prefs.clone(),
        },
    );
}

/// 应用场景:把场景内容拷回顶层 prefs;场景不存在返回 false。
pub fn apply_profile(settings: &mut Settings, name: &str) -> bool {
    match settings.profiles.get(name) {
        Some(p) => {
            settings.orientation_prefs = p.orientation_prefs.clone();
            settings.touch_prefs = p.touch_prefs.clone();
            true
        }
        None => false,
    }
}

/// 删除场景;场景不存在返回 false。
pub fn delete_profile(settings: &mut Settings, name: &str) -> bool {
    settings.profiles.remove(name).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("touchbind-test-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_settings() -> Settings {
        let mut s = Settings {
            tv_match: "ltm tv".into(),
            ..Default::default()
        };
        s.orientation_prefs.insert("LTM TV".into(), 270);
        s.touch_prefs
            .insert("VID_1D50&PID_8572".into(), "ltm tv".into());
        save_profile(&mut s, "tv竖屏");
        // 归一化(填默认热键表),保证 save → load 往返相等
        normalize(s)
    }

    #[test]
    fn roundtrip_save_load_preserves_settings() {
        let dir = tmp_dir("roundtrip");
        let path = dir.join("config.json");
        let s = sample_settings();
        save_to(&path, &s).unwrap();
        let loaded = load_from(&path).unwrap();
        assert_eq!(loaded, s);
    }

    #[test]
    fn load_falls_back_to_bak_when_main_corrupt() {
        let dir = tmp_dir("bak");
        let main = dir.join("config.json");
        let bak = dir.join("config.json.bak");
        let s = sample_settings();
        save_to(&bak, &s).unwrap();
        fs::write(&main, "{ this is not json !!!").unwrap();
        // 主文件损坏 + 备份可用 → 走 load_with_fallback 恢复备份内容
        let restored = load_with_fallback(&main, &bak).unwrap();
        assert_eq!(restored, s);
        // 主文件损坏 + 备份也不可用 → Err(调用方回退默认值)
        let missing_bak = dir.join("no-such-bak.json");
        assert!(load_with_fallback(&main, &missing_bak).is_err());
        // 主文件正常时忽略备份(即便备份内容不同)
        let s2 = Settings {
            tv_match: "other".into(),
            ..Default::default()
        };
        save_to(&main, &s2).unwrap();
        assert_eq!(load_with_fallback(&main, &bak).unwrap().tv_match, "other");
    }

    #[test]
    fn save_rotates_config_to_bak() {
        let dir = tmp_dir("rotate");
        let main = dir.join("config.json");
        let bak = dir.join("config.json.bak");
        let s1 = Settings {
            tv_match: "first".into(),
            ..Default::default()
        };
        save_to(&main, &s1).unwrap();
        // 真实轮换路径:旧主文件进 .bak,新内容写主文件
        let s2 = Settings {
            tv_match: "second".into(),
            ..Default::default()
        };
        save_with_rotation(&main, &bak, &s2).unwrap();
        assert_eq!(load_from(&bak).unwrap().tv_match, "first");
        assert_eq!(load_from(&main).unwrap().tv_match, "second");
        // 再次保存:旧 .bak 被轮换掉(second 进 .bak)
        let s3 = Settings {
            tv_match: "third".into(),
            ..Default::default()
        };
        save_with_rotation(&main, &bak, &s3).unwrap();
        assert_eq!(load_from(&bak).unwrap().tv_match, "second");
        assert_eq!(load_from(&main).unwrap().tv_match, "third");
        // 全新目录(无主文件):直接写入,不产生 .bak
        let fresh_main = dir.join("fresh").join("config.json");
        let fresh_bak = dir.join("fresh").join("config.json.bak");
        save_with_rotation(&fresh_main, &fresh_bak, &s1).unwrap();
        assert_eq!(load_from(&fresh_main).unwrap().tv_match, "first");
        assert!(!fresh_bak.exists(), "无旧文件时不应产生 .bak");
    }

    #[test]
    fn export_import_roundtrip() {
        let dir = tmp_dir("export");
        let path = dir.join(EXPORT_FILENAME);
        let s = sample_settings();
        export_to(&path, &s).unwrap();
        // 顶层字段必须是 version/app/exported_at/settings
        let value: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["version"], 1);
        assert_eq!(value["app"], "touchbind");
        assert!(value["exported_at"].is_string());
        assert_eq!(
            value["settings"]["profiles"]["tv竖屏"]["orientation_prefs"]["LTM TV"],
            270
        );
        let imported = import_from(&path).unwrap();
        assert_eq!(imported, s);
    }

    #[test]
    fn import_rejects_wrong_version_and_app() {
        let dir = tmp_dir("ver");
        let bad_version = dir.join("bad-version.json");
        fs::write(
            &bad_version,
            r#"{"version": 99, "app": "touchbind", "settings": {}}"#,
        )
        .unwrap();
        assert!(import_from(&bad_version)
            .unwrap_err()
            .contains("不支持的导出版本"));

        let bad_app = dir.join("bad-app.json");
        fs::write(
            &bad_app,
            r#"{"version": 1, "app": "other-tool", "settings": {}}"#,
        )
        .unwrap();
        assert!(import_from(&bad_app).unwrap_err().contains("非 TouchBind"));

        let no_version = dir.join("no-version.json");
        fs::write(&no_version, r#"{"settings": {}}"#).unwrap();
        assert!(import_from(&no_version).unwrap_err().contains("version"));
    }

    #[test]
    fn profiles_save_apply_delete_semantics() {
        let mut s = Settings::default();
        s.orientation_prefs.insert("LTM TV".into(), 270);
        s.touch_prefs.insert("VID_A&PID_B".into(), "tv".into());
        save_profile(&mut s, "竖屏");
        // 存进 profiles 且与顶层一致
        assert!(s.profiles.contains_key("竖屏"));
        assert_eq!(s.profiles["竖屏"].orientation_prefs["LTM TV"], 270);
        // 修改顶层后应用场景 → 拷回
        s.orientation_prefs.clear();
        s.touch_prefs.clear();
        assert!(apply_profile(&mut s, "竖屏"));
        assert_eq!(s.orientation_prefs["LTM TV"], 270);
        assert_eq!(s.touch_prefs["VID_A&PID_B"], "tv");
        // 不存在的场景返回 false,且不改当前 prefs
        s.orientation_prefs.clear();
        assert!(!apply_profile(&mut s, "不存在"));
        assert!(s.orientation_prefs.is_empty());
        // 删除
        assert!(delete_profile(&mut s, "竖屏"));
        assert!(!s.profiles.contains_key("竖屏"));
        assert!(!delete_profile(&mut s, "竖屏"));
    }

    #[test]
    fn normalize_restores_empty_tv_match() {
        let s = Settings {
            tv_match: "   ".into(),
            ..Default::default()
        };
        assert_eq!(normalize(s).tv_match, "ltm tv");
    }

    /// v0.1 旧配置(无 display_names/hotkeys/always_on_top 字段)零迁移可用。
    #[test]
    fn legacy_config_without_new_fields_loads() {
        let dir = tmp_dir("legacy");
        let path = dir.join("config.json");
        fs::write(
            &path,
            r#"{
  "tv_match": "ltm tv",
  "auto_repair": true,
  "auto_orientation": true,
  "start_hidden": false,
  "hotkey_enabled": true,
  "orientation_prefs": {"LTM TV": 270},
  "touch_prefs": {"VID_1D50&PID_8572": "ltm tv"},
  "profiles": {}
}"#,
        )
        .unwrap();
        let s = load_from(&path).unwrap();
        // 新字段全部走 serde default,热键表由 normalize 填默认
        assert!(s.display_names.is_empty());
        assert!(!s.always_on_top);
        assert_eq!(s.hotkeys, default_hotkeys());
        assert_eq!(s.orientation_prefs["LTM TV"], 270);
        assert_eq!(s.touch_prefs["VID_1D50&PID_8572"], "ltm tv");
    }

    /// PRD R3 默认热键表:9 项,Ctrl+Alt + 字母(大写 ASCII VK)/ 方向键 VK。
    #[test]
    fn default_hotkeys_match_prd_table() {
        let hk = default_hotkeys();
        assert_eq!(hk.len(), 9);
        let expected = [
            (HotkeyAction::RotateTouch90, 0x52),     // R
            (HotkeyAction::RotateTouchLeft, 0x25),   // ←
            (HotkeyAction::RotateTouchRight, 0x27),  // →
            (HotkeyAction::RotateTouch0, 0x26),      // ↑
            (HotkeyAction::RotateTouch180, 0x28),    // ↓
            (HotkeyAction::ToggleAlwaysOnTop, 0x54), // T
            (HotkeyAction::Identify, 0x49),          // I
            (HotkeyAction::Repair, 0x46),            // F
            (HotkeyAction::CycleProfile, 0x50),      // P
        ];
        for (binding, (action, vk)) in hk.iter().zip(expected) {
            assert_eq!(binding.action, action);
            assert_eq!(binding.vk, vk);
            assert_eq!(
                binding.modifiers,
                vec!["ctrl".to_string(), "alt".to_string()]
            );
            assert!(binding.enabled);
        }
    }

    /// 动作序列化为小写命名(配置文件契约),且可反序列化还原。
    #[test]
    fn hotkey_action_serde_roundtrip() {
        for action in [
            HotkeyAction::RotateTouch90,
            HotkeyAction::RotateTouchLeft,
            HotkeyAction::RotateTouchRight,
            HotkeyAction::RotateTouch0,
            HotkeyAction::RotateTouch180,
            HotkeyAction::ToggleAlwaysOnTop,
            HotkeyAction::Identify,
            HotkeyAction::Repair,
            HotkeyAction::CycleProfile,
        ] {
            let text = serde_json::to_string(&action).unwrap();
            assert!(
                !text.chars().any(|c| c.is_ascii_uppercase()),
                "动作名必须小写: {text}"
            );
            assert_eq!(serde_json::from_str::<HotkeyAction>(&text).unwrap(), action);
        }
        assert_eq!(
            serde_json::to_string(&HotkeyAction::ToggleAlwaysOnTop).unwrap(),
            "\"toggle_always_on_top\""
        );
        assert_eq!(
            serde_json::to_string(&HotkeyAction::RotateTouch90).unwrap(),
            "\"rotate_touch90\""
        );
        // 未知动作名拒绝解析(避免静默丢热键)
        assert!(serde_json::from_str::<HotkeyAction>("\"no_such_action\"").is_err());
    }

    /// 新字段(display_names/hotkeys/always_on_top)序列化往返。
    #[test]
    fn new_settings_fields_serde_roundtrip() {
        let mut s = sample_settings();
        s.always_on_top = true;
        s.display_names.insert("LTM TV".into(), "客厅电视".into());
        s.display_names
            .insert(r"\\?\DISPLAY#AAA#1".into(), "副屏".into());
        s.hotkeys[0].enabled = false;
        s.hotkeys[5].modifiers = vec!["ctrl".into(), "shift".into()];
        let text = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn normalize_fills_empty_hotkeys_only() {
        // 默认空表 → normalize 填默认表
        let s = Settings::default();
        assert!(s.hotkeys.is_empty());
        let n = normalize(s);
        assert_eq!(n.hotkeys, default_hotkeys());
        // 已有表保持不动
        let s2 = Settings {
            hotkeys: vec![HotkeyBinding {
                action: HotkeyAction::Identify,
                modifiers: vec!["shift".into()],
                vk: 0x49,
                enabled: false,
            }],
            ..Default::default()
        };
        let n2 = normalize(s2);
        assert_eq!(n2.hotkeys.len(), 1);
        assert!(!n2.hotkeys[0].enabled);
    }
}
