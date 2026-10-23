use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Access {
    ReadOnly,
    ReadWrite,
    Unsupported,
}

impl Access {
    pub fn can_write(self) -> bool {
        matches!(self, Self::ReadWrite)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    pub displays: Access,
    pub modes: Access,
    pub rotation: Access,
    pub scale: Access,
    pub primary: Access,
    pub layout: Access,
    pub touch_binding: Access,
    pub touch_auto_repair: Access,
    pub hotkeys: Access,
    pub autostart: Access,
    #[serde(default)]
    pub notes: Vec<String>,
}

impl Capabilities {
    pub fn unsupported() -> Self {
        Self {
            displays: Access::Unsupported,
            modes: Access::Unsupported,
            rotation: Access::Unsupported,
            scale: Access::Unsupported,
            primary: Access::Unsupported,
            layout: Access::Unsupported,
            touch_binding: Access::Unsupported,
            touch_auto_repair: Access::Unsupported,
            hotkeys: Access::Unsupported,
            autostart: Access::Unsupported,
            notes: Vec::new(),
        }
    }

    pub fn read_only() -> Self {
        Self {
            displays: Access::ReadOnly,
            modes: Access::ReadOnly,
            rotation: Access::ReadOnly,
            scale: Access::ReadOnly,
            primary: Access::ReadOnly,
            layout: Access::ReadOnly,
            touch_binding: Access::Unsupported,
            touch_auto_repair: Access::Unsupported,
            hotkeys: Access::Unsupported,
            autostart: Access::Unsupported,
            notes: Vec::new(),
        }
    }
}
