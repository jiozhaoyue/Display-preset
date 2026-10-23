//! 配置与预设持久化。
//!
//! 写入采用「临时文件 + rename」;已有文件先轮换为 `.json.bak`。
//! 配置目录:`<config>/display-rig/`(Windows `%APPDATA%`,Linux `$XDG_CONFIG_HOME`)。

use std::fs;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::core::preset::Preset;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_true")]
    pub auto_repair: bool,
    #[serde(default)]
    pub autostart: bool,
    /// 最近一次成功应用的预设名;启动/登录后据此恢复触控修复目标。
    #[serde(default)]
    pub last_preset: Option<String>,
}

fn default_true() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Self {
            auto_repair: true,
            autostart: false,
            last_preset: None,
        }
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

    pub fn load_config(&self) -> Result<Config, String> {
        Ok(self.read_json("config.json")?.unwrap_or_default())
    }

    pub fn save_config(&self, config: &Config) -> Result<(), String> {
        self.write_json("config.json", config)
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
            last_preset: Some("工作".to_string()),
        };
        store.save_config(&config).expect("save");
        let loaded = store.load_config().expect("load");
        assert!(!loaded.auto_repair);
        assert!(loaded.autostart);
        assert_eq!(loaded.last_preset.as_deref(), Some("工作"));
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
