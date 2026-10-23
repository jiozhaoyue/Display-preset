//! Windows 平台实现:
//! - 显示器枚举与配置:CCD(QueryDisplayConfig)+ GDI;
//! - 触控设备枚举:Raw Input(usagePage 0x0D)+ Pointer API(实际映射矩形);
//! - 触控绑定:HKLM\SOFTWARE\Microsoft\Wisp\Pen\Digimon + pnputil /restart-device。
//!
//! 范围:显示管理与触控绑定。热键/自启/单实例(M2c)、自动修复策略(M7)不在此模块。
//!
//! 所有 FFI 调用与数据格式均沿用 `legacy/touchbind` 的实机验证结论;
//! 接口路径前缀、Digimon 值格式等细节见 `platform/common.rs` 注释。

use std::mem::size_of;
use std::time::Duration;

use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Devices::Display::{
    DisplayConfigGetDeviceInfo, DisplayConfigSetDeviceInfo, GetDisplayConfigBufferSizes,
    QueryDisplayConfig, SetDisplayConfig, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
    DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER,
    DISPLAYCONFIG_DEVICE_INFO_TYPE, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
    DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_PIXELFORMAT_32BPP, DISPLAYCONFIG_ROTATION_IDENTITY,
    DISPLAYCONFIG_ROTATION_ROTATE180, DISPLAYCONFIG_ROTATION_ROTATE270,
    DISPLAYCONFIG_ROTATION_ROTATE90, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
    DISPLAYCONFIG_TARGET_DEVICE_NAME, QDC_ONLY_ACTIVE_PATHS, SDC_APPLY, SDC_SAVE_TO_DATABASE,
    SDC_USE_SUPPLIED_DISPLAY_CONFIG,
};
use windows::Win32::Foundation::{GetLastError, ERROR_SUCCESS, LUID, POINT, POINTL, RECT};
use windows::Win32::Graphics::Gdi::{
    ChangeDisplaySettingsExW, EnumDisplaySettingsExW, GetMonitorInfoW, MonitorFromPoint,
    CDS_NORESET, CDS_TYPE, CDS_UPDATEREGISTRY, DEVMODEW, DISP_CHANGE, DISP_CHANGE_BADDUALVIEW,
    DISP_CHANGE_BADFLAGS, DISP_CHANGE_BADMODE, DISP_CHANGE_BADPARAM, DISP_CHANGE_FAILED,
    DISP_CHANGE_NOTUPDATED, DISP_CHANGE_RESTART, DISP_CHANGE_SUCCESSFUL, DMDO_180, DMDO_270,
    DMDO_90, DMDO_DEFAULT, DM_DISPLAYFREQUENCY, DM_DISPLAYORIENTATION, DM_PELSHEIGHT, DM_PELSWIDTH,
    DM_POSITION, ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_FLAGS, ENUM_DISPLAY_SETTINGS_MODE,
    MONITORINFOEXW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE,
    REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::UI::Controls::{POINTER_DEVICE_INFO, POINTER_DEVICE_TYPE_TOUCH};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::Pointer::{GetPointerDeviceRects, GetPointerDevices};
use windows::Win32::UI::Input::{
    GetRawInputDeviceInfoW, GetRawInputDeviceList, RAWINPUTDEVICELIST, RIDI_DEVICEINFO,
    RIDI_DEVICENAME, RID_DEVICE_INFO, RIM_TYPEHID,
};
use windows::Win32::UI::Shell::IsUserAnAdmin;

use super::common::{
    digimon_value_name, interface_path_to_instance_id, is_digimon_value_name, normalize_iface_path,
    paths_equal, to_digimon_prefix, vidpid_from_hid_path, DIGIMON_PREFIX,
};
use super::Platform;
use crate::core::capability::{Access, Capabilities};
use crate::core::error::{CoreError, Result};
use crate::core::model::{
    Display, DisplayId, Geometry, Mode, Rotation, TouchDevice, TouchDeviceId,
};

/// Windows 显示后端。无状态:每次调用都重新枚举活动拓扑。
pub struct WindowsPlatform;

// ---------- 小工具 ----------

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// ChangeDisplaySettingsEx 返回码 → 人读错误(常见码映射,未知码透出数值)。
fn disp_change_error(r: DISP_CHANGE, what: &str) -> CoreError {
    let detail = match r {
        DISP_CHANGE_BADMODE => "显示器不支持该模式(BADMODE)",
        DISP_CHANGE_BADFLAGS => "非法标志组合(BADFLAGS)",
        DISP_CHANGE_BADPARAM => "非法参数(BADPARAM)",
        DISP_CHANGE_FAILED => "显示驱动拒绝变更(FAILED)",
        DISP_CHANGE_NOTUPDATED => "无法写入注册表(NOTUPDATED)",
        DISP_CHANGE_RESTART => "需要重启计算机(RESTART)",
        DISP_CHANGE_BADDUALVIEW => "DualView 配置冲突(BADDUALVIEW)",
        _ => "未知错误",
    };
    CoreError::Platform(format!("{what} 失败: {detail}({r:?})"))
}

// ---------- CCD ----------

type CcdPathsAndModes = (Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>);

unsafe fn query_ccd_paths() -> Result<CcdPathsAndModes> {
    let mut num_paths = 0u32;
    let mut num_modes = 0u32;
    let err = GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut num_paths, &mut num_modes);
    if err != ERROR_SUCCESS {
        return Err(CoreError::Platform(format!(
            "GetDisplayConfigBufferSizes 失败: {err:?}"
        )));
    }
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); num_paths as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); num_modes as usize];
    let err = QueryDisplayConfig(
        QDC_ONLY_ACTIVE_PATHS,
        &mut num_paths,
        paths.as_mut_ptr(),
        &mut num_modes,
        modes.as_mut_ptr(),
        None,
    );
    if err != ERROR_SUCCESS {
        return Err(CoreError::Platform(format!(
            "QueryDisplayConfig 失败: {err:?}"
        )));
    }
    paths.truncate(num_paths as usize);
    modes.truncate(num_modes as usize);
    Ok((paths, modes))
}

unsafe fn ccd_source_gdi(path: &DISPLAYCONFIG_PATH_INFO) -> Option<String> {
    let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
    name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
    name.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
    name.header.adapterId = path.sourceInfo.adapterId;
    name.header.id = path.sourceInfo.id;
    if DisplayConfigGetDeviceInfo(&mut name.header) != 0 {
        return None;
    }
    Some(from_wide(&name.viewGdiDeviceName))
}

/// 读取 CCD 目标信息:(EDID 友好名, 显示器接口路径, 当前旋转角)。
unsafe fn ccd_target_info(path: &DISPLAYCONFIG_PATH_INFO) -> Option<(String, String, u32)> {
    let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
    name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
    name.header.size = size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
    name.header.adapterId = path.targetInfo.adapterId;
    name.header.id = path.targetInfo.id;
    if DisplayConfigGetDeviceInfo(&mut name.header) != 0 {
        return None;
    }
    let edid = from_wide(&name.monitorFriendlyDeviceName);
    let iface = to_digimon_prefix(&from_wide(&name.monitorDevicePath));
    let rotation = match path.targetInfo.rotation {
        DISPLAYCONFIG_ROTATION_ROTATE90 => 90,
        DISPLAYCONFIG_ROTATION_ROTATE180 => 180,
        DISPLAYCONFIG_ROTATION_ROTATE270 => 270,
        _ => 0,
    };
    Some((edid, iface, rotation))
}

unsafe fn current_devmode(gdi: &str) -> Result<DEVMODEW> {
    let mut dm = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    let gdi_w = wide(gdi);
    let ok = EnumDisplaySettingsExW(
        PCWSTR(gdi_w.as_ptr()),
        ENUM_CURRENT_SETTINGS,
        &mut dm,
        ENUM_DISPLAY_SETTINGS_FLAGS(0),
    );
    if !ok.as_bool() {
        return Err(CoreError::Platform(format!(
            "EnumDisplaySettingsExW({gdi}) 失败"
        )));
    }
    Ok(dm)
}

unsafe fn primary_gdi() -> String {
    let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(hmon, &mut info as *mut _ as *mut _).as_bool() {
        return from_wide(&info.szDevice);
    }
    String::new()
}

fn dpi_percent(d: &WinDisplay) -> u32 {
    let center = POINT {
        x: d.pos.0 + d.w / 2,
        y: d.pos.1 + d.h / 2,
    };
    let hmon = unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST) };
    let mut dx = 0u32;
    let mut dy = 0u32;
    unsafe {
        if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() && dx > 0 {
            (dx * 100 + 48) / 96
        } else {
            100
        }
    }
}

// ---------- 每显示器缩放(未公开 CCD DPI API)----------
//
// Windows 没有公开的 per-display DPI 设置 API;但系统私有段存在未文档化调用
//(负值 DISPLAYCONFIG_DEVICE_INFO_TYPE,Win10 1703+ 实测可用):
//   GET_DPI_SCALE(-3):返回 min/当前/max 档位(相对"推荐档位"的步数)
//   SET_DPI_SCALE(-4):设置目标档位(相对步数),DisplayConfigSetDeviceInfo 立即生效
// 依据:lihas/windows-DPI-scaling-sample(DpiHelper.h/.cpp,逆向结构体断言
// GET 包 0x20 / SET 包 0x18 字节)+ DisplayMagician CCD.cs 同源定义。
// windows-rs 0.62 未提供这些绑定 → 手写 repr(C) 包,复用公开的
// DISPLAYCONFIG_DEVICE_INFO_HEADER 作为首字段(布局一致)。
// DPI 缩放是 source(显示输出)属性:adapterId/id 直接取自 path.sourceInfo,
// 无需注册表 PerDisplaySettings\<MonitorID> 换算。
//
// 实机验证(Win11,4K 主屏 + 原生竖屏便携屏):
// - GET_DPI_SCALE 正常返回(主屏档位 [100..350],当前 175%,推荐 150%),
//   与 WindowMetrics AppliedDPI=168(= 96×1.75)一致;
// - SET_DPI_SCALE 换档立即生效,GET 读回确认;
// - 注意 GetDpiForMonitor 对非 DPI-aware 进程(CLI/测试)返回虚拟化 96 DPI,
//   不可用于缩放展示 → scale_percent 优先取 GET_DPI_SCALE 的当前档位。

/// 未公开:读取 DPI 档位信息
const DISPLAYCONFIG_DEVICE_INFO_GET_DPI_SCALE: i32 = -3;
/// 未公开:设置 DPI 档位
const DISPLAYCONFIG_DEVICE_INFO_SET_DPI_SCALE: i32 = -4;

/// 系统相对档位映射的绝对百分比表(DpiVals;≤250% 步进 25%,之后 50%)。
/// 相对档位(步数)始终以"推荐档位"为原点,在本表中查绝对值。
const DPI_VALS: [u32; 12] = [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500];

/// GET_DPI_SCALE 请求包(header + min/当前/max 相对步数)
#[repr(C)]
struct DisplayConfigSourceDpiScaleGet {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    /// 最小档位(100%)相对推荐档位的步数(≤0)
    min_scale_rel: i32,
    /// 当前档位相对推荐档位的步数
    current_scale_rel: i32,
    /// 最大档位相对推荐档位的步数(≥0)
    max_scale_rel: i32,
}

/// SET_DPI_SCALE 请求包(header + 目标相对步数)
#[repr(C)]
struct DisplayConfigSourceDpiScaleSet {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    /// 目标档位相对推荐档位的步数
    scale_rel: i32,
}

/// 单台显示器的 DPI 档位信息(绝对百分比)。
struct DpiScaleInfo {
    /// 支持的全部档位(升序)
    tiers: Vec<u32>,
    /// 当前档位
    current: u32,
    /// 推荐档位(相对步数原点)
    recommended: u32,
}

/// 把 GET 结果(相对步数)解析为绝对档位(lihas DpiHelper 同一套换算)。
/// 最小档位恒为 100%(= 推荐档位往低 minScaleRel 步),完整档位表从 DPI_VALS[0] 起。
/// 表覆盖不足(异常大 maxScaleRel)时返回 None,调用方降级只读。
fn dpi_scale_from_rel(
    min_scale_rel: i32,
    current_scale_rel: i32,
    max_scale_rel: i32,
) -> Option<DpiScaleInfo> {
    if max_scale_rel < 0 {
        return None;
    }
    let min_abs = min_scale_rel.unsigned_abs() as usize;
    let max_abs = min_abs + max_scale_rel as usize;
    if max_abs >= DPI_VALS.len() {
        return None;
    }
    let recommended = DPI_VALS[min_abs];
    // 当前步数夹回 [min(100%), max](驱动偶发返回越界值,DpiHelper 同样做夹取)
    let cur = (min_abs as i32 + current_scale_rel).clamp(0, max_abs as i32) as usize;
    Some(DpiScaleInfo {
        tiers: DPI_VALS[..=max_abs].to_vec(),
        current: DPI_VALS[cur],
        recommended,
    })
}

// ---------- 显示器快照 ----------

/// Windows 单台显示器的原始枚举结果(GDI 名称 + CCD 接口路径 + 当前状态)。
#[derive(Clone, Debug, Default)]
struct WinDisplay {
    /// \\.\DISPLAY2
    gdi_name: String,
    /// \\?\DISPLAY#LTN0001#...#{monitor guid}(CCD 目标接口路径)
    iface_path: String,
    /// EDID 友好名称,如 "DELL S2722QC"
    edid_name: String,
    /// 当前方向下的分辨率
    w: i32,
    h: i32,
    refresh: u32,
    pos: (i32, i32),
    /// 0/90/180/270
    rotation: u32,
    primary: bool,
    /// 缩放百分比(96dpi = 100%)
    scale_percent: u32,
}

/// 把 Windows 原始枚举结果映射为跨平台 `Display`(无 FFI,便于单测)。
fn map_display(info: &WinDisplay, available_modes: Vec<Mode>) -> Display {
    let current_mode = if info.w > 0 && info.h > 0 {
        Some(Mode::new(info.w as u32, info.h as u32, info.refresh as f32))
    } else {
        None
    };
    let name = if info.edid_name.is_empty() {
        info.gdi_name.clone()
    } else {
        info.edid_name.clone()
    };
    // Windows 侧目前只拿得到 EDID 友好名(如 "DELL S2722QC"),拿不到
    // vendor/product/serial 三元组;因此预设在 Windows 上以 interface_path
    // (CCD 物理接口路径,唯一且稳定)作匹配键,edid_vendor / edid_serial 留空。
    let id = DisplayId {
        connector: info.gdi_name.clone(),
        edid_vendor: None,
        edid_product: Some(info.edid_name.clone()).filter(|value| !value.is_empty()),
        edid_serial: None,
        interface_path: Some(info.iface_path.clone()).filter(|value| !value.is_empty()),
    };
    Display {
        id,
        name,
        enabled: true,
        primary: info.primary,
        rotation: Rotation::from_degrees(info.rotation).unwrap_or(Rotation::R0),
        scale: info.scale_percent as f32 / 100.0,
        geometry: Geometry {
            x: info.pos.0,
            y: info.pos.1,
        },
        current_mode,
        available_modes,
    }
}

// ---------- 触控设备(Raw Input + Digimon) ----------
//
// 枚举有两条独立来源:
//   1) Raw Input(usagePage 0x0D,usage 1/4)给出 HID 接口路径与 VID/PID —— 身份真源;
//   2) Pointer API 给出每个触控设备当前的显示矩形 —— 只能用来推算"实际映射到哪块屏",
//      因为 Windows 不提供"当前绑定"的查询接口。
// 绑定真源是注册表 HKLM\SOFTWARE\Microsoft\Wisp\Pen\Digimon:
//   值名 = "20-" + 触控 HID 接口路径,值数据 = 显示器接口路径(均规范化成 `\\?\` 前缀)。
// 写注册表后必须 pnputil /restart-device 让 HID 栈重新读取,再重新枚举验证映射。

const DIGIMON_SUBKEY: PCWSTR = w!("SOFTWARE\\Microsoft\\Wisp\\Pen\\Digimon");

fn bytes_to_utf16_string(data: &[u8]) -> String {
    if data.len() < 2 {
        return String::new();
    }
    let u16s: Vec<u16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    from_wide(&u16s)
}

fn utf16_bytes(s: &str) -> Vec<u8> {
    let mut v: Vec<u8> = s.encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
    v.extend_from_slice(&[0, 0]); // NUL 终止
    v
}

fn hex_after(haystack: &str, marker: &str) -> String {
    let lower = haystack.to_ascii_lowercase();
    let Some(pos) = lower.find(marker) else {
        return String::new();
    };
    lower[pos + marker.len()..]
        .chars()
        .take_while(|c| c.is_ascii_hexdigit())
        .take(4)
        .collect()
}

/// 从 `VID_1D50&PID_8572` 解析出 (`"1d50"`, `"8572"`)。
/// 输出为小写、无前缀的十六进制串;缺失的段返回空串。
fn parse_vid_pid(vid_pid: &str) -> (String, String) {
    (hex_after(vid_pid, "vid_"), hex_after(vid_pid, "pid_"))
}

/// Raw Input 枚举出的触控 HID 设备(身份部分)。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RawTouch {
    /// 设备接口路径,保持 Raw Input 返回的原始形式(可能是 `\\?\` 或 `\??\`,
    /// 两种形式在 common 的路径助手与注册表匹配中均被统一处理)。
    iface: String,
    /// `VID_1D50&PID_8572`(可能为空)
    vid_pid: String,
    product: String,
}

/// Pointer API 给出的触控设备与实际显示矩形。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct PointerTouch {
    product: String,
    display_rect: RectI,
}

/// 整数矩形(避免在纯逻辑里依赖 Win32 `RECT`)。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct RectI {
    left: i64,
    top: i64,
    right: i64,
    bottom: i64,
}

impl RectI {
    fn from_rect(rect: RECT) -> Self {
        Self {
            left: rect.left as i64,
            top: rect.top as i64,
            right: rect.right as i64,
            bottom: rect.bottom as i64,
        }
    }
}

/// 显示器在虚拟桌面中的矩形,用于与 Pointer 设备矩形求交集。
#[derive(Clone, Debug, PartialEq, Eq)]
struct DisplayRect {
    /// GDI 名称(`\\.\DISPLAY1`)
    gdi_name: String,
    rect: RectI,
}

impl DisplayRect {
    /// 用 `Display.geometry` + 旋转后的当前分辨率构造;缺当前模式时无法判断,返回 None。
    fn from_display(display: &Display) -> Option<Self> {
        let mode = display.current_mode.as_ref()?;
        if mode.width == 0 || mode.height == 0 {
            return None;
        }
        let left = display.geometry.x as i64;
        let top = display.geometry.y as i64;
        Some(Self {
            gdi_name: display.id.connector.clone(),
            rect: RectI {
                left,
                top,
                right: left + mode.width as i64,
                bottom: top + mode.height as i64,
            },
        })
    }
}

/// 触控枚举的中间结果(纯数据,便于单测 `TouchInfo` → `TouchDevice` 映射)。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct TouchSnapshot {
    interface_path: String,
    vid_pid: String,
    product: String,
    /// Pointer 实际映射推算出的显示器 GDI 名
    current_display: Option<String>,
    /// Digimon 注册表中当前存的显示器接口路径
    digimon_value: Option<String>,
}

fn run_pnputil_restart(instance_id: &str) -> Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("pnputil")
        .args(["/restart-device", instance_id])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| CoreError::Platform(format!("pnputil 启动失败: {error}")))?;
    if !out.status.success() {
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(CoreError::Platform(format!(
            "pnputil /restart-device {instance_id} 失败(需要管理员权限): {} {}",
            stdout.trim(),
            stderr.trim()
        )));
    }
    Ok(())
}

/// 读取 Digimon 键下的全部值(name = `20-<触控接口路径>`,data = 显示器接口路径)。
/// 键不存在 = 没有任何绑定,返回空表。
fn digimon_values() -> Vec<(String, String)> {
    unsafe {
        let mut hkey = HKEY::default();
        let status = RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            DIGIMON_SUBKEY,
            None,
            KEY_READ,
            &mut hkey,
        );
        if status != ERROR_SUCCESS {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut index = 0u32;
        loop {
            let mut name_buf = [0u16; 1024];
            let mut name_len = name_buf.len() as u32;
            let mut kind = 0u32;
            let mut data_buf = [0u8; 8192];
            let mut data_len = data_buf.len() as u32;
            let status = RegEnumValueW(
                hkey,
                index,
                Some(PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                None,
                Some(&mut kind),
                Some(data_buf.as_mut_ptr()),
                Some(&mut data_len),
            );
            if status != ERROR_SUCCESS {
                break;
            }
            let name = from_wide(&name_buf[..name_len as usize]);
            let data = bytes_to_utf16_string(&data_buf[..(data_len as usize).min(data_buf.len())]);
            out.push((name, data));
            index += 1;
            // 防御:注册表枚举异常时不无限循环(实测绑定值远少于该上限)
            if index > 4096 {
                break;
            }
        }
        let _ = RegCloseKey(hkey);
        out
    }
}

/// 在现有 Digimon 值里找与该接口路径等价的精确值名(兼容 `\??\` 与 `\\?\` 两种前缀),
/// 写/删时复用该名称,避免产生重复绑定值。
fn existing_digimon_value_name(iface: &str) -> Option<String> {
    let target = normalize_iface_path(iface);
    digimon_values()
        .into_iter()
        .find(|(name, _)| {
            is_digimon_value_name(name)
                && normalize_iface_path(&name[DIGIMON_PREFIX.len()..]) == target
        })
        .map(|(name, _)| name)
}

/// 写入一条 Digimon 绑定(值名复用已有写法,值数据统一 `\\?\` 前缀)。
fn write_digimon_binding(iface: &str, monitor_iface: &str) -> Result<()> {
    let value_data = to_digimon_prefix(monitor_iface);
    unsafe {
        let mut hkey = HKEY::default();
        let status = RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            DIGIMON_SUBKEY,
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        );
        if status != ERROR_SUCCESS {
            return Err(CoreError::Platform(format!(
                "打开注册表 Digimon 键失败: {status:?}"
            )));
        }
        let value_name =
            existing_digimon_value_name(iface).unwrap_or_else(|| digimon_value_name(iface));
        let name_w = wide(&value_name);
        let data_bytes = utf16_bytes(&value_data);
        let status = RegSetValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            REG_SZ,
            Some(&data_bytes),
        );
        let _ = RegCloseKey(hkey);
        if status != ERROR_SUCCESS {
            return Err(CoreError::Platform(format!(
                "写入触控绑定值失败: {status:?}"
            )));
        }
        log::info!("已写入触控绑定值 {value_name} → {value_data}");
    }
    Ok(())
}

/// 删除该触控设备的 Digimon 绑定值。返回 `false` = 本来就没有绑定(无需重启设备)。
fn delete_digimon_binding(iface: &str) -> Result<bool> {
    unsafe {
        let mut hkey = HKEY::default();
        let status = RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            DIGIMON_SUBKEY,
            None,
            KEY_SET_VALUE,
            &mut hkey,
        );
        if status != ERROR_SUCCESS {
            return Err(CoreError::Platform(format!(
                "打开注册表 Digimon 键失败: {status:?}"
            )));
        }
        let value_name =
            existing_digimon_value_name(iface).unwrap_or_else(|| digimon_value_name(iface));
        let name_w = wide(&value_name);
        // 直接删除并据返回值判断,避免「先查询存在性」在小缓冲/长 REG_SZ 上误判。
        let status = RegDeleteValueW(hkey, PCWSTR(name_w.as_ptr()));
        let _ = RegCloseKey(hkey);
        match status {
            ERROR_SUCCESS => {
                log::info!("已删除触控绑定值 {value_name}");
                Ok(true)
            }
            windows::Win32::Foundation::ERROR_FILE_NOT_FOUND => {
                log::info!("该触控设备本就没有绑定值,无需解绑");
                Ok(false)
            }
            other => Err(CoreError::Platform(format!(
                "删除触控绑定值失败: {other:?}"
            ))),
        }
    }
}

/// 枚举 Raw Input 中的触控 HID 设备(仅 usagePage 0x0D 且 usage 为 1/4)。
unsafe fn rawinput_touch_devices() -> Result<Vec<RawTouch>> {
    let mut count = 0u32;
    let r = GetRawInputDeviceList(None, &mut count, size_of::<RAWINPUTDEVICELIST>() as u32);
    if r == u32::MAX {
        return Err(CoreError::Platform(format!(
            "GetRawInputDeviceList(计数)失败,错误码 {}",
            GetLastError().0
        )));
    }
    if count == 0 {
        return Ok(Vec::new());
    }
    let mut list = vec![RAWINPUTDEVICELIST::default(); count as usize];
    let r = GetRawInputDeviceList(
        Some(list.as_mut_ptr()),
        &mut count,
        size_of::<RAWINPUTDEVICELIST>() as u32,
    );
    if r == u32::MAX {
        return Err(CoreError::Platform(format!(
            "GetRawInputDeviceList 失败,错误码 {}",
            GetLastError().0
        )));
    }
    list.truncate(count as usize);

    let mut out = Vec::new();
    for item in list {
        let hdev = item.hDevice;
        if hdev.is_invalid() {
            continue;
        }
        let mut info = RID_DEVICE_INFO {
            cbSize: size_of::<RID_DEVICE_INFO>() as u32,
            ..Default::default()
        };
        let mut size = size_of::<RID_DEVICE_INFO>() as u32;
        let r = GetRawInputDeviceInfoW(
            Some(hdev),
            RIDI_DEVICEINFO,
            Some(&mut info as *mut _ as *mut std::ffi::c_void),
            &mut size,
        );
        if r == u32::MAX {
            continue;
        }
        if info.dwType != RIM_TYPEHID {
            continue;
        }
        let hid = unsafe { &info.Anonymous.hid };
        // 数字化板页(0x0D);1=通用数字板,4=触摸屏;排除笔(2)
        if hid.usUsagePage != 0x0D || !matches!(hid.usUsage, 1 | 4) {
            continue;
        }
        // 两段式调用:先取所需字符数,再取设备名
        let mut name_size = 0u32;
        let r = GetRawInputDeviceInfoW(Some(hdev), RIDI_DEVICENAME, None, &mut name_size);
        if r == u32::MAX || name_size == 0 {
            continue;
        }
        let mut name_buf = vec![0u16; name_size as usize];
        let r = GetRawInputDeviceInfoW(
            Some(hdev),
            RIDI_DEVICENAME,
            Some(name_buf.as_mut_ptr() as *mut std::ffi::c_void),
            &mut name_size,
        );
        if r == u32::MAX {
            continue;
        }
        let iface = from_wide(&name_buf);
        // 虚拟设备(如 RDP 的 VIRTUAL_DIGITIZER)不是物理触控屏:忽略
        if iface.to_ascii_uppercase().contains("VIRTUAL") {
            continue;
        }
        let vid_pid = vidpid_from_hid_path(&iface).unwrap_or_default();
        let product = registry_device_product(&iface);
        out.push(RawTouch {
            iface,
            vid_pid,
            product,
        });
    }
    Ok(out)
}

/// 从 HKLM\SYSTEM\CurrentControlSet\Enum\<instance> 读 FriendlyName/DeviceDesc。
fn registry_device_product(iface: &str) -> String {
    let instance = interface_path_to_instance_id(iface).replace('/', "\\");
    let subkey = wide(&format!("SYSTEM\\CurrentControlSet\\Enum\\{instance}"));
    unsafe {
        let mut hkey = HKEY::default();
        let status = RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            None,
            KEY_READ,
            &mut hkey,
        );
        if status != ERROR_SUCCESS {
            return String::new();
        }
        let mut product = String::new();
        for value_name in ["FriendlyName", "DeviceDesc"] {
            let vn = wide(value_name);
            let mut kind = REG_VALUE_TYPE(0);
            let mut data = [0u8; 2048];
            let mut data_len = data.len() as u32;
            let status = RegQueryValueExW(
                hkey,
                PCWSTR(vn.as_ptr()),
                None,
                Some(&mut kind),
                Some(data.as_mut_ptr()),
                Some(&mut data_len),
            );
            if status == ERROR_SUCCESS && data_len >= 2 {
                let mut s = bytes_to_utf16_string(&data[..data_len as usize]);
                // DeviceDesc 常形如 "@oem.inf,%devname%;中文描述",取最后一个 ';' 之后
                if let Some(pos) = s.rfind(';') {
                    s = s[pos + 1..].to_string();
                }
                if !s.is_empty() && !s.starts_with('@') && !s.starts_with('%') {
                    product = s;
                    break;
                }
            }
        }
        let _ = RegCloseKey(hkey);
        product
    }
}

/// 枚举 Pointer API 中的触控设备及其实测显示矩形。
/// 失败只影响"实际映射"的推算,不影响 Raw Input 身份枚举,由调用方降级。
fn pointer_touch_devices() -> Result<Vec<PointerTouch>> {
    unsafe {
        let mut count = 0u32;
        GetPointerDevices(&mut count, None).map_err(|error| {
            CoreError::Platform(format!("GetPointerDevices(计数)失败: {error}"))
        })?;
        if count == 0 {
            return Ok(Vec::new());
        }
        let mut arr = vec![POINTER_DEVICE_INFO::default(); count as usize];
        GetPointerDevices(&mut count, Some(arr.as_mut_ptr()))
            .map_err(|error| CoreError::Platform(format!("GetPointerDevices 失败: {error}")))?;
        arr.truncate(count as usize);
        let mut out = Vec::new();
        for info in &arr {
            if info.pointerDeviceType != POINTER_DEVICE_TYPE_TOUCH {
                continue;
            }
            let product = from_wide(&info.productString);
            if product.to_ascii_uppercase().contains("VIRTUAL") {
                continue;
            }
            let mut prect = RECT::default();
            let mut drect = RECT::default();
            if GetPointerDeviceRects(info.device, &mut prect, &mut drect).is_err() {
                // 单个设备取矩形失败不影响其他设备,只是无法推算其实际映射
                log::debug!("GetPointerDeviceRects({product}) 失败,跳过实际映射推算");
                continue;
            }
            out.push(PointerTouch {
                product: product.trim().to_string(),
                display_rect: RectI::from_rect(drect),
            });
        }
        Ok(out)
    }
}

/// 找与 Pointer 设备矩形交集面积最大的显示器 GDI 名。
fn best_display_for_rect(displays: &[DisplayRect], rect: &RectI) -> Option<String> {
    let mut best: Option<(&DisplayRect, i64)> = None;
    for display in displays {
        let d = &display.rect;
        let ix = rect.right.min(d.right) - rect.left.max(d.left);
        let iy = rect.bottom.min(d.bottom) - rect.top.max(d.top);
        if ix > 0 && iy > 0 {
            let area = ix * iy;
            if best.map(|(_, a)| area > a).unwrap_or(true) {
                best = Some((display, area));
            }
        }
    }
    best.map(|(display, _)| display.gdi_name.clone())
}

/// 按产品名把 Raw Input 设备配对到 Pointer 设备;仅有一个 Pointer 设备时直接配对。
fn pointer_for<'a>(raw: &RawTouch, pointers: &'a [PointerTouch]) -> Option<&'a PointerTouch> {
    let product_lower = raw.product.to_ascii_lowercase();
    pointers
        .iter()
        .find(|p| {
            let p = p.product.to_ascii_lowercase();
            p == product_lower
                || (!p.is_empty()
                    && !product_lower.is_empty()
                    && (p.contains(&product_lower) || product_lower.contains(&p)))
        })
        .or_else(|| {
            // 单触控屏启发式:Pointer 侧只有一个真实触控设备 → 直接配对
            if pointers.len() == 1 {
                pointers.first()
            } else {
                None
            }
        })
}

/// 合并两条枚举来源与注册表现值(纯逻辑,便于用 fixture 单测)。
fn merge_touch_snapshots(
    raw: Vec<RawTouch>,
    pointers: Vec<PointerTouch>,
    display_rects: &[DisplayRect],
    digimon: &[(String, String)],
) -> Vec<TouchSnapshot> {
    let mut out = Vec::with_capacity(raw.len());
    for rt in raw {
        // 当前实际映射:按产品名匹配 Pointer 设备 → 与显示器矩形求最大交集
        let current_display = pointer_for(&rt, &pointers)
            .and_then(|p| best_display_for_rect(display_rects, &p.display_rect));
        // Digimon 注册表现值:值名去掉 "20-" 后与设备接口路径等价
        let iface_norm = normalize_iface_path(&rt.iface);
        let digimon_value = digimon
            .iter()
            .find(|(name, _)| {
                is_digimon_value_name(name)
                    && normalize_iface_path(&name[DIGIMON_PREFIX.len()..]) == iface_norm
            })
            .map(|(_, data)| data.clone());
        out.push(TouchSnapshot {
            interface_path: rt.iface,
            vid_pid: rt.vid_pid,
            product: rt.product,
            current_display,
            digimon_value,
        });
    }
    out
}

/// 把触控枚举结果映射为跨平台 `TouchDevice`(无 FFI,便于单测)。
fn map_touch_device(info: &TouchSnapshot, displays: &[Display]) -> TouchDevice {
    let (vendor_id, product_id) = parse_vid_pid(&info.vid_pid);
    // 注册表值优先:它是系统实际生效的绑定声明;
    // Pointer 推算只在没有注册表值时兜底(设备刚重启/映射未刷新时可能为空)。
    let by_registry = info.digimon_value.as_deref().and_then(|value| {
        displays
            .iter()
            .find(|display| {
                display
                    .id
                    .interface_path
                    .as_deref()
                    .is_some_and(|path| paths_equal(path, value))
            })
            .map(|display| display.id.clone())
    });
    let by_position = info.current_display.as_deref().and_then(|gdi| {
        displays
            .iter()
            .find(|display| display.id.connector.eq_ignore_ascii_case(gdi))
            .map(|display| display.id.clone())
    });
    TouchDevice {
        id: TouchDeviceId {
            vendor_id,
            product_id,
            name: info.product.clone(),
            path: Some(info.interface_path.clone()).filter(|path| !path.is_empty()),
        },
        bound_display: by_registry.or(by_position),
        // 注册表已声明绑定、但 Pointer 实际映射尚未刷新 → 设备可能仍在重启。
        pending_verify: info.digimon_value.is_some() && info.current_display.is_none(),
    }
}

/// 过滤 VHF 虚拟触控设备:VID/PID 为空且路径含 "VHF"。
/// 这类设备是系统虚拟层,不是真实触控屏,不应参与绑定。
fn is_virtual_touch(device: &TouchDevice) -> bool {
    device.id.vendor_id.is_empty()
        && device.id.product_id.is_empty()
        && device
            .id
            .path
            .as_deref()
            .is_some_and(|path| path.to_ascii_uppercase().contains("VHF"))
}

impl WindowsPlatform {
    /// 枚举活动显示器(CCD + GDI),按位置排序。
    fn enumerate_displays(&self) -> Result<Vec<WinDisplay>> {
        unsafe {
            let (paths, _modes) = query_ccd_paths()?;
            let primary = primary_gdi();
            let mut out = Vec::new();
            for path in &paths {
                let Some(gdi) = ccd_source_gdi(path) else {
                    continue;
                };
                let (edid, iface, rotation) =
                    ccd_target_info(path).unwrap_or_else(|| (String::new(), String::new(), 0));
                let dm = current_devmode(&gdi).unwrap_or_default();
                let pos = dm.Anonymous1.Anonymous2.dmPosition;
                let mut info = WinDisplay {
                    gdi_name: gdi.clone(),
                    iface_path: iface,
                    edid_name: edid.trim_end_matches('\0').trim().to_string(),
                    w: dm.dmPelsWidth as i32,
                    h: dm.dmPelsHeight as i32,
                    refresh: dm.dmDisplayFrequency,
                    pos: (pos.x, pos.y),
                    rotation,
                    primary: gdi == primary,
                    scale_percent: 100,
                };
                // 缩放值优先取 CCD GET_DPI_SCALE 的当前档位:它不依赖进程 DPI awareness,
                // 而 GetDpiForMonitor 对非 DPI-aware 进程(如 CLI 模式)会虚拟化成 96 DPI,
                // 导致所有屏都显示 100%(实机已复现)。
                info.scale_percent = match self.dpi_scale_get(&gdi) {
                    Ok(Some(dpi)) => dpi.current,
                    _ => dpi_percent(&info),
                };
                out.push(info);
            }
            out.sort_by_key(|d| (d.pos.0, d.pos.1));
            Ok(out)
        }
    }

    /// 在活动路径中找指定 GDI 显示器的 source(adapterId + sourceId)。
    /// DPI 缩放是 source 属性,GET/SET 包均携带该标识。
    unsafe fn dpi_scale_source(&self, gdi: &str) -> Result<(LUID, u32)> {
        let (paths, _modes) = query_ccd_paths()?;
        for path in &paths {
            if let Some(src_gdi) = ccd_source_gdi(path) {
                if src_gdi.eq_ignore_ascii_case(gdi) {
                    return Ok((path.sourceInfo.adapterId, path.sourceInfo.id));
                }
            }
        }
        Err(CoreError::NotFound(format!("CCD 中找不到 {gdi} 的路径")))
    }

    /// 读取 DPI 档位信息;未公开 API 被驱动/系统拒绝时返回 Ok(None)
    /// (按 trait 语义降级为"平台不可改",UI 只读展示)。
    fn dpi_scale_get(&self, gdi: &str) -> Result<Option<DpiScaleInfo>> {
        let (adapter_id, id) = unsafe { self.dpi_scale_source(gdi)? };
        let mut packet = DisplayConfigSourceDpiScaleGet {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(DISPLAYCONFIG_DEVICE_INFO_GET_DPI_SCALE),
                size: size_of::<DisplayConfigSourceDpiScaleGet>() as u32,
                adapterId: adapter_id,
                id,
            },
            min_scale_rel: 0,
            current_scale_rel: 0,
            max_scale_rel: 0,
        };
        // 结构体布局与逆向结论一致(见 DpiHelper.cpp 的 assert);不符说明系统已改格式
        debug_assert_eq!(size_of::<DisplayConfigSourceDpiScaleGet>(), 0x20);
        let ret = unsafe { DisplayConfigGetDeviceInfo(&mut packet.header) };
        if ret != 0 {
            // 老系统/驱动不支持属正常情况(每次刷新都会调用),静默降级
            return Ok(None);
        }
        Ok(dpi_scale_from_rel(
            packet.min_scale_rel,
            packet.current_scale_rel,
            packet.max_scale_rel,
        ))
    }

    /// 设置缩放档位(百分比)。档位不在系统支持范围内时返回结构化错误。
    fn set_scale_percent(&self, gdi: &str, percent: u32) -> Result<()> {
        let Some(info) = self.dpi_scale_get(gdi)? else {
            return Err(CoreError::Unsupported(format!(
                "{gdi} 的系统不支持读取缩放档位,无法修改缩放"
            )));
        };
        if !info.tiers.contains(&percent) {
            return Err(CoreError::Invalid(format!(
                "缩放 {percent}% 不在支持档位 {:?} 内",
                info.tiers
            )));
        }
        if percent == info.current {
            return Ok(()); // 已是目标档位
        }
        let Some(idx_target) = DPI_VALS.iter().position(|v| *v == percent) else {
            return Err(CoreError::Invalid(format!("未知缩放档位 {percent}%")));
        };
        let Some(idx_recommended) = DPI_VALS.iter().position(|v| *v == info.recommended) else {
            return Err(CoreError::Platform(format!(
                "推荐档位 {} 不在档位表内",
                info.recommended
            )));
        };
        let (adapter_id, id) = unsafe { self.dpi_scale_source(gdi)? };
        let packet = DisplayConfigSourceDpiScaleSet {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(DISPLAYCONFIG_DEVICE_INFO_SET_DPI_SCALE),
                size: size_of::<DisplayConfigSourceDpiScaleSet>() as u32,
                adapterId: adapter_id,
                id,
            },
            scale_rel: (idx_target - idx_recommended) as i32,
        };
        debug_assert_eq!(size_of::<DisplayConfigSourceDpiScaleSet>(), 0x18);
        // 立即生效,无需额外刷新调用(lihas DpiHelper / DisplayMagician 同款调用序列)
        let ret = unsafe { DisplayConfigSetDeviceInfo(&packet.header) };
        if ret != 0 {
            return Err(CoreError::Platform(format!(
                "SET_DPI_SCALE({gdi} → {percent}%) 失败,错误码 {ret}"
            )));
        }
        log::info!("已设置 {gdi} 缩放 {percent}%");
        Ok(())
    }

    /// 回退旋转路径:直接改 CCD path 的 rotation + 调整 source mode 宽高。
    fn set_rotation_ccd(&self, gdi: &str, rotation: u32) -> Result<()> {
        unsafe {
            let (mut paths, mut modes) = query_ccd_paths()?;
            let rot = match rotation {
                0 => DISPLAYCONFIG_ROTATION_IDENTITY,
                90 => DISPLAYCONFIG_ROTATION_ROTATE90,
                180 => DISPLAYCONFIG_ROTATION_ROTATE180,
                _ => DISPLAYCONFIG_ROTATION_ROTATE270,
            };
            let mut found = false;
            for path in &mut paths {
                let Some(src_gdi) = ccd_source_gdi(path) else {
                    continue;
                };
                if !src_gdi.eq_ignore_ascii_case(gdi) {
                    continue;
                }
                found = true;
                let cur_rot_code = path.targetInfo.rotation.0; // 1/2/3/4 = 0/90/180/270
                path.targetInfo.rotation = rot;
                // 只改本路径对应的 source mode;宽高换算与 ChangeDisplaySettings 同一套规则
                for mode in &mut modes {
                    if mode.infoType != DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE {
                        continue;
                    }
                    if mode.adapterId != path.sourceInfo.adapterId || mode.id != path.sourceInfo.id
                    {
                        continue;
                    }
                    let source = &mut mode.Anonymous.sourceMode;
                    if source.width == 0 || source.height == 0 {
                        continue;
                    }
                    let (sw, sh) = (source.width, source.height);
                    let (native_w, native_h) = if cur_rot_code == 2 || cur_rot_code == 4 {
                        (sh, sw)
                    } else {
                        (sw, sh)
                    };
                    let (nw, nh) = if rotation == 90 || rotation == 270 {
                        (native_h, native_w)
                    } else {
                        (native_w, native_h)
                    };
                    source.width = nw;
                    source.height = nh;
                    if source.pixelFormat.0 == 0 {
                        source.pixelFormat = DISPLAYCONFIG_PIXELFORMAT_32BPP;
                    }
                }
                break;
            }
            if !found {
                return Err(CoreError::NotFound(format!("CCD 中找不到 {gdi} 的路径")));
            }
            let err = SetDisplayConfig(
                Some(&paths),
                Some(&modes),
                SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_SAVE_TO_DATABASE,
            );
            if err != 0 {
                return Err(CoreError::Platform(format!(
                    "SetDisplayConfig 失败,错误码 {err}"
                )));
            }
            Ok(())
        }
    }

    /// 布局主路径:多屏几何修改的标准序列(MSDN "Changing Display Geometry" 样例)——
    /// 对每个目标屏改 dmPosition 后以 CDS_UPDATEREGISTRY | CDS_NORESET 入队(只写注册表
    /// 不立即生效),最后以 NULL 设备名 + NULL DEVMODE 调一次触发全部显示器同时生效。
    /// 只提交列出屏的 DEVMODE,未列出的屏不在批次里,位置不受影响。
    fn apply_layout_gdi(&self, positions: &[(String, (i32, i32))]) -> Result<()> {
        unsafe {
            let mut queued = 0usize;
            let mut last_err: Option<CoreError> = None;
            for (gdi, (x, y)) in positions {
                let Ok(mut dm) = current_devmode(gdi) else {
                    last_err = Some(CoreError::Platform(format!("读取 {gdi} 当前模式失败")));
                    continue;
                };
                dm.dmFields |= DM_POSITION;
                dm.Anonymous1.Anonymous2.dmPosition = POINTL { x: *x, y: *y };
                let gdi_w = wide(gdi);
                let r = ChangeDisplaySettingsExW(
                    PCWSTR(gdi_w.as_ptr()),
                    Some(&dm),
                    None,
                    CDS_UPDATEREGISTRY | CDS_NORESET,
                    None,
                );
                if r == DISP_CHANGE_SUCCESSFUL {
                    queued += 1;
                } else {
                    last_err = Some(disp_change_error(r, &format!("移动 {gdi} 到 ({x},{y})")));
                }
            }
            if queued == 0 {
                return Err(last_err.unwrap_or_else(|| {
                    CoreError::Platform("没有任何显示器位置被系统接受".to_string())
                }));
            }
            // 触发整体生效:dwFlags = 0(此调用不接受 DEVMODE,仅应用已入队的注册表变更)
            let r = ChangeDisplaySettingsExW(PCWSTR::null(), None, None, CDS_TYPE(0), None);
            if r != DISP_CHANGE_SUCCESSFUL {
                return Err(last_err.unwrap_or_else(|| disp_change_error(r, "应用显示器布局")));
            }
            if let Some(e) = last_err {
                // 部分入队失败:已生效的部分保持,但整体按失败处理交由上层回退/提示
                return Err(CoreError::Platform(format!("部分显示器移动失败: {e}")));
            }
            Ok(())
        }
    }

    /// 布局回退路径:直接改 CCD source mode 的 position 后 SetDisplayConfig 一次性应用
    /// (与 set_rotation_ccd 同一套路径/mode 遍历写法;未改动的 path/mode 原样提交,
    /// 其余屏不受影响)。
    fn apply_layout_ccd(&self, positions: &[(String, (i32, i32))]) -> Result<()> {
        unsafe {
            let (paths, mut modes) = query_ccd_paths()?;
            for (gdi, (x, y)) in positions {
                let Some(path) = paths
                    .iter()
                    .find(|p| ccd_source_gdi(p).is_some_and(|g| g.eq_ignore_ascii_case(gdi)))
                else {
                    return Err(CoreError::NotFound(format!("CCD 中找不到 {gdi} 的路径")));
                };
                let mut moved = false;
                for mode in &mut modes {
                    if mode.infoType != DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE {
                        continue;
                    }
                    if mode.adapterId != path.sourceInfo.adapterId || mode.id != path.sourceInfo.id
                    {
                        continue;
                    }
                    mode.Anonymous.sourceMode.position = POINTL { x: *x, y: *y };
                    moved = true;
                    break;
                }
                if !moved {
                    return Err(CoreError::Platform(format!(
                        "CCD 中找不到 {gdi} 的 source mode"
                    )));
                }
            }
            let err = SetDisplayConfig(
                Some(&paths),
                Some(&modes),
                SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_SAVE_TO_DATABASE,
            );
            if err != 0 {
                return Err(CoreError::Platform(format!(
                    "SetDisplayConfig(布局) 失败,错误码 {err}"
                )));
            }
            Ok(())
        }
    }

    /// 布局入口:优先 GDI 批量提交,失败回退 CCD。空列表 = 不动。
    fn apply_layout_positions(&self, positions: &[(String, (i32, i32))]) -> Result<()> {
        if positions.is_empty() {
            return Ok(());
        }
        match self.apply_layout_gdi(positions) {
            Ok(()) => Ok(()),
            Err(e) => {
                log::warn!("ChangeDisplaySettingsEx 批量布局失败({e}),回退 SetDisplayConfig…");
                self.apply_layout_ccd(positions)
            }
        }
    }
}

// ---------- Platform impl ----------

impl Platform for WindowsPlatform {
    fn capabilities(&self) -> Capabilities {
        let mut capabilities = Capabilities::unsupported();
        capabilities.displays = Access::ReadWrite;
        capabilities.modes = Access::ReadWrite;
        capabilities.rotation = Access::ReadWrite;
        capabilities.scale = Access::ReadWrite;
        capabilities.primary = Access::ReadWrite;
        capabilities.layout = Access::ReadWrite;
        capabilities.touch_binding = Access::ReadWrite;
        // 自动修复流程本身在 M7 落地;能力位表示平台具备"校验并重放绑定"的手段
        // (写注册表 + 重启 HID + 重新枚举验证)。
        capabilities.touch_auto_repair = Access::ReadWrite;
        // 热键在 M8 落地(固定默认组合);自启在 M2c 落地(schtasks 计划任务)。
        capabilities.hotkeys = Access::ReadWrite;
        capabilities.autostart = Access::ReadWrite;
        capabilities.notes = vec![
            "写入触控绑定需要管理员权限".to_string(),
            "绑定/解绑会重启 HID 设备,约 1.5 秒内触控不可用".to_string(),
            "全局热键为固定默认值,暂不支持自定义".to_string(),
            "开机自启通过计划任务注册,创建时需要管理员权限".to_string(),
        ];
        capabilities
    }

    fn list_displays(&self) -> Result<Vec<Display>> {
        let raw = self.enumerate_displays()?;
        let mut out = Vec::with_capacity(raw.len());
        for info in &raw {
            let modes = match self.list_modes(&DisplayId::from_connector(info.gdi_name.clone())) {
                Ok(modes) => modes,
                Err(error) => {
                    // 模式枚举失败不影响显示器本身的可读性:降级为空表
                    log::warn!("枚举 {} 可用模式失败: {error}", info.gdi_name);
                    Vec::new()
                }
            };
            out.push(map_display(info, modes));
        }
        Ok(out)
    }

    fn list_modes(&self, id: &DisplayId) -> Result<Vec<Mode>> {
        let gdi = id.connector.as_str();
        // 枚举所有模式:iModeNum 从 0 递增直到返回 false(ENUM_CURRENT_SETTINGS = u32::MAX,
        // 不会撞上);枚举值即当前旋转方向下的显示宽高,与 Display.current_mode、
        // set_mode 的入参同一坐标系。
        unsafe {
            let gdi_w = wide(gdi);
            let mut out = Vec::new();
            let mut index = 0u32;
            loop {
                let mut dm = DEVMODEW {
                    dmSize: size_of::<DEVMODEW>() as u16,
                    ..Default::default()
                };
                let ok = EnumDisplaySettingsExW(
                    PCWSTR(gdi_w.as_ptr()),
                    ENUM_DISPLAY_SETTINGS_MODE(index),
                    &mut dm,
                    ENUM_DISPLAY_SETTINGS_FLAGS(0),
                );
                if !ok.as_bool() {
                    break;
                }
                if dm.dmPelsWidth > 0 && dm.dmPelsHeight > 0 && dm.dmDisplayFrequency > 0 {
                    out.push(Mode::new(
                        dm.dmPelsWidth,
                        dm.dmPelsHeight,
                        dm.dmDisplayFrequency as f32,
                    ));
                }
                index += 1;
                // 防御:驱动异常时枚举可能不复位,避免死循环(实测单屏模式数 < 200)
                if index > 4096 {
                    log::warn!("list_modes({gdi}) 枚举超过 4096 项,提前终止");
                    break;
                }
            }
            out.sort_by_key(|m| (m.width, m.height, m.refresh_hz as u32));
            out.dedup();
            Ok(out)
        }
    }

    fn set_mode(&self, id: &DisplayId, mode: &Mode) -> Result<()> {
        let gdi = id.connector.as_str();
        let refresh = mode.refresh_hz.max(0.0).round() as u32;
        unsafe {
            // 在当前 DEVMODE 上只改分辨率/刷新率:dmDisplayOrientation(旋转)与
            // dmPosition(位置)字段原样保留,不会丢旋转/排列。
            let mut dm = current_devmode(gdi)?;
            dm.dmFields |= DM_PELSWIDTH | DM_PELSHEIGHT;
            dm.dmPelsWidth = mode.width;
            dm.dmPelsHeight = mode.height;
            if refresh > 0 {
                dm.dmFields |= DM_DISPLAYFREQUENCY;
                dm.dmDisplayFrequency = refresh;
            } // refresh == 0 = 保持当前刷新率(只换分辨率)
            let gdi_w = wide(gdi);
            let r = ChangeDisplaySettingsExW(
                PCWSTR(gdi_w.as_ptr()),
                Some(&dm),
                None,
                CDS_UPDATEREGISTRY,
                None,
            );
            if r != DISP_CHANGE_SUCCESSFUL {
                return Err(disp_change_error(
                    r,
                    &format!("设置 {gdi} 模式 {}x{}@{}", mode.width, mode.height, refresh),
                ));
            }
            log::info!(
                "已设置 {gdi} 模式 {}x{}@{refresh}(旋转/位置保持不变)",
                mode.width,
                mode.height
            );
            Ok(())
        }
    }

    fn set_rotation(&self, id: &DisplayId, rotation: Rotation) -> Result<()> {
        let gdi = id.connector.as_str();
        let degrees = rotation.degrees();
        unsafe {
            let mut dm = current_devmode(gdi)?;
            // 面板物理分辨率(DMDO_DEFAULT 下)与目标模式宽高:
            // 原生竖屏面板(如 1080x2160 的 tv)在 90/270 方向显示为横向,不能假设 0° = 横向。
            let cur_orient = dm.Anonymous1.Anonymous2.dmDisplayOrientation.0; // 0/1/2/3
            let (cw, ch) = (dm.dmPelsWidth, dm.dmPelsHeight);
            let (native_w, native_h) = if cur_orient == 1 || cur_orient == 3 {
                (ch, cw)
            } else {
                (cw, ch)
            };
            let (new_w, new_h) = if degrees == 90 || degrees == 270 {
                (native_h, native_w)
            } else {
                (native_w, native_h)
            };
            dm.dmFields |= DM_DISPLAYORIENTATION | DM_PELSWIDTH | DM_PELSHEIGHT;
            dm.Anonymous1.Anonymous2.dmDisplayOrientation = match degrees {
                0 => DMDO_DEFAULT,
                90 => DMDO_90,
                180 => DMDO_180,
                _ => DMDO_270,
            };
            dm.dmPelsWidth = new_w;
            dm.dmPelsHeight = new_h;
            let gdi_w = wide(gdi);
            let r = ChangeDisplaySettingsExW(
                PCWSTR(gdi_w.as_ptr()),
                Some(&dm),
                None,
                CDS_UPDATEREGISTRY,
                None,
            );
            if r == DISP_CHANGE_SUCCESSFUL {
                return Ok(());
            }
            log::warn!("ChangeDisplaySettingsEx 返回 {r:?},回退 SetDisplayConfig…");
            self.set_rotation_ccd(gdi, degrees)
        }
    }

    fn list_scale_options(&self, id: &DisplayId) -> Result<Vec<f32>> {
        // Ok(None) = 未公开 API 被老系统/驱动拒绝 → 返回空表,UI 只读展示当前值。
        Ok(self
            .dpi_scale_get(&id.connector)?
            .map(|info| {
                info.tiers
                    .iter()
                    .map(|percent| *percent as f32 / 100.0)
                    .collect()
            })
            .unwrap_or_default())
    }

    fn set_scale(&self, id: &DisplayId, scale: f32) -> Result<()> {
        if !scale.is_finite() || scale <= 0.0 {
            return Err(CoreError::Invalid(format!("非法缩放倍率 {scale}")));
        }
        let percent = (scale * 100.0).round() as u32;
        self.set_scale_percent(&id.connector, percent)
    }

    fn set_primary(&self, id: &DisplayId) -> Result<()> {
        // 主屏 = 位于 (0,0) 的显示器。把目标屏移到 (0,0),其余屏按相同位移整体平移,
        // 保持相对布局(复用 apply_layout 的批量应用路径)。
        let displays = self.list_displays()?;
        let target = displays
            .iter()
            .find(|d| d.id.connector == id.connector)
            .ok_or_else(|| CoreError::NotFound(format!("找不到显示器 {}", id.connector)))?;
        if target.geometry == (Geometry { x: 0, y: 0 }) {
            return Ok(()); // 已是主屏
        }
        let (dx, dy) = (-target.geometry.x, -target.geometry.y);
        let positions: Vec<(DisplayId, (i32, i32))> = displays
            .iter()
            .map(|display| {
                (
                    display.id.clone(),
                    (display.geometry.x + dx, display.geometry.y + dy),
                )
            })
            .collect();
        self.apply_layout(&positions)
            .map_err(|e| CoreError::Platform(format!("设置主屏失败: {e}")))
    }

    fn apply_layout(&self, positions: &[(DisplayId, (i32, i32))]) -> Result<()> {
        let mapped: Vec<(String, (i32, i32))> = positions
            .iter()
            .map(|(id, pos)| (id.connector.clone(), *pos))
            .collect();
        self.apply_layout_positions(&mapped)
    }

    fn list_touch(&self) -> Result<Vec<TouchDevice>> {
        let raw = unsafe { rawinput_touch_devices()? };
        // 没有任何 Raw Input 触控设备是合法状态(台式机常见):返回空表而不是错误。
        if raw.is_empty() {
            return Ok(Vec::new());
        }
        let pointers = pointer_touch_devices().unwrap_or_else(|error| {
            log::warn!("Pointer 设备枚举失败({error}),绑定状态仅依据注册表");
            Vec::new()
        });
        let displays = self.list_displays()?;
        let display_rects: Vec<DisplayRect> = displays
            .iter()
            .filter_map(DisplayRect::from_display)
            .collect();
        let digimon = digimon_values();

        let snapshots = merge_touch_snapshots(raw, pointers, &display_rects, &digimon);
        Ok(snapshots
            .iter()
            .map(|snapshot| map_touch_device(snapshot, &displays))
            .filter(|device| !is_virtual_touch(device))
            .collect())
    }

    fn bind_touch(&self, device: &TouchDeviceId, display: &DisplayId) -> Result<()> {
        let iface = device
            .path
            .as_deref()
            .filter(|path| !path.is_empty())
            .ok_or_else(|| CoreError::Invalid("触控设备缺少接口路径,无法绑定".to_string()))?;
        let monitor_iface = display
            .interface_path
            .as_deref()
            .filter(|path| !path.is_empty())
            .ok_or_else(|| {
                CoreError::Invalid(format!(
                    "显示器 {} 缺少接口路径,无法作为绑定目标",
                    display.connector
                ))
            })?;
        if !self.is_elevated() {
            return Err(CoreError::PermissionDenied(
                "需要管理员权限(写注册表并重启触控设备)。请以管理员身份重新启动 Display Rig"
                    .to_string(),
            ));
        }
        write_digimon_binding(iface, monitor_iface)?;
        run_pnputil_restart(&interface_path_to_instance_id(iface))?;
        std::thread::sleep(Duration::from_millis(1500));
        // 验证:重新枚举,确认注册表值已落到目标显示器
        let iface_norm = normalize_iface_path(iface);
        let target_norm = normalize_iface_path(monitor_iface);
        let touches = self.list_touch()?;
        let Some(touch) = touches.iter().find(|touch| {
            touch
                .id
                .path
                .as_deref()
                .is_some_and(|path| normalize_iface_path(path) == iface_norm)
        }) else {
            return Err(CoreError::Platform(
                "绑定值已写入,但重启后未找到该触控设备".to_string(),
            ));
        };
        let bound_norm = touch
            .bound_display
            .as_ref()
            .and_then(|bound| bound.interface_path.as_deref())
            .map(normalize_iface_path);
        if bound_norm.as_deref() == Some(target_norm.as_str()) {
            log::info!(
                "触控绑定验证通过: {} → {}",
                touch.id.name,
                display.connector
            );
            return Ok(());
        }
        Err(CoreError::Platform(format!(
            "绑定值已写入但验证未通过(当前绑定 {:?})",
            touch
                .bound_display
                .as_ref()
                .map(|bound| bound.connector.clone())
        )))
    }

    fn unbind_touch(&self, device: &TouchDeviceId) -> Result<()> {
        let iface = device
            .path
            .as_deref()
            .filter(|path| !path.is_empty())
            .ok_or_else(|| CoreError::Invalid("触控设备缺少接口路径,无法解绑".to_string()))?;
        if !self.is_elevated() {
            return Err(CoreError::PermissionDenied(
                "需要管理员权限(删除注册表值并重启触控设备)。请以管理员身份重新启动 Display Rig"
                    .to_string(),
            ));
        }
        if !delete_digimon_binding(iface)? {
            return Ok(()); // 本来就没有绑定值,无需重启设备
        }
        run_pnputil_restart(&interface_path_to_instance_id(iface))?;
        std::thread::sleep(Duration::from_millis(1200));
        Ok(())
    }

    fn is_elevated(&self) -> bool {
        unsafe { IsUserAnAdmin().as_bool() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_display() -> WinDisplay {
        WinDisplay {
            gdi_name: "\\\\.\\DISPLAY1".to_string(),
            iface_path:
                "\\\\?\\DISPLAY#DELA1B2#5&36cc228&3&UID769#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}"
                    .to_string(),
            edid_name: "DELL S2722QC".to_string(),
            w: 2560,
            h: 1440,
            refresh: 60,
            pos: (0, 0),
            rotation: 90,
            primary: true,
            scale_percent: 150,
        }
    }

    #[test]
    fn maps_display_identity_rotation_and_scale() {
        let modes = vec![Mode::new(2560, 1440, 60.0), Mode::new(1920, 1080, 60.0)];
        let display = map_display(&sample_display(), modes.clone());

        assert_eq!(display.id.connector, "\\\\.\\DISPLAY1");
        assert_eq!(display.name, "DELL S2722QC");
        assert_eq!(
            display.id.interface_path.as_deref(),
            Some(
                "\\\\?\\DISPLAY#DELA1B2#5&36cc228&3&UID769#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}"
            )
        );
        // Windows 侧暂无 vendor/serial:以 interface_path 作为稳定匹配键
        assert_eq!(display.id.edid_vendor, None);
        assert_eq!(display.id.edid_serial, None);
        assert_eq!(display.id.edid_product.as_deref(), Some("DELL S2722QC"));
        assert_eq!(display.rotation, Rotation::R90);
        assert_eq!(display.scale, 1.5);
        assert_eq!(display.geometry, Geometry { x: 0, y: 0 });
        assert!(display.primary);
        assert_eq!(display.current_mode, Some(Mode::new(2560, 1440, 60.0)));
        assert_eq!(display.available_modes, modes);
    }

    #[test]
    fn missing_edid_name_falls_back_to_gdi_name() {
        let mut info = sample_display();
        info.edid_name = String::new();
        info.iface_path = String::new();
        info.rotation = 0;
        let display = map_display(&info, Vec::new());

        assert_eq!(display.name, "\\\\.\\DISPLAY1");
        assert_eq!(display.id.edid_product, None);
        assert_eq!(display.id.interface_path, None);
        assert_eq!(display.rotation, Rotation::R0);
        assert!(display.available_modes.is_empty());
    }

    #[test]
    fn unknown_rotation_code_degrades_to_zero() {
        let mut info = sample_display();
        info.rotation = 45;
        assert_eq!(map_display(&info, Vec::new()).rotation, Rotation::R0);
    }

    #[test]
    fn dpi_rel_steps_map_to_absolute_tiers() {
        // 推荐 150%(min 相对 -2),当前 +1 步 = 175%,最大 +5 步 = 300%
        let info = dpi_scale_from_rel(-2, 1, 5).expect("scale info");
        assert_eq!(info.recommended, 150);
        assert_eq!(info.current, 175);
        assert_eq!(info.tiers, vec![100, 125, 150, 175, 200, 225, 250, 300]);
    }

    #[test]
    fn dpi_out_of_range_is_rejected() {
        // max 相对步数越界:表覆盖不足 → 判定为不可读
        assert!(dpi_scale_from_rel(-11, 0, 1).is_none());
        assert!(dpi_scale_from_rel(0, 0, -1).is_none());
        // 当前步数越界时夹回边界(驱动偶发异常):max 相对 +7 步 = 300%
        let info = dpi_scale_from_rel(0, 99, 7).expect("scale info");
        assert_eq!(info.current, 300);
    }

    #[test]
    fn disp_change_codes_map_to_readable_errors() {
        let err = disp_change_error(DISP_CHANGE_BADMODE, "设置模式");
        assert!(format!("{err}").contains("BADMODE"), "实际: {err}");
        assert_eq!(err.exit_code(), 6);
    }

    // ---------- 触控:VID/PID、映射、合并 ----------

    const TOUCH_IFACE: &str =
        "\\\\?\\HID#VID_1D50&PID_8572#8&10381e67&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    const MONITOR_IFACE: &str =
        "\\\\?\\DISPLAY#DELA1B2#5&36cc228&3&UID769#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";

    fn touch_display(gdi: &str, x: i32, mode: (u32, u32)) -> Display {
        Display {
            id: DisplayId {
                connector: gdi.to_string(),
                edid_vendor: None,
                edid_product: None,
                edid_serial: None,
                interface_path: Some(MONITOR_IFACE.to_string()),
            },
            name: "DELL S2722QC".to_string(),
            enabled: true,
            primary: x == 0,
            rotation: Rotation::R0,
            scale: 1.0,
            geometry: Geometry { x, y: 0 },
            current_mode: Some(Mode::new(mode.0, mode.1, 60.0)),
            available_modes: Vec::new(),
        }
    }

    fn snapshot(product: &str) -> TouchSnapshot {
        TouchSnapshot {
            interface_path: TOUCH_IFACE.to_string(),
            vid_pid: "VID_1D50&PID_8572".to_string(),
            product: product.to_string(),
            current_display: None,
            digimon_value: None,
        }
    }

    #[test]
    fn filters_vhf_virtual_touch_devices() {
        let virtual_device = TouchDevice {
            id: TouchDeviceId {
                vendor_id: String::new(),
                product_id: String::new(),
                name: "HID-compliant touch screen".into(),
                path: Some(
                    "\\\\?\\HID#HID_DEVICE_SYSTEM_VHF&Col05#2&320685b0&0&0004#{4d1e55b2}"
                        .to_string(),
                ),
            },
            bound_display: None,
            pending_verify: false,
        };
        assert!(is_virtual_touch(&virtual_device));

        let real_device = TouchDevice {
            id: TouchDeviceId {
                vendor_id: "1d50".into(),
                product_id: "8572".into(),
                name: "HID-compliant touch screen".into(),
                path: Some("\\\\?\\HID#VID_1D50&PID_8572#8&22f1cf0c&0&0000#{4d1e55b2}".to_string()),
            },
            bound_display: None,
            pending_verify: false,
        };
        assert!(!is_virtual_touch(&real_device));
    }

    #[test]
    fn parse_vid_pid_normalizes_to_lowercase_hex() {
        assert_eq!(
            parse_vid_pid("VID_1D50&PID_8572"),
            ("1d50".to_string(), "8572".to_string())
        );
        assert_eq!(
            parse_vid_pid("vid_04f3&pid_2d4a"),
            ("04f3".to_string(), "2d4a".to_string())
        );
        // 缺失段返回空串,不 panic
        assert_eq!(
            parse_vid_pid("VID_1D50"),
            ("1d50".to_string(), String::new())
        );
        assert_eq!(parse_vid_pid(""), (String::new(), String::new()));
        // 非法十六进制在首个非 hex 字符处截断
        assert_eq!(
            parse_vid_pid("VID_1D5G&PID_ZZZZ"),
            ("1d5".to_string(), String::new())
        );
    }

    #[test]
    fn maps_touch_identity_from_raw_enumeration() {
        let display = touch_display("\\\\.\\DISPLAY1", 0, (1920, 1080));
        let device = map_touch_device(&snapshot("ELAN Touchscreen"), &[display]);

        assert_eq!(device.id.name, "ELAN Touchscreen");
        assert_eq!(device.id.vendor_id, "1d50");
        assert_eq!(device.id.product_id, "8572");
        // 接口路径保持枚举时的原始形式,bind/unbind 依赖它
        assert_eq!(device.id.path.as_deref(), Some(TOUCH_IFACE));
        assert_eq!(device.bound_display, None);
    }

    #[test]
    fn registry_value_wins_over_pointer_position() {
        let mut left = touch_display("\\\\.\\DISPLAY1", 0, (1920, 1080));
        left.id.interface_path = Some("\\\\?\\DISPLAY#OTHER#{guid}".to_string());
        let right = touch_display("\\\\.\\DISPLAY2", 1920, (1920, 1080));
        let mut info = snapshot("ELAN Touchscreen");
        // Pointer 推算到左屏,但注册表声明绑定右屏 → 以注册表为准
        info.current_display = Some("\\\\.\\DISPLAY1".to_string());
        info.digimon_value = Some(MONITOR_IFACE.to_string());

        let device = map_touch_device(&info, &[left, right.clone()]);
        assert_eq!(device.bound_display, Some(right.id));
    }

    #[test]
    fn pointer_position_is_fallback_when_registry_empty() {
        let display = touch_display("\\\\.\\DISPLAY1", 0, (1920, 1080));
        let mut info = snapshot("ELAN Touchscreen");
        info.current_display = Some("\\\\.\\display1".to_string()); // 大小写不敏感

        let device = map_touch_device(&info, std::slice::from_ref(&display));
        assert_eq!(device.bound_display, Some(display.id));
    }

    #[test]
    fn best_display_uses_largest_intersection() {
        let displays = vec![
            DisplayRect {
                gdi_name: "\\\\.\\DISPLAY1".to_string(),
                rect: RectI {
                    left: 0,
                    top: 0,
                    right: 1920,
                    bottom: 1080,
                },
            },
            DisplayRect {
                gdi_name: "\\\\.\\DISPLAY2".to_string(),
                rect: RectI {
                    left: 1920,
                    top: 0,
                    right: 3840,
                    bottom: 2160,
                },
            },
        ];
        // 跨两屏,右屏交集更大
        let rect = RectI {
            left: 1800,
            top: 0,
            right: 2600,
            bottom: 1000,
        };
        assert_eq!(
            best_display_for_rect(&displays, &rect).as_deref(),
            Some("\\\\.\\DISPLAY2")
        );
        // 与任何屏都不相交 → None(不能瞎猜)
        let outside = RectI {
            left: -500,
            top: -500,
            right: -100,
            bottom: -100,
        };
        assert_eq!(best_display_for_rect(&displays, &outside), None);
    }

    #[test]
    fn merge_pairs_pointer_product_and_reads_digimon() {
        let displays = vec![DisplayRect {
            gdi_name: "\\\\.\\DISPLAY1".to_string(),
            rect: RectI {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
        }];
        let raw = vec![RawTouch {
            iface: TOUCH_IFACE.to_string(),
            vid_pid: "VID_1D50&PID_8572".to_string(),
            product: "ELAN Touchscreen".to_string(),
        }];
        let pointers = vec![PointerTouch {
            product: "elan touchscreen".to_string(),
            display_rect: RectI {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
        }];
        let digimon = vec![(format!("20-{TOUCH_IFACE}"), MONITOR_IFACE.to_string())];

        let merged = merge_touch_snapshots(raw, pointers, &displays, &digimon);
        assert_eq!(merged.len(), 1);
        assert_eq!(
            merged[0].current_display.as_deref(),
            Some("\\\\.\\DISPLAY1")
        );
        assert_eq!(merged[0].digimon_value.as_deref(), Some(MONITOR_IFACE));
    }

    #[test]
    fn merge_falls_back_to_single_pointer_and_ignores_foreign_digimon() {
        let displays = vec![DisplayRect {
            gdi_name: "\\\\.\\DISPLAY1".to_string(),
            rect: RectI {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
        }];
        let raw = vec![RawTouch {
            iface: TOUCH_IFACE.to_string(),
            vid_pid: String::new(),
            product: String::new(), // 产品名为空时无法按名字配对
        }];
        let pointers = vec![PointerTouch {
            product: "some other name".to_string(),
            display_rect: RectI {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
        }];
        // 值名对应另一台设备 → 不应被当成该设备的绑定
        let digimon = vec![(
            "20-\\\\?\\HID#VID_AAAA&PID_BBBB#x#{g}".to_string(),
            MONITOR_IFACE.to_string(),
        )];

        let merged = merge_touch_snapshots(raw, pointers, &displays, &digimon);
        assert_eq!(
            merged[0].current_display.as_deref(),
            Some("\\\\.\\DISPLAY1")
        );
        assert_eq!(merged[0].digimon_value, None);
    }

    #[test]
    fn capabilities_match_implemented_runtime_features() {
        let capabilities = WindowsPlatform.capabilities();
        assert_eq!(capabilities.displays, Access::ReadWrite);
        assert_eq!(capabilities.touch_binding, Access::ReadWrite);
        assert_eq!(capabilities.touch_auto_repair, Access::ReadWrite);
        // 热键(M8)与自启(M2c)已在 Windows 落地,能力位必须如实上报。
        assert_eq!(capabilities.hotkeys, Access::ReadWrite);
        assert_eq!(capabilities.autostart, Access::ReadWrite);
        assert_eq!(capabilities.primary, Access::ReadWrite);
    }
}
