//! Windows 平台实现:
//! - 显示器枚举:CCD(QueryDisplayConfig)+ EnumDisplaySettingsExW
//! - 旋转:ChangeDisplaySettingsExW(失败回退 SetDisplayConfig)
//! - 触控设备:Raw Input(usagePage 0x0D)+ GetPointerDevices/Rects
//! - 绑定:HKLM\SOFTWARE\Microsoft\Wisp\Pen\Digimon + pnputil /restart-device
//!
//! API 与数据格式均经实机验证(接口路径前缀、Digimon 值格式等细节见本文件与 common.rs 注释)。

use std::mem::size_of;
use std::sync::OnceLock;
use std::time::Duration;

use windows::core::{w, HSTRING, PCWSTR};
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
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, HANDLE, LUID, POINT, POINTL,
    RECT, WAIT_OBJECT_0,
};
use windows::Win32::Graphics::Gdi::{
    ChangeDisplaySettingsExW, EnumDisplaySettingsExW, GetMonitorInfoW, MonitorFromPoint,
    CDS_NORESET, CDS_TYPE, CDS_UPDATEREGISTRY, DEVMODEW, DISP_CHANGE, DISP_CHANGE_BADDUALVIEW,
    DISP_CHANGE_BADFLAGS, DISP_CHANGE_BADMODE, DISP_CHANGE_BADPARAM, DISP_CHANGE_FAILED,
    DISP_CHANGE_NOTUPDATED, DISP_CHANGE_RESTART, DISP_CHANGE_SUCCESSFUL, DMDO_180, DMDO_270,
    DMDO_90, DM_DISPLAYFREQUENCY, DM_DISPLAYORIENTATION, DM_PELSHEIGHT, DM_PELSWIDTH, DM_POSITION,
    ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_FLAGS, ENUM_DISPLAY_SETTINGS_MODE, MONITORINFOEXW,
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::Security::PSECURITY_DESCRIPTOR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE,
    REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::System::Threading::{
    CreateEventW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE,
    SYNCHRONIZATION_ACCESS_RIGHTS,
};
use windows::Win32::UI::Controls::{POINTER_DEVICE_INFO, POINTER_DEVICE_TYPE_TOUCH};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::Pointer::{GetPointerDeviceRects, GetPointerDevices};
use windows::Win32::UI::Input::{
    GetRawInputDeviceInfoW, GetRawInputDeviceList, RAWINPUTDEVICELIST, RIDI_DEVICEINFO,
    RIDI_DEVICENAME, RID_DEVICE_INFO, RIM_TYPEHID,
};

use super::common::{
    digimon_value_name, interface_path_to_instance_id, is_digimon_value_name, normalize_iface_path,
    to_digimon_prefix, vidpid_from_hid_path, DIGIMON_PREFIX,
};
use super::{Platform, PlatformError, Result};
use crate::logging;
use crate::state::{DisplayInfo, DisplayMode, TouchInfo};

const DIGIMON_SUBKEY: PCWSTR = w!("SOFTWARE\\Microsoft\\Wisp\\Pen\\Digimon");

pub struct WindowsPlatform;

// ---------- 小工具 ----------

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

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

fn run_pnputil_restart(instance_id: &str) -> Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("pnputil")
        .args(["/restart-device", instance_id])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| PlatformError(format!("pnputil 启动失败: {e}")))?;
    if !out.status.success() {
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(PlatformError(format!(
            "pnputil /restart-device {instance_id} 失败(需要管理员权限): {} {}",
            stdout.trim(),
            stderr.trim()
        )));
    }
    Ok(())
}

/// ChangeDisplaySettingsEx 返回码 → 人读错误(常见码映射,未知码透出数值)。
fn disp_change_error(r: DISP_CHANGE, what: &str) -> PlatformError {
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
    PlatformError(format!("{what} 失败: {detail}({r:?})"))
}

// ---------- 注册表(Digimon) ----------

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
            return Vec::new(); // 键不存在 = 无绑定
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
                Some(windows::core::PWSTR(name_buf.as_mut_ptr())),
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
            if index > 4096 {
                break;
            }
        }
        let _ = RegCloseKey(hkey);
        out
    }
}

// ---------- Raw Input 触控设备枚举 ----------

struct RawTouch {
    iface: String, // "\\?\HID#...#{guid}"
    vid_pid: String,
    product: String,
}

unsafe fn rawinput_touch_devices() -> Result<Vec<RawTouch>> {
    let mut count = 0u32;
    let r = GetRawInputDeviceList(None, &mut count, size_of::<RAWINPUTDEVICELIST>() as u32);
    if r == u32::MAX {
        return Err(PlatformError(format!(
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
        return Err(PlatformError(format!(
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
        // 接口路径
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

// ---------- Pointer API:实际映射 ----------

struct PointerTouch {
    product: String,
    display_rect: RECT,
}

unsafe fn pointer_touch_devices() -> Vec<PointerTouch> {
    let mut count = 0u32;
    if GetPointerDevices(&mut count, None).is_err() {
        return Vec::new();
    }
    if count == 0 {
        return Vec::new();
    }
    let mut arr = vec![POINTER_DEVICE_INFO::default(); count as usize];
    if GetPointerDevices(&mut count, Some(arr.as_mut_ptr())).is_err() {
        return Vec::new();
    }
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
            continue;
        }
        out.push(PointerTouch {
            product: product.trim().to_string(),
            display_rect: drect,
        });
    }
    out
}

fn best_display_for_rect(displays: &[DisplayInfo], rect: &RECT) -> Option<String> {
    let mut best: Option<(&DisplayInfo, i64)> = None;
    for d in displays {
        let l = d.pos.0 as i64;
        let t = d.pos.1 as i64;
        let r = l + d.w as i64;
        let b = t + d.h as i64;
        let ix = (rect.right as i64).min(r) - (rect.left as i64).max(l);
        let iy = (rect.bottom as i64).min(b) - (rect.top as i64).max(t);
        if ix > 0 && iy > 0 {
            let area = ix * iy;
            if best.map(|(_, a)| area > a).unwrap_or(true) {
                best = Some((d, area));
            }
        }
    }
    best.map(|(d, _)| d.gdi_name.clone())
}

// ---------- CCD ----------

unsafe fn query_ccd_paths() -> Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>)>
{
    let mut num_paths = 0u32;
    let mut num_modes = 0u32;
    let err = GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut num_paths, &mut num_modes);
    if err != ERROR_SUCCESS {
        return Err(PlatformError(format!(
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
        return Err(PlatformError(format!("QueryDisplayConfig 失败: {err:?}")));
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
        return Err(PlatformError(format!("EnumDisplaySettingsExW({gdi}) 失败")));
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

fn dpi_percent(d: &DisplayInfo) -> u32 {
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

// ---------- 每显示器缩放(未公开 CCD DPI API,design §6 spike 结论)----------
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
// - SET_DPI_SCALE 换档立即生效,GET 读回确认(见本文件 ignored 实机测试);
// - 注意 GetDpiForMonitor 对非 DPI-aware 进程(CLI/测试)返回虚拟化 96 DPI,
//   不可用于缩放展示 → DisplayInfo.scale_percent 优先取 GET_DPI_SCALE 的当前档位。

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
fn dpi_scale_from_get(get: &DisplayConfigSourceDpiScaleGet) -> Option<DpiScaleInfo> {
    if get.max_scale_rel < 0 {
        return None;
    }
    let min_abs = get.min_scale_rel.unsigned_abs() as usize;
    let max_abs = min_abs + get.max_scale_rel as usize;
    if max_abs >= DPI_VALS.len() {
        return None;
    }
    let recommended = DPI_VALS[min_abs];
    // 当前步数夹回 [min(100%), max](驱动偶发返回越界值,DpiHelper 同样做夹取)
    let cur = (min_abs as i32 + get.current_scale_rel).clamp(0, max_abs as i32) as usize;
    Some(DpiScaleInfo {
        tiers: DPI_VALS[..=max_abs].to_vec(),
        current: DPI_VALS[cur],
        recommended,
    })
}

impl WindowsPlatform {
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
        Err(PlatformError(format!("CCD 中找不到 {gdi} 的路径")))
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
        Ok(dpi_scale_from_get(&packet))
    }
}

// ---------- Platform impl ----------

impl Platform for WindowsPlatform {
    fn list_displays(&self) -> Result<Vec<DisplayInfo>> {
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
                let mut info = DisplayInfo {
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
                // 导致所有屏都显示 100%(实机已复现;见 design §6 spike)。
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

    fn set_rotation(&self, gdi: &str, rotation: u32) -> Result<()> {
        if !matches!(rotation, 0 | 90 | 180 | 270) {
            return Err(PlatformError(format!("非法角度 {rotation}")));
        }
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
            let (new_w, new_h) = if rotation == 90 || rotation == 270 {
                (native_h, native_w)
            } else {
                (native_w, native_h)
            };
            dm.dmFields |= DM_DISPLAYORIENTATION | DM_PELSWIDTH | DM_PELSHEIGHT;
            dm.Anonymous1.Anonymous2.dmDisplayOrientation = match rotation {
                0 => windows::Win32::Graphics::Gdi::DMDO_DEFAULT,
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
            logging::warn(&format!(
                "ChangeDisplaySettingsEx 返回 {r:?},回退 SetDisplayConfig…"
            ));
            self.set_rotation_ccd(gdi, rotation)
        }
    }

    fn list_modes(&self, gdi: &str) -> Result<Vec<DisplayMode>> {
        // 枚举所有模式:iModeNum 从 0 递增直到返回 false(ENUM_CURRENT_SETTINGS = u32::MAX,
        // 不会撞上);枚举值即当前旋转方向下的显示宽高,与 DisplayInfo.w/h、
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
                    out.push(DisplayMode {
                        w: dm.dmPelsWidth as i32,
                        h: dm.dmPelsHeight as i32,
                        refresh: dm.dmDisplayFrequency,
                    });
                }
                index += 1;
                // 防御:驱动异常时枚举可能不复位,避免死循环(实测单屏模式数 < 200)
                if index > 4096 {
                    logging::warn(&format!("list_modes({gdi}) 枚举超过 4096 项,提前终止"));
                    break;
                }
            }
            out.sort_by_key(|m| (m.w, m.h, m.refresh));
            out.dedup();
            Ok(out)
        }
    }

    fn set_mode(&self, gdi: &str, mode: &DisplayMode) -> Result<()> {
        unsafe {
            // 在当前 DEVMODE 上只改分辨率/刷新率:dmDisplayOrientation(旋转)与
            // dmPosition(位置)字段原样保留,不会丢旋转/排列。
            let mut dm = current_devmode(gdi)?;
            dm.dmFields |= DM_PELSWIDTH | DM_PELSHEIGHT;
            dm.dmPelsWidth = mode.w as u32;
            dm.dmPelsHeight = mode.h as u32;
            if mode.refresh > 0 {
                dm.dmFields |= DM_DISPLAYFREQUENCY;
                dm.dmDisplayFrequency = mode.refresh;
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
                    &format!("设置 {gdi} 模式 {}x{}@{}", mode.w, mode.h, mode.refresh),
                ));
            }
            logging::info(&format!(
                "已设置 {gdi} 模式 {}x{}@{}(旋转/位置保持不变)",
                mode.w, mode.h, mode.refresh
            ));
            Ok(())
        }
    }

    fn apply_layout(&self, positions: &[(String, (i32, i32))]) -> Result<()> {
        if positions.is_empty() {
            return Ok(()); // 空布局 = 不动
        }
        match self.apply_layout_gdi(positions) {
            Ok(()) => Ok(()),
            Err(e) => {
                logging::warn(&format!(
                    "ChangeDisplaySettingsEx 批量布局失败({e}),回退 SetDisplayConfig…"
                ));
                self.apply_layout_ccd(positions)
            }
        }
    }

    fn set_primary(&self, gdi: &str) -> Result<()> {
        // 主屏 = 位于 (0,0) 的显示器。把目标屏移到 (0,0),其余屏按相同位移整体平移,
        // 保持相对布局(复用 apply_layout 的批量应用路径)。
        let displays = self.list_displays()?;
        let target = displays
            .iter()
            .find(|d| d.gdi_name == gdi)
            .ok_or_else(|| PlatformError(format!("找不到显示器 {gdi}")))?;
        if target.pos == (0, 0) {
            return Ok(()); // 已是主屏
        }
        let (dx, dy) = (-target.pos.0, -target.pos.1);
        let positions: Vec<(String, (i32, i32))> = displays
            .iter()
            .map(|d| (d.gdi_name.clone(), (d.pos.0 + dx, d.pos.1 + dy)))
            .collect();
        self.apply_layout(&positions)
            .map_err(|e| PlatformError(format!("设置主屏失败: {e}")))
    }

    fn list_scale_percent(&self, gdi: &str) -> Result<Option<Vec<u32>>> {
        match self.dpi_scale_get(gdi)? {
            Some(info) => Ok(Some(info.tiers)),
            // 未公开 API 被拒绝(老系统/驱动)→ 平台不可改,UI 只读降级
            None => Ok(None),
        }
    }

    fn set_scale_percent(&self, gdi: &str, percent: u32) -> Result<()> {
        let Some(info) = self.dpi_scale_get(gdi)? else {
            return Err(PlatformError("系统不支持读取缩放档位,无法修改".to_string()));
        };
        if !info.tiers.contains(&percent) {
            return Err(PlatformError(format!(
                "缩放 {percent}% 不在支持档位 {:?} 内",
                info.tiers
            )));
        }
        if percent == info.current {
            return Ok(()); // 已是目标档位
        }
        let Some(idx_target) = DPI_VALS.iter().position(|v| *v == percent) else {
            return Err(PlatformError(format!("未知缩放档位 {percent}%")));
        };
        let Some(idx_recommended) = DPI_VALS.iter().position(|v| *v == info.recommended) else {
            return Err(PlatformError(format!(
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
            return Err(PlatformError(format!(
                "SET_DPI_SCALE({gdi} → {percent}%) 失败,错误码 {ret}"
            )));
        }
        logging::info(&format!("已设置 {gdi} 缩放 {percent}%"));
        Ok(())
    }

    fn list_touch(&self) -> Result<Vec<TouchInfo>> {
        unsafe {
            let raw = rawinput_touch_devices()?;
            let pointers = pointer_touch_devices();
            let displays = self.list_displays()?;
            let digimon = digimon_values();

            let mut out = Vec::new();
            for rt in raw {
                // 当前实际映射:按产品名匹配 Pointer 设备 → 与显示器矩形求最大交集
                let product_lower = rt.product.to_ascii_lowercase();
                let matched = pointers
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
                    });
                let current =
                    matched.and_then(|p| best_display_for_rect(&displays, &p.display_rect));
                // Digimon 注册表现值
                let iface_norm = normalize_iface_path(&rt.iface);
                let digimon_value = digimon
                    .iter()
                    .find(|(name, _)| {
                        is_digimon_value_name(name)
                            && normalize_iface_path(&name[DIGIMON_PREFIX.len()..]) == iface_norm
                    })
                    .map(|(_, data)| data.clone());
                out.push(TouchInfo {
                    interface_path: to_digimon_prefix(&rt.iface),
                    vid_pid: rt.vid_pid,
                    product: rt.product,
                    current_display: current,
                    digimon_value,
                });
            }
            Ok(out)
        }
    }

    fn bind_touch(&self, iface: &str, monitor_iface: &str) -> Result<()> {
        if !self.is_elevated() {
            return Err(PlatformError(
                "需要管理员权限(写注册表并重启触控设备)".to_string(),
            ));
        }
        let value_name = digimon_value_name(iface);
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
                return Err(PlatformError(format!(
                    "打开注册表 Digimon 键失败: {status:?}"
                )));
            }
            // 若该设备已有绑定值(任意前缀格式),复用其精确值名覆盖,避免产生重复值
            let value_name = digimon_values()
                .iter()
                .find(|(n, _)| {
                    is_digimon_value_name(n)
                        && normalize_iface_path(&n[DIGIMON_PREFIX.len()..])
                            == normalize_iface_path(iface)
                })
                .map(|(n, _)| n.clone())
                .unwrap_or_else(|| value_name.clone());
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
                return Err(PlatformError(format!("写入绑定值失败: {status:?}")));
            }
        }
        logging::info(&format!("已写入绑定值 {value_name} → {value_data}"));
        let instance = interface_path_to_instance_id(iface);
        run_pnputil_restart(&instance)?;
        std::thread::sleep(Duration::from_millis(1500));
        // 验证:重新枚举,确认注册表值与实际映射
        let touches = self.list_touch()?;
        let iface_norm = normalize_iface_path(iface);
        let target_norm = normalize_iface_path(monitor_iface);
        if let Some(t) = touches
            .iter()
            .find(|t| normalize_iface_path(&t.interface_path) == iface_norm)
        {
            if t.digimon_value
                .as_deref()
                .map(normalize_iface_path)
                .is_some_and(|v| v == target_norm)
            {
                if t.current_display.is_none() {
                    logging::warn("注册表已写入但尚未获得实际映射(设备可能仍在重启中)");
                }
                return Ok(());
            }
            return Err(PlatformError(format!(
                "绑定已写入但验证未通过(当前映射 {:?},注册表 {:?})",
                t.current_display, t.digimon_value
            )));
        }
        Err(PlatformError(
            "绑定已写入但重启后未找到触控设备".to_string(),
        ))
    }

    fn unbind_touch(&self, iface: &str) -> Result<()> {
        if !self.is_elevated() {
            return Err(PlatformError(
                "需要管理员权限(删除注册表值并重启触控设备)".to_string(),
            ));
        }
        let value_name = digimon_value_name(iface);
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
                return Err(PlatformError(format!(
                    "打开注册表 Digimon 键失败: {status:?}"
                )));
            }
            // 兼容任意前缀格式(\??\ 与 \\?\):优先复用现有值的精确名称
            let value_name = digimon_values()
                .iter()
                .find(|(n, _)| {
                    is_digimon_value_name(n)
                        && normalize_iface_path(&n[DIGIMON_PREFIX.len()..])
                            == normalize_iface_path(iface)
                })
                .map(|(n, _)| n.clone())
                .unwrap_or_else(|| value_name.clone());
            let name_w = wide(&value_name);
            let mut check_kind = REG_VALUE_TYPE(0);
            let mut data = [0u8; 16];
            let mut data_len = data.len() as u32;
            let exists = RegQueryValueExW(
                hkey,
                PCWSTR(name_w.as_ptr()),
                None,
                Some(&mut check_kind),
                Some(data.as_mut_ptr()),
                Some(&mut data_len),
            ) == ERROR_SUCCESS;
            if !exists {
                let _ = RegCloseKey(hkey);
                logging::info("该触控设备本就没有绑定值,无需解绑");
                return Ok(());
            }
            let status = RegDeleteValueW(hkey, PCWSTR(name_w.as_ptr()));
            let _ = RegCloseKey(hkey);
            if status != ERROR_SUCCESS {
                return Err(PlatformError(format!("删除绑定值失败: {status:?}")));
            }
        }
        logging::info(&format!("已删除绑定值 {value_name}"));
        let instance = interface_path_to_instance_id(iface);
        run_pnputil_restart(&instance)?;
        std::thread::sleep(Duration::from_millis(1200));
        Ok(())
    }

    fn launch_wizard(&self) -> Result<()> {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
        let exe = format!("{root}\\System32\\multidigimon.exe");
        if !std::path::Path::new(&exe).exists() {
            return Err(PlatformError(
                "找不到 multidigimon.exe(系统组件缺失)".to_string(),
            ));
        }
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        std::process::Command::new(&exe)
            .arg("-touch")
            .creation_flags(DETACHED_PROCESS)
            .spawn()
            .map_err(|e| PlatformError(format!("启动 multidigimon 失败: {e}")))?;
        Ok(())
    }

    fn is_elevated(&self) -> bool {
        unsafe { windows::Win32::UI::Shell::IsUserAnAdmin().as_bool() }
    }
}

impl WindowsPlatform {
    /// 回退旋转路径:直接改 CCD path 的 rotation + 调整 source mode 宽高(research §6)。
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
                let cur_rotation = match path.targetInfo.rotation {
                    DISPLAYCONFIG_ROTATION_ROTATE90 => 90,
                    DISPLAYCONFIG_ROTATION_ROTATE180 => 180,
                    DISPLAYCONFIG_ROTATION_ROTATE270 => 270,
                    _ => 0,
                };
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
                    let _ = cur_rotation;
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
                return Err(PlatformError(format!("CCD 中找不到 {gdi} 的路径")));
            }
            let err = SetDisplayConfig(
                Some(&paths),
                Some(&modes),
                SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_SAVE_TO_DATABASE,
            );
            if err != 0 {
                return Err(PlatformError(format!("SetDisplayConfig 失败,错误码 {err}")));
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
            let mut last_err: Option<PlatformError> = None;
            for (gdi, (x, y)) in positions {
                let Ok(mut dm) = current_devmode(gdi) else {
                    last_err = Some(PlatformError(format!("读取 {gdi} 当前模式失败")));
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
                return Err(last_err
                    .unwrap_or_else(|| PlatformError("没有任何显示器位置被系统接受".to_string())));
            }
            // 触发整体生效:dwFlags = 0(此调用不接受 DEVMODE,仅应用已入队的注册表变更)
            let r = ChangeDisplaySettingsExW(PCWSTR::null(), None, None, CDS_TYPE(0), None);
            if r != DISP_CHANGE_SUCCESSFUL {
                return Err(last_err.unwrap_or_else(|| disp_change_error(r, "应用显示器布局")));
            }
            if let Some(e) = last_err {
                // 部分入队失败:已生效的部分保持,但整体按失败处理交由上层回退/提示
                return Err(PlatformError(format!("部分显示器移动失败: {e}")));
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
                    return Err(PlatformError(format!("CCD 中找不到 {gdi} 的路径")));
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
                    return Err(PlatformError(format!("CCD 中找不到 {gdi} 的 source mode")));
                }
            }
            let err = SetDisplayConfig(
                Some(&paths),
                Some(&modes),
                SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_SAVE_TO_DATABASE,
            );
            if err != 0 {
                return Err(PlatformError(format!(
                    "SetDisplayConfig(布局) 失败,错误码 {err}"
                )));
            }
            Ok(())
        }
    }
}

// ---------- 单实例与提权(GUI 模式由 main 调用) ----------

/// 返回 true 表示继续运行;false 表示已有实例在运行。
/// 注意:互斥体句柄有意不关闭——需在进程整个生命周期内存活以维持单实例语义。
pub fn try_single_instance() -> bool {
    unsafe {
        // 两次尝试:首个"已存在"可能来自正在退出的上一实例(提权重启交接、
        // 用户退出后立即重启)。此时若直接判定"已在运行",唤起事件的
        // SetEvent 会打到垂死实例上并静默退出,用户侧毫无反馈。
        // 等待其释放互斥体后重试一次,即可正常接管。
        for attempt in 0..2 {
            let created = windows::Win32::System::Threading::CreateMutexW(
                None,
                false,
                w!("Local\\TouchBind.SingleInstance"),
            );
            if created.is_err() {
                return true; // 保守处理:创建失败不阻止启动
            }
            let h = created.unwrap();
            if GetLastError() != ERROR_ALREADY_EXISTS {
                create_show_panel_event();
                return true;
            }
            // 未取得:本次句柄指向他人互斥体,先释放再重试
            let _ = CloseHandle(h);
            if attempt == 0 {
                std::thread::sleep(Duration::from_millis(500));
            }
        }
        false
    }
}

// ---------- 跨实例"唤起面板"信号(F3) ----------

/// HANDLE 原始值(HANDLE 含裸指针、非 Send;句柄常驻进程生命周期,存 usize 便于静态共享)。
static SHOW_PANEL_EVENT: OnceLock<usize> = OnceLock::new();
const SHOW_PANEL_EVENT_NAME: PCWSTR = w!("Local\\TouchBind.ShowPanel");

/// 创建自动复位命名事件,DACL 为 NULL(允许非提权实例向提权实例 SetEvent,
/// 反之亦然)。首实例启动时调用一次;句柄有意常驻进程生命周期。
fn create_show_panel_event() {
    use windows::Win32::Security::{
        InitializeSecurityDescriptor, SetSecurityDescriptorDacl, SECURITY_ATTRIBUTES,
        SECURITY_DESCRIPTOR,
    };
    unsafe {
        let mut sd = SECURITY_DESCRIPTOR::default();
        // SECURITY_DESCRIPTOR_REVISION 恒为 1(windows crate 中位于 SystemServices 模块)
        let psd = PSECURITY_DESCRIPTOR(&mut sd as *mut _ as *mut _);
        if InitializeSecurityDescriptor(psd, 1).is_err() {
            return;
        }
        // NULL DACL = 不限制访问(本地命名对象,风险可接受:仅用于唤醒面板)
        if SetSecurityDescriptorDacl(psd, true, None, false).is_err() {
            return;
        }
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: psd.0,
            bInheritHandle: false.into(),
        };
        if let Ok(h) = CreateEventW(Some(&sa), false, false, SHOW_PANEL_EVENT_NAME) {
            let _ = SHOW_PANEL_EVENT.set(h.0 as usize);
        }
    }
}

/// 第二实例调用:唤醒运行中的实例显示面板。true = 已通知。
pub fn notify_show_panel() -> bool {
    unsafe {
        let Ok(h) = OpenEventW(
            SYNCHRONIZATION_ACCESS_RIGHTS(EVENT_MODIFY_STATE.0 | 0x0010_0000), // EVENT_MODIFY_STATE | SYNCHRONIZE
            false,
            SHOW_PANEL_EVENT_NAME,
        ) else {
            return false;
        };
        let ok = SetEvent(h).is_ok();
        let _ = CloseHandle(h);
        ok
    }
}

/// 首实例启动监听:收到信号 → 显示面板。
pub fn spawn_show_panel_listener(cmd_tx: std::sync::mpsc::Sender<crate::state::Command>) {
    std::thread::spawn(move || {
        let Some(raw) = SHOW_PANEL_EVENT.get() else {
            return;
        };
        let h = HANDLE(*raw as *mut _);
        loop {
            let r = unsafe { WaitForSingleObject(h, INFINITE) };
            if r != WAIT_OBJECT_0 {
                break;
            }
            let _ = cmd_tx.send(crate::state::Command::ShowWindow);
        }
    });
}

/// 以管理员重启自身;成功返回 true(调用方应立即退出)。
pub fn relaunch_elevated() -> bool {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return false,
    };
    let exe_h = HSTRING::from(exe.as_os_str());
    let verb = HSTRING::from("runas");
    let h = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(exe_h.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    h.0 as usize > 32
}

/// CLI 输出:附加父进程控制台。
pub fn attach_parent_console() {
    use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---------- 实机验证(手动运行:`cargo test platform::windows -- --ignored`)----------
    //
    // 这些测试直接驱动真实 CCD/GDI,只在接了真实显示器的 Windows 机器上有意义,
    // 且缩放测试会短暂改变屏幕缩放(换档后立即还原),故标记 #[ignore] 不进常规测试流。

    /// 枚举模式必须包含当前正在使用的模式(EnumDisplaySettingsEx 的基本不变量)。
    #[test]
    #[ignore = "实机验证:需要活动显示器"]
    fn real_list_modes_contains_current_mode() {
        let p = WindowsPlatform;
        let displays = p.list_displays().expect("枚举显示器失败");
        assert!(!displays.is_empty(), "没有活动显示器");
        for d in &displays {
            let modes = p.list_modes(&d.gdi_name).expect("list_modes 失败");
            assert!(!modes.is_empty(), "{}: 模式列表为空", d.gdi_name);
            let cur = DisplayMode {
                w: d.w,
                h: d.h,
                refresh: d.refresh,
            };
            assert!(
                modes.contains(&cur),
                "{}: 当前模式 {cur:?} 不在枚举结果 {:?} 中",
                d.gdi_name,
                &modes[..modes.len().min(10)]
            );
            // 去重升序不变量
            for pair in modes.windows(2) {
                assert!(
                    (pair[0].w, pair[0].h, pair[0].refresh)
                        < (pair[1].w, pair[1].h, pair[1].refresh),
                    "模式列表未去重升序: {pair:?}"
                );
            }
        }
    }

    /// 缩放:读档位(GET)→ 换到相邻档位(SET)→ 读回应为新档位 → 还原 → 读回原档位。
    #[test]
    #[ignore = "实机验证:会短暂改变屏幕缩放(立即还原)"]
    fn real_scale_set_and_revert_cycle() {
        let p = WindowsPlatform;
        let displays = p.list_displays().expect("枚举显示器失败");
        let d = displays.first().expect("没有活动显示器");
        let info = p
            .dpi_scale_get(&d.gdi_name)
            .expect("dpi_scale_get 出错")
            .unwrap_or_else(|| panic!("GET_DPI_SCALE 不可用(系统/驱动拒绝)"));
        assert!(
            info.tiers.contains(&info.current),
            "当前档位 {} 不在档位表 {:?} 内",
            info.current,
            info.tiers
        );
        println!(
            "{}: 档位 {:?},当前 {}%,推荐 {}%",
            d.gdi_name, info.tiers, info.current, info.recommended
        );
        // 相邻档位:优先向上一档,已是最高则向下一档
        let idx = info
            .tiers
            .iter()
            .position(|v| *v == info.current)
            .expect("当前档位不在列表内");
        let other = if idx + 1 < info.tiers.len() {
            info.tiers[idx + 1]
        } else {
            info.tiers[idx - 1]
        };
        p.set_scale_percent(&d.gdi_name, other)
            .unwrap_or_else(|e| panic!("SET_DPI_SCALE → {other}% 失败: {e}"));
        let after = p
            .dpi_scale_get(&d.gdi_name)
            .expect("dpi_scale_get 出错")
            .unwrap_or_else(|| panic!("SET 后 GET 不可用"));
        assert_eq!(after.current, other, "SET 后读回应为新档位");
        // 还原
        p.set_scale_percent(&d.gdi_name, info.current)
            .unwrap_or_else(|e| panic!("还原 {}% 失败: {e}", info.current));
        let restored = p
            .dpi_scale_get(&d.gdi_name)
            .expect("dpi_scale_get 出错")
            .unwrap_or_else(|| panic!("还原后 GET 不可用"));
        assert_eq!(restored.current, info.current, "缩放还原失败");
    }
}
