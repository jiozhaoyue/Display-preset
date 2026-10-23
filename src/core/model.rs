use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DisplayId {
    pub connector: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edid_vendor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edid_product: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edid_serial: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interface_path: Option<String>,
}

impl DisplayId {
    pub fn from_connector(connector: impl Into<String>) -> Self {
        Self {
            connector: connector.into(),
            edid_vendor: None,
            edid_product: None,
            edid_serial: None,
            interface_path: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: f32,
}

impl Mode {
    pub fn new(width: u32, height: u32, refresh_hz: f32) -> Self {
        Self {
            width,
            height,
            refresh_hz,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rotation {
    #[serde(rename = "0")]
    R0,
    #[serde(rename = "90")]
    R90,
    #[serde(rename = "180")]
    R180,
    #[serde(rename = "270")]
    R270,
}

impl Rotation {
    pub fn degrees(self) -> u32 {
        match self {
            Self::R0 => 0,
            Self::R90 => 90,
            Self::R180 => 180,
            Self::R270 => 270,
        }
    }

    pub fn from_degrees(degrees: u32) -> Option<Self> {
        match degrees {
            0 => Some(Self::R0),
            90 => Some(Self::R90),
            180 => Some(Self::R180),
            270 => Some(Self::R270),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Geometry {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Display {
    pub id: DisplayId,
    pub name: String,
    pub enabled: bool,
    pub primary: bool,
    pub rotation: Rotation,
    pub scale: f32,
    pub geometry: Geometry,
    pub current_mode: Option<Mode>,
    #[serde(default)]
    pub available_modes: Vec<Mode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TouchDeviceId {
    pub vendor_id: String,
    pub product_id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TouchDevice {
    pub id: TouchDeviceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bound_display: Option<DisplayId>,
    /// 平台已经写入绑定,但实际映射尚未刷新(设备可能仍在重启)。
    #[serde(default)]
    pub pending_verify: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayTarget {
    pub id: DisplayId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<Rotation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry: Option<Geometry>,
}
