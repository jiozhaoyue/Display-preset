//! 明确不支持的平台/会话:能力矩阵如实呈现,全部写操作返回结构化错误(退出码 3)。
//!
//! 供两类场景复用:
//! - Linux 未识别的桌面会话(保留 XDG autostart 这一与桌面无关的能力);
//! - macOS 引导版(v1.1):仅保证可编译、可启动与如实能力矩阵;
//!   显示/触控/CoreGraphics 集成留待后续决策(见 docs/known-limitations.md)。

use crate::core::capability::{Access, Capabilities};
use crate::core::error::{CoreError, Result};
use crate::core::model::{Display, DisplayId, Mode, TouchDevice};
use crate::platform::Platform;

pub struct UnsupportedPlatform {
    note: String,
    /// Linux 的 XDG autostart 桌面项不依赖具体桌面环境,未识别会话仍可写;
    /// macOS 等平台保持 `Unsupported`。
    allow_xdg_autostart: bool,
}

impl UnsupportedPlatform {
    pub fn new(note: impl Into<String>) -> Self {
        Self {
            note: note.into(),
            allow_xdg_autostart: false,
        }
    }

    /// Linux 会话:自启走 XDG autostart,不依赖具体桌面环境,保持可写。
    pub fn with_xdg_autostart(mut self) -> Self {
        self.allow_xdg_autostart = true;
        self
    }
}

impl Platform for UnsupportedPlatform {
    fn capabilities(&self) -> Capabilities {
        let mut capabilities = Capabilities::unsupported();
        if self.allow_xdg_autostart {
            capabilities.autostart = Access::ReadWrite;
        }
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

    // 写操作全部沿用 trait 默认实现:返回 `CoreError::Unsupported`(退出码 3),
    // 不 panic、不假成功。

    fn is_elevated(&self) -> bool {
        // 本后端没有任何需要提权的写路径;报告 true 以免调用方走"提权重启"提示分支。
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 非 Linux 平台(macOS 引导版):能力矩阵必须全部 `Unsupported`,含自启。
    #[test]
    fn capabilities_are_all_unsupported_by_default() {
        let mut expected = Capabilities::unsupported();
        expected.notes.push("测试平台".to_string());
        assert_eq!(
            UnsupportedPlatform::new("测试平台").capabilities(),
            expected
        );
    }

    /// Linux 未识别会话:仅 autostart 保持可写,其余仍 `Unsupported`。
    #[test]
    fn xdg_autostart_stays_writable_on_linux_variant() {
        let capabilities = UnsupportedPlatform::new("未识别会话")
            .with_xdg_autostart()
            .capabilities();
        assert_eq!(capabilities.autostart, Access::ReadWrite);
        assert_eq!(capabilities.displays, Access::Unsupported);
        assert_eq!(capabilities.touch_binding, Access::Unsupported);
        assert_eq!(capabilities.hotkeys, Access::Unsupported);
    }

    /// 读操作返回 `Unsupported`,退出码必须落 3(app-contracts 契约)。
    #[test]
    fn reads_fail_with_unsupported_and_exit_code_3() {
        let platform = UnsupportedPlatform::new("测试平台");
        let error = platform.list_displays().expect_err("unsupported");
        assert!(matches!(error, CoreError::Unsupported(_)));
        assert_eq!(error.exit_code(), 3);
        assert!(platform.list_touch().is_err());
    }

    /// 写操作走 trait 默认实现,同样返回退出码 3。
    #[test]
    fn writes_fail_with_unsupported_exit_code_3() {
        let platform = UnsupportedPlatform::new("测试平台");
        let display = DisplayId::from_connector("HDMI-1");
        let error = platform
            .set_mode(&display, &Mode::new(1920, 1080, 60.0))
            .expect_err("unsupported");
        assert_eq!(error.exit_code(), 3);

        let touch = crate::core::model::TouchDeviceId {
            vendor_id: "04f3".into(),
            product_id: "2d4a".into(),
            name: "ELAN Touchscreen".into(),
            path: None,
        };
        assert_eq!(
            platform
                .bind_touch(&touch, &display)
                .unwrap_err()
                .exit_code(),
            3
        );
    }
}
