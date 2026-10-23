use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::core::error::{CoreError, Result};
use crate::core::model::{DisplayId, DisplayTarget, TouchDeviceId};

pub const SCHEMA_VERSION: &str = "display-preset/v1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TouchTarget {
    pub device: TouchDeviceId,
    pub display: DisplayId,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub schema: String,
    pub name: String,
    #[serde(default)]
    pub displays: Vec<DisplayTarget>,
    #[serde(default)]
    pub touch: Vec<TouchTarget>,
    /// Unknown top-level fields are preserved for forward compatibility.
    #[serde(default, flatten)]
    pub extra: Map<String, Value>,
}

impl Preset {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            schema: SCHEMA_VERSION.to_string(),
            name: name.into(),
            displays: Vec::new(),
            touch: Vec::new(),
            extra: Map::new(),
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.schema != SCHEMA_VERSION {
            return Err(CoreError::Invalid(format!(
                "unsupported preset schema: {} (expected {SCHEMA_VERSION})",
                self.schema
            )));
        }
        if self.name.trim().is_empty() {
            return Err(CoreError::Invalid("preset name must not be empty".into()));
        }
        Ok(())
    }

    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self)
            .map_err(|error| CoreError::Invalid(format!("cannot serialize preset: {error}")))
    }

    pub fn from_json(input: &str) -> Result<Self> {
        let preset: Self = serde_json::from_str(input)
            .map_err(|error| CoreError::Invalid(format!("cannot parse preset: {error}")))?;
        preset.validate()?;
        Ok(preset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::{DisplayId, DisplayTarget, Mode, Rotation};

    fn sample() -> Preset {
        let display = DisplayId {
            connector: "HDMI-1".into(),
            edid_vendor: Some("DEL".into()),
            edid_product: Some("S2722QC".into()),
            edid_serial: Some("59PKLD3".into()),
            interface_path: None,
        };
        let mut preset = Preset::new("竖屏观影");
        preset.displays.push(DisplayTarget {
            id: display,
            mode: Some(Mode::new(1920, 1080, 60.0)),
            rotation: Some(Rotation::R90),
            scale: Some(1.0),
            primary: Some(true),
            geometry: Some(crate::core::model::Geometry { x: 0, y: 0 }),
        });
        preset
    }

    #[test]
    fn round_trip_keeps_known_fields() {
        let preset = sample();
        let json = preset.to_json().expect("serialize");
        let parsed = Preset::from_json(&json).expect("parse");
        assert_eq!(preset, parsed);
    }

    #[test]
    fn unknown_fields_are_preserved() {
        let json = r#"{
            "schema": "display-preset/v1",
            "name": "test",
            "future": {"hdr": true}
        }"#;
        let preset = Preset::from_json(json).expect("parse");
        assert!(preset.extra.contains_key("future"));
        let round_trip = preset.to_json().expect("serialize");
        assert!(round_trip.contains("future"));
    }

    #[test]
    fn rejects_wrong_schema() {
        let json = r#"{"schema": "display-preset/v2", "name": "x"}"#;
        assert!(Preset::from_json(json).is_err());
    }
}
