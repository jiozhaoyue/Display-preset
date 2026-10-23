//! 平台抽象层:所有与显示器/触控相关的系统操作都通过 `Platform` trait 进行。
//! 纯逻辑(路径/EDID/几何)在 `common`,内存测试实现在 `mock`,
//! 各真实后端只保留薄 FFI 封装。

use crate::state::{DisplayInfo, DisplayMode, TouchInfo};

pub mod common;
pub mod mock;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "windows")]
pub mod windows;

pub type Result<T> = std::result::Result<T, PlatformError>;

#[derive(Debug, Clone)]
pub struct PlatformError(pub String);

impl std::fmt::Display for PlatformError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for PlatformError {}

impl From<std::io::Error> for PlatformError {
    fn from(e: std::io::Error) -> Self {
        PlatformError(e.to_string())
    }
}

pub trait Platform: Send + Sync {
    /// 枚举所有活动显示器(CCD)。
    fn list_displays(&self) -> Result<Vec<DisplayInfo>>;
    /// 设置显示器旋转角度(0/90/180/270)。
    fn set_rotation(&self, gdi: &str, rotation: u32) -> Result<()>;
    /// 枚举触控设备及其当前实际映射关系。
    fn list_touch(&self) -> Result<Vec<TouchInfo>>;
    /// 把触控设备绑定到指定显示器接口路径(写 Digimon 注册表 + 重启设备 + 验证)。
    fn bind_touch(&self, iface: &str, monitor_iface: &str) -> Result<()>;
    /// 解除触控设备绑定。
    fn unbind_touch(&self, iface: &str) -> Result<()>;
    /// 启动系统自带绑定向导(multidigimon -touch)。
    fn launch_wizard(&self) -> Result<()>;
    /// 当前进程是否以管理员(提权)运行。
    fn is_elevated(&self) -> bool;
    /// 平台是否支持直接读写触控绑定。
    fn supports_touch_binding(&self) -> bool {
        true
    }

    // ---------- 显示器管理扩展(v0.2,PRD R5;design §1)----------
    //
    // 默认语义:List 类查询返回空表 / None(调用方降级为只读展示),
    // 写操作返回 Err(错误文案含"不支持",UI/日志可见)。

    /// 可用显示模式(分辨率 + 刷新率),(w,h,refresh) 去重升序。
    /// 模式宽高与 DisplayInfo.w/h 同一坐标系(当前旋转方向下的显示分辨率)。
    fn list_modes(&self, gdi: &str) -> Result<Vec<DisplayMode>> {
        let _ = gdi;
        Ok(Vec::new())
    }

    /// 设置分辨率/刷新率(方向与位置保持不变)。
    /// 黑屏保护(15 秒确认/自动回退)由 worker 的 pending_confirm 负责,平台层只管应用。
    fn set_mode(&self, gdi: &str, mode: &DisplayMode) -> Result<()> {
        let _ = (gdi, mode);
        Err(PlatformError("当前平台不支持设置显示模式".to_string()))
    }

    /// 应用显示器布局(gdi → 新位置);空列表 = 不做任何事。
    /// 只移动列出的显示器,其余屏保持原位。
    fn apply_layout(&self, positions: &[(String, (i32, i32))]) -> Result<()> {
        let _ = positions;
        Err(PlatformError("当前平台不支持调整显示器排列".to_string()))
    }

    /// 设置主屏:把指定显示器移到 (0,0),其余屏平移保持相对布局。
    fn set_primary(&self, gdi: &str) -> Result<()> {
        let _ = gdi;
        Err(PlatformError("当前平台不支持设置主显示器".to_string()))
    }

    /// 缩放支持档位列表(百分比,96dpi = 100%)。
    /// `Ok(None)` = 平台无法获取或修改(UI 降级为只读展示当前值)。
    fn list_scale_percent(&self, gdi: &str) -> Result<Option<Vec<u32>>> {
        let _ = gdi;
        Ok(None)
    }

    /// 设置缩放档位(百分比,96dpi = 100%)。
    fn set_scale_percent(&self, gdi: &str, percent: u32) -> Result<()> {
        let _ = (gdi, percent);
        Err(PlatformError("当前平台不支持修改缩放".to_string()))
    }
}

pub fn create() -> Box<dyn Platform> {
    #[cfg(target_os = "windows")]
    {
        Box::new(windows::WindowsPlatform)
    }
    #[cfg(target_os = "linux")]
    {
        Box::new(linux::LinuxPlatform::new())
    }
    #[cfg(target_os = "macos")]
    {
        Box::new(macos::MacPlatform)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        panic!("不支持的平台")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 只依赖 trait default 的最小实现(不覆盖任何显示器管理方法)。
    struct BarePlatform;

    impl Platform for BarePlatform {
        fn list_displays(&self) -> Result<Vec<DisplayInfo>> {
            Ok(Vec::new())
        }
        fn set_rotation(&self, _gdi: &str, _rotation: u32) -> Result<()> {
            Err(PlatformError("stub".to_string()))
        }
        fn list_touch(&self) -> Result<Vec<TouchInfo>> {
            Ok(Vec::new())
        }
        fn bind_touch(&self, _iface: &str, _monitor_iface: &str) -> Result<()> {
            Err(PlatformError("stub".to_string()))
        }
        fn unbind_touch(&self, _iface: &str) -> Result<()> {
            Err(PlatformError("stub".to_string()))
        }
        fn launch_wizard(&self) -> Result<()> {
            Err(PlatformError("stub".to_string()))
        }
        fn is_elevated(&self) -> bool {
            false
        }
    }

    #[test]
    fn trait_defaults_degrade_gracefully() {
        let p = BarePlatform;
        let gdi = r"\\.\DISPLAY1";
        // List 类:空表 / None(调用方降级为只读展示,不算失败)
        assert!(p.list_modes(gdi).unwrap().is_empty());
        assert_eq!(p.list_scale_percent(gdi).unwrap(), None);
        // 写操作:明确报"不支持"
        let mode = DisplayMode {
            w: 1920,
            h: 1080,
            refresh: 60,
        };
        let err = p.set_mode(gdi, &mode).unwrap_err();
        assert!(err.0.contains("不支持"), "实际: {err}");
        assert!(p.apply_layout(&[]).is_err());
        assert!(p.set_primary(gdi).is_err());
        assert!(p.set_scale_percent(gdi, 150).is_err());
    }
}
