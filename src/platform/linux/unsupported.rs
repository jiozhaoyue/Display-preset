//! 暂不支持的 Linux 会话(Wayland 等)。

use crate::core::capability::Capabilities;
use crate::core::error::{CoreError, Result};
use crate::core::model::{Display, DisplayId, Mode, TouchDevice};
use crate::platform::Platform;

pub struct UnsupportedPlatform {
    note: String,
}

impl UnsupportedPlatform {
    pub fn new(note: impl Into<String>) -> Self {
        Self { note: note.into() }
    }
}

impl Platform for UnsupportedPlatform {
    fn capabilities(&self) -> Capabilities {
        let mut capabilities = Capabilities::unsupported();
        // 自启走 XDG autostart 桌面项，不依赖具体桌面环境。
        capabilities.autostart = crate::core::capability::Access::ReadWrite;
        capabilities.notes.push(self.note.clone());
        capabilities
    }

    fn list_displays(&self) -> Result<Vec<Display>> {
        Err(CoreError::Unsupported(self.note.clone()))
    }

    fn list_modes(&self, _id: &DisplayId) -> Result<Vec<Mode>> {
        Err(CoreError::Unsupported(self.note.clone()))
    }

    fn list_touch(&self) -> Result<Vec<TouchDevice>> {
        Err(CoreError::Unsupported(self.note.clone()))
    }

    fn is_elevated(&self) -> bool {
        true
    }
}
