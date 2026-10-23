//! macOS 平台:尽力而为。
//! - 显示器列表:CoreGraphics CGGetActiveDisplayList(FFI)
//! - 旋转:私有 API CGSGetDisplayMode / CGSConfigureDisplayMode 过重,此处不直接旋转,
//!   提示用户使用系统设置;displayplacer 存在时调用它。
//! - 触控绑定:外接触控屏无原生 HID 映射(需 UPDD)→ 标注不支持。

use std::process::Command;

use super::{Platform, PlatformError, Result};
use crate::state::{DisplayInfo, TouchInfo};

pub struct MacPlatform;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct CgPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct CgSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct CgRect {
    origin: CgPoint,
    size: CgSize,
}

extern "C" {
    fn CGGetActiveDisplayList(
        max_displays: u32,
        active_displays: *mut u32,
        display_count: *mut u32,
    ) -> i32;
    fn CGDisplayBounds(display: u32) -> CgRect;
    fn CGDisplayRotation(display: u32) -> f64;
    fn CGMainDisplayID() -> u32;
    fn CGDisplayIsInHWMirrorSet(display: u32) -> bool;
    fn CGDisplayPixelsWide(display: u32) -> usize;
    fn CGDisplayPixelsHigh(display: u32) -> usize;
}

impl MacPlatform {
    fn displays_cg() -> Vec<u32> {
        unsafe {
            let mut count = 0u32;
            if CGGetActiveDisplayList(16, std::ptr::null_mut(), &mut count) != 0 {
                return Vec::new();
            }
            let mut ids = vec![0u32; count as usize];
            let mut n = 0u32;
            if CGGetActiveDisplayList(count, ids.as_mut_ptr(), &mut n) != 0 {
                return Vec::new();
            }
            ids.truncate(n as usize);
            ids
        }
    }
}

fn have(cmd: &str) -> bool {
    Command::new("which")
        .arg(cmd)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

impl Platform for MacPlatform {
    fn list_displays(&self) -> Result<Vec<DisplayInfo>> {
        let main = unsafe { CGMainDisplayID() };
        let mut out = Vec::new();
        for (i, id) in Self::displays_cg().into_iter().enumerate() {
            let bounds: CgRect = unsafe { CGDisplayBounds(id) };
            let rot_deg = unsafe { CGDisplayRotation(id) };
            let rotation = match rot_deg as i64 {
                90 => 90,
                180 => 180,
                270 => 270,
                _ => 0,
            };
            out.push(DisplayInfo {
                gdi_name: format!("CGDisplay({id})"),
                iface_path: String::new(),
                edid_name: format!("显示器 {}", i + 1),
                w: unsafe { CGDisplayPixelsWide(id) } as i32,
                h: unsafe { CGDisplayPixelsHigh(id) } as i32,
                refresh: 0,
                pos: (bounds.origin.x as i32, bounds.origin.y as i32),
                rotation,
                primary: id == main,
                scale_percent: 100,
            });
        }
        Ok(out)
    }

    fn set_rotation(&self, gdi: &str, rotation: u32) -> Result<()> {
        if have("displayplacer") {
            let r = match rotation {
                90 => "90",
                180 => "180",
                270 => "270",
                _ => "0",
            };
            let out = Command::new("displayplacer")
                .arg(format!("\"id:{gdi}\" rotation:{r}"))
                .output()
                .map_err(|e| PlatformError(e.to_string()))?;
            if !out.status.success() {
                return Err(PlatformError(format!(
                    "displayplacer 失败: {}",
                    String::from_utf8_lossy(&out.stderr)
                )));
            }
            return Ok(());
        }
        Err(PlatformError(
            "macOS 旋转需要 displayplacer(brew install displayplacer)或在系统设置中手动调整"
                .to_string(),
        ))
    }

    fn list_touch(&self) -> Result<Vec<TouchInfo>> {
        // 引用而非 fn→int 转换,保持 FFI 安全并消除未用告警
        let _ = CGDisplayIsInHWMirrorSet;
        Ok(Vec::new())
    }

    fn bind_touch(&self, _iface: &str, _monitor_iface: &str) -> Result<()> {
        Err(PlatformError(
            "macOS 不支持直接触控绑定(外接触控屏需 UPDD 等商业驱动)".to_string(),
        ))
    }

    fn unbind_touch(&self, _iface: &str) -> Result<()> {
        Err(PlatformError("macOS 不支持直接触控绑定".to_string()))
    }

    fn launch_wizard(&self) -> Result<()> {
        Err(PlatformError("macOS 无系统绑定向导".to_string()))
    }

    fn is_elevated(&self) -> bool {
        Command::new("id")
            .arg("-u")
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "0")
            .unwrap_or(false)
    }

    fn supports_touch_binding(&self) -> bool {
        false
    }
}
