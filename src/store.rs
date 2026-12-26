//! 配置与预设持久化。
//!
//! 写入采用「临时文件 + rename」;已有文件先轮换为 `.json.bak`。
//! 配置目录:`<config>/display-rig/`(Windows `%APPDATA%`,Linux `$XDG_CONFIG_HOME`)。

use std::fs;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::core::preset::Preset;

/// 启动预设特殊哨兵值：应用最近一次成功应用的预设。
pub const STARTUP_PRESET_LAST: &str = "__last__";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CloseAction {
    #[default]
    MinimizeToTray,
    QuitApp,
}

impl CloseAction {
    pub fn as_index(self) -> i32 {
        match self {
            Self::MinimizeToTray => 0,
            Self::QuitApp => 1,
        }
    }

    pub fn from_index(index: i32) -> Self {
        match index {
            1 => Self::QuitApp,
            _ => Self::MinimizeToTray,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TrayClickAction {
    #[default]
    OpenWindow,
    RepairTouch,
    RotatePrimary,
}

impl TrayClickAction {
    pub fn as_index(self) -> i32 {
        match self {
            Self::OpenWindow => 0,
            Self::RepairTouch => 1,
            Self::RotatePrimary => 2,
        }
    }

    pub fn from_index(index: i32) -> Self {
        match index {
            1 => Self::RepairTouch,
            2 => Self::RotatePrimary,
            _ => Self::OpenWindow,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_true")]
    pub auto_repair: bool,
    #[serde(default)]
    pub autostart: bool,
    /// 开机自启时静默进入后台托盘，不弹出主窗口。
    #[serde(default = "default_true")]
    pub start_minimized: bool,
    /// 启用系统托盘图标与后台守护进程。
    #[serde(default = "default_true")]
    pub tray_enabled: bool,
    /// 点击主窗口关闭按钮时的行为。
    #[serde(default)]
    pub close_action: CloseAction,
    /// 托盘图标左键单击行为。
    #[serde(default)]
    pub tray_click_action: TrayClickAction,
    /// 启动时自动应用的预设（None=不自动应用，Some("__last__")=上次预设，Some(name)=指定预设）。
    #[serde(default)]
    pub startup_preset: Option<String>,
    /// 热插拔/拓扑轮询间隔（秒），范围 2..=60。
    #[serde(default = "default_poll_interval")]
    pub poll_interval_secs: u64,
    /// 显示变更确认倒计时（秒），0 表示直接应用不弹窗。
    #[serde(default = "default_confirm_timeout")]
    pub confirm_timeout_secs: u64,
    /// 布局画布拖拽边缘磁吸。
    #[serde(default = "default_true")]
    pub layout_snap: bool,
    /// 全局热键开关（Windows）。
    #[serde(default = "default_true")]
    pub hotkeys_enabled: bool,
    /// 最近一次成功应用的预设名；启动/登录后据此恢复触控修复目标。
    #[serde(default)]
    pub last_preset: Option<String>,
}

fn default_true() -> bool {
    true
}

fn default_poll_interval() -> u64 {
    5
}

fn default_confirm_timeout() -> u64 {
    15
}

impl Default for Config {
    fn default() -> Self {
        Self {
            auto_repair: true,
            autostart: false,
            start_minimized: true,
            tray_enabled: true,
            close_action: CloseAction::MinimizeToTray,
            tray_click_action: TrayClickAction::OpenWindow,
            startup_preset: None,
            poll_interval_secs: default_poll_interval(),
            confirm_timeout_secs: default_confirm_timeout(),
            layout_snap: true,
            hotkeys_enabled: true,
            last_preset: None,
        }
    }
}

impl Config {
    pub fn normalized(mut self) -> Self {
        self.poll_interval_secs = self.poll_interval_secs.clamp(2, 60);
        if self.confirm_timeout_secs > 60 {
            self.confirm_timeout_secs = 60;
        }
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct PresetFile {
    #[serde(default)]
    presets: Vec<Preset>,
}

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new() -> Self {
        let dir = directories::BaseDirs::new()
            .map(|base| base.config_dir().join("display-rig"))
            .unwrap_or_else(|| PathBuf::from("."));
        Self { dir }
    }

    pub fn with_dir(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn config_dir(&self) -> &Path {
        &self.dir
    }

    pub fn config_path(&self) -> PathBuf {
        self.dir.join("config.json")
    }

    pub fn load_config(&self) -> Result<Config, String> {
        Ok(self
            .read_json::<Config>("config.json")?
            .unwrap_or_default()
            .normalized())
    }

    pub fn save_config(&self, config: &Config) -> Result<(), String> {
        let clean = config.clone().normalized();
        self.write_json("config.json", &clean)
    }

    pub fn load_presets(&self) -> Result<Vec<Preset>, String> {
        let file: PresetFile = self.read_json("presets.json")?.unwrap_or_default();
        Ok(file.presets)
    }

    pub fn save_presets(&self, presets: &[Preset]) -> Result<(), String> {
        self.write_json(
            "presets.json",
            &PresetFile {
                presets: presets.to_vec(),
            },
        )
    }

    pub fn export_presets(&self, presets: &[Preset], path: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(&PresetFile {
            presets: presets.to_vec(),
        })
        .map_err(|error| error.to_string())?;
        fs::write(path, json).map_err(|error| error.to_string())
    }

    pub fn import_presets(&self, path: &Path) -> Result<Vec<Preset>, String> {
        let json = fs::read_to_string(path).map_err(|error| error.to_string())?;
        let file: PresetFile = serde_json::from_str(&json).map_err(|error| error.to_string())?;
        Ok(file.presets)
    }

    fn read_json<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>, String> {
        let path = self.dir.join(name);
        if !path.exists() {
            return Ok(None);
        }

        let json = fs::read_to_string(&path).map_err(|error| error.to_string())?;
        match serde_json::from_str(&json) {
            Ok(value) => Ok(Some(value)),
            Err(primary) => {
                let backup = path.with_extension("json.bak");
                if backup.exists() {
                    let json = fs::read_to_string(&backup).map_err(|error| error.to_string())?;
                    serde_json::from_str(&json)
                        .map(Some)
                        .map_err(|error| format!("主配置损坏({primary}),备份也损坏({error})"))
                } else {
                    Err(primary.to_string())
                }
            }
        }
    }

    fn write_json<T: Serialize>(&self, name: &str, value: &T) -> Result<(), String> {
        fs::create_dir_all(&self.dir).map_err(|error| error.to_string())?;
        let path = self.dir.join(name);
        let json = serde_json::to_string_pretty(value).map_err(|error| error.to_string())?;
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, json).map_err(|error| error.to_string())?;

        if path.exists() {
            let backup = path.with_extension("json.bak");
            let _ = fs::copy(&path, &backup);
        }
        fs::rename(&temporary, &path).map_err(|error| error.to_string())
    }
}

impl Default for Store {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(name: &str) -> (Store, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "display-rig-store-test-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        (Store::with_dir(dir.clone()), dir)
    }

    #[test]
    fn config_round_trip() {
        let (store, dir) = temp_store("config");
        let config = Config {
            auto_repair: false,
            autostart: true,
            start_minimized: true,
            tray_enabled: true,
            close_action: CloseAction::QuitApp,
            tray_click_action: TrayClickAction::RotatePrimary,
            startup_preset: Some(STARTUP_PRESET_LAST.to_string()),
            poll_interval_secs: 10,
            confirm_timeout_secs: 0,
            layout_snap: false,
            hotkeys_enabled: false,
            last_preset: Some("工作".to_string()),
        };
        store.save_config(&config).expect("save");
        let loaded = store.load_config().expect("load");
        assert_eq!(loaded, config);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn legacy_config_deserializes_with_safe_defaults() {
        let (store, dir) = temp_store("legacy");
        fs::create_dir_all(&dir).expect("mkdir");
        fs::write(
            dir.join("config.json"),
            r#"{"auto_repair":true,"autostart":true,"last_preset":null}"#,
        )
        .expect("write");
        let loaded = store.load_config().expect("load");
        assert!(loaded.auto_repair);
        assert!(loaded.autostart);
        assert!(loaded.start_minimized);
        assert!(loaded.tray_enabled);
        assert_eq!(loaded.close_action, CloseAction::MinimizeToTray);
        assert_eq!(loaded.tray_click_action, TrayClickAction::OpenWindow);
        assert_eq!(loaded.poll_interval_secs, 5);
        assert_eq!(loaded.confirm_timeout_secs, 15);
        assert!(loaded.layout_snap);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn presets_round_trip() {
        let (store, dir) = temp_store("presets");
        let presets = vec![Preset::new("测试")];
        store.save_presets(&presets).expect("save");
        let loaded = store.load_presets().expect("load");
        assert_eq!(loaded, presets);
        let _ = fs::remove_dir_all(dir);
    }
}
