//! MockPlatform:内存实现的 Platform trait,供 repair/state 单测复用,
//! 与真实平台走完全相同的上层代码路径(repair::auto_repair / compute_issues)。
//! 常驻编译(`#[cfg]` 无关),未来 CLI dry-run 也可复用;测试用法见本文件单测。

// 测试支撑代码常驻编译,非测试构建下部分构造辅助暂无调用方。
#![allow(dead_code)]

use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;

use super::{Platform, PlatformError, Result};
use crate::state::{DisplayInfo, DisplayMode, TouchInfo};

/// mock 默认缩放档位(UI 测试用;可经 with_scale_options 覆盖)
const DEFAULT_SCALE_OPTIONS: &[u32] = &[100, 125, 150];

#[derive(Default)]
pub struct MockInner {
    /// 当前显示器列表(模拟 CCD 枚举结果)
    pub displays: Vec<DisplayInfo>,
    /// 当前在线触控设备(Raw Input 枚举结果;current_display 由 bindings 推导)
    pub touches: Vec<TouchInfo>,
    /// 模拟 Digimon 注册表:触控接口路径 → 显示器接口路径
    pub bindings: BTreeMap<String, String>,
    /// 运行时映射丢失的触控接口路径(模拟 GetPointerDeviceRects 暂不可用的瞬态)
    pub runtime_lost: HashSet<String>,
    /// bind/unbind 触发的"设备重启"次数(repair 守卫验证用)
    pub restart_count: u64,
    /// set_rotation 调用记录
    pub rotation_calls: Vec<(String, u32)>,
    /// 可用模式表(gdi → 模式列表);未配置的屏由 list_modes 回退为当前模式单项
    pub modes: BTreeMap<String, Vec<DisplayMode>>,
    /// 缩放档位:Some = 可改档位,None = 模拟平台不可改(worker 应提示只读)
    pub scale_options: Option<Vec<u32>>,
    /// set_mode 调用记录 (gdi, w, h, refresh)
    pub mode_calls: Vec<(String, i32, i32, u32)>,
    /// apply_layout 调用记录(每次的完整入参)
    pub layout_calls: Vec<Vec<(String, (i32, i32))>>,
    /// set_primary 调用记录
    pub primary_calls: Vec<String>,
    /// set_scale_percent 调用记录 (gdi, percent)
    pub scale_calls: Vec<(String, u32)>,
}

impl MockInner {
    /// 与 derive(Default) 的差异仅在 scale_options:默认给常见档位(UI 测试开箱可用),
    /// None 需经 with_scale_options 显式设置为"平台不可改"。
    fn new() -> Self {
        MockInner {
            displays: Vec::new(),
            touches: Vec::new(),
            bindings: BTreeMap::new(),
            runtime_lost: HashSet::new(),
            restart_count: 0,
            rotation_calls: Vec::new(),
            modes: BTreeMap::new(),
            scale_options: Some(DEFAULT_SCALE_OPTIONS.to_vec()),
            mode_calls: Vec::new(),
            layout_calls: Vec::new(),
            primary_calls: Vec::new(),
            scale_calls: Vec::new(),
        }
    }
}

pub struct MockPlatform {
    pub fail_bind: bool,
    inner: Mutex<MockInner>,
}

impl Default for MockPlatform {
    fn default() -> Self {
        Self::new()
    }
}

impl MockPlatform {
    pub fn new() -> Self {
        MockPlatform {
            fail_bind: false,
            inner: Mutex::new(MockInner::new()),
        }
    }

    pub fn lock(&self) -> std::sync::MutexGuard<'_, MockInner> {
        self.inner.lock().unwrap()
    }

    /// 快捷构造:加入一块显示器。
    pub fn with_display(self, d: DisplayInfo) -> Self {
        self.lock().displays.push(d);
        self
    }

    /// 快捷构造:加入一批显示器。
    pub fn with_displays_from(self, displays: Vec<DisplayInfo>) -> Self {
        self.lock().displays.extend(displays);
        self
    }

    /// 快捷构造:加入一台在线触控设备。
    pub fn with_touch(self, t: TouchInfo) -> Self {
        self.lock().touches.push(t);
        self
    }

    /// 快捷构造:预置一条 Digimon 绑定。
    pub fn with_binding(self, touch_iface: &str, monitor_iface: &str) -> Self {
        self.lock()
            .bindings
            .insert(touch_iface.to_string(), monitor_iface.to_string());
        self
    }

    /// 快捷构造:设置某屏的可用模式表(供模式下拉/worker 测试设定期望值)。
    pub fn with_modes(self, gdi: &str, modes: Vec<DisplayMode>) -> Self {
        self.lock().modes.insert(gdi.to_string(), modes);
        self
    }

    /// 快捷构造:设置缩放档位(None = 模拟平台不可改,worker 应提示只读)。
    pub fn with_scale_options(self, options: Option<Vec<u32>>) -> Self {
        self.lock().scale_options = options;
        self
    }
}

/// 便捷构造显示器(接口路径需 `\\?\` / `\??\` 形式)。
pub fn mock_display(
    gdi: &str,
    iface: &str,
    edid: &str,
    w: i32,
    h: i32,
    rotation: u32,
) -> DisplayInfo {
    DisplayInfo {
        gdi_name: gdi.to_string(),
        iface_path: iface.to_string(),
        edid_name: edid.to_string(),
        w,
        h,
        rotation,
        ..Default::default()
    }
}

/// 便捷构造触控设备(current_display 由 list_touch 依据 bindings 推导,此处置 None)。
pub fn mock_touch(iface: &str, vid_pid: &str, product: &str) -> TouchInfo {
    TouchInfo {
        interface_path: iface.to_string(),
        vid_pid: vid_pid.to_string(),
        product: product.to_string(),
        ..Default::default()
    }
}

impl Platform for MockPlatform {
    fn list_displays(&self) -> Result<Vec<DisplayInfo>> {
        Ok(self.lock().displays.clone())
    }

    fn set_rotation(&self, gdi: &str, rotation: u32) -> Result<()> {
        if !matches!(rotation, 0 | 90 | 180 | 270) {
            return Err(PlatformError(format!("非法角度 {rotation}")));
        }
        let mut inner = self.lock();
        let Some(d) = inner.displays.iter_mut().find(|d| d.gdi_name == gdi) else {
            return Err(PlatformError(format!("找不到显示器 {gdi}")));
        };
        // 与真实实现同一套宽高换算:90/270 与当前方向横竖不同时交换宽高
        let cur_is_quarter = matches!(d.rotation, 90 | 270);
        let new_is_quarter = matches!(rotation, 90 | 270);
        if cur_is_quarter != new_is_quarter {
            std::mem::swap(&mut d.w, &mut d.h);
        }
        d.rotation = rotation;
        inner.rotation_calls.push((gdi.to_string(), rotation));
        Ok(())
    }

    fn list_touch(&self) -> Result<Vec<TouchInfo>> {
        let inner = self.lock();
        let mut out = Vec::new();
        for t in &inner.touches {
            let binding = inner
                .bindings
                .iter()
                .find(|(k, _)| super::common::paths_equal(k, &t.interface_path))
                .map(|(_, v)| v.clone());
            let digimon_value = binding.clone();
            let current_display =
                if binding.is_some() && !inner.runtime_lost.contains(&t.interface_path) {
                    binding.as_deref().and_then(|mon| {
                        inner
                            .displays
                            .iter()
                            .find(|d| super::common::paths_equal(&d.iface_path, mon))
                            .map(|d| d.gdi_name.clone())
                    })
                } else {
                    None
                };
            out.push(TouchInfo {
                interface_path: t.interface_path.clone(),
                vid_pid: t.vid_pid.clone(),
                product: t.product.clone(),
                current_display,
                digimon_value,
            });
        }
        Ok(out)
    }

    fn bind_touch(&self, iface: &str, monitor_iface: &str) -> Result<()> {
        if self.fail_bind {
            return Err(PlatformError("模拟绑定失败".to_string()));
        }
        let mut inner = self.lock();
        inner
            .bindings
            .insert(iface.to_string(), monitor_iface.to_string());
        // 模拟 pnputil /restart-device:重启后运行时映射恢复
        inner.restart_count += 1;
        inner.runtime_lost.remove(iface);
        Ok(())
    }

    fn unbind_touch(&self, iface: &str) -> Result<()> {
        let mut inner = self.lock();
        inner
            .bindings
            .retain(|k, _| !super::common::paths_equal(k, iface));
        inner.restart_count += 1;
        Ok(())
    }

    fn launch_wizard(&self) -> Result<()> {
        Err(PlatformError("mock 无向导".to_string()))
    }

    fn is_elevated(&self) -> bool {
        true
    }

    // ---------- 显示器管理扩展(v0.2):内存态实现,供 UI/worker 测试设定期望值 ----------

    fn list_modes(&self, gdi: &str) -> Result<Vec<DisplayMode>> {
        let inner = self.lock();
        if !inner.displays.iter().any(|d| d.gdi_name == gdi) {
            return Err(PlatformError(format!("找不到显示器 {gdi}")));
        }
        if let Some(modes) = inner.modes.get(gdi) {
            return Ok(modes.clone());
        }
        // 未配置:回退为当前模式单项(保证下拉至少有当前值可选)
        let d = inner.displays.iter().find(|d| d.gdi_name == gdi).unwrap();
        Ok(vec![DisplayMode {
            w: d.w,
            h: d.h,
            refresh: d.refresh,
        }])
    }

    fn set_mode(&self, gdi: &str, mode: &DisplayMode) -> Result<()> {
        let mut inner = self.lock();
        let Some(d) = inner.displays.iter_mut().find(|d| d.gdi_name == gdi) else {
            return Err(PlatformError(format!("找不到显示器 {gdi}")));
        };
        d.w = mode.w;
        d.h = mode.h;
        d.refresh = mode.refresh;
        inner
            .mode_calls
            .push((gdi.to_string(), mode.w, mode.h, mode.refresh));
        Ok(())
    }

    fn apply_layout(&self, positions: &[(String, (i32, i32))]) -> Result<()> {
        if positions.is_empty() {
            return Ok(());
        }
        let mut inner = self.lock();
        // 全部 gdi 有效才应用(与真实批量语义一致:整体成功或整体失败)
        for (gdi, _) in positions {
            if !inner.displays.iter().any(|d| &d.gdi_name == gdi) {
                return Err(PlatformError(format!("找不到显示器 {gdi}")));
            }
        }
        for (gdi, (x, y)) in positions {
            let d = inner
                .displays
                .iter_mut()
                .find(|d| &d.gdi_name == gdi)
                .unwrap();
            d.pos = (*x, *y);
        }
        inner.layout_calls.push(positions.to_vec());
        Ok(())
    }

    fn set_primary(&self, gdi: &str) -> Result<()> {
        let mut inner = self.lock();
        let Some(target) = inner.displays.iter().find(|d| d.gdi_name == gdi) else {
            return Err(PlatformError(format!("找不到显示器 {gdi}")));
        };
        // 与 Windows 实现同一策略:目标屏移到 (0,0),其余屏平移保持相对布局
        let (dx, dy) = (-target.pos.0, -target.pos.1);
        for d in inner.displays.iter_mut() {
            d.pos = (d.pos.0 + dx, d.pos.1 + dy);
            d.primary = d.gdi_name == gdi;
        }
        inner.primary_calls.push(gdi.to_string());
        Ok(())
    }

    fn list_scale_percent(&self, gdi: &str) -> Result<Option<Vec<u32>>> {
        let inner = self.lock();
        if !inner.displays.iter().any(|d| d.gdi_name == gdi) {
            return Err(PlatformError(format!("找不到显示器 {gdi}")));
        }
        Ok(inner.scale_options.clone())
    }

    fn set_scale_percent(&self, gdi: &str, percent: u32) -> Result<()> {
        let mut inner = self.lock();
        // None = 模拟平台不可改(worker 应提示"系统限制");先读档位再借用 displays
        let Some(options) = &inner.scale_options else {
            return Err(PlatformError("系统限制,暂不支持修改缩放".to_string()));
        };
        if !options.contains(&percent) {
            return Err(PlatformError(format!(
                "缩放 {percent}% 不在支持档位 {options:?} 内"
            )));
        }
        let Some(d) = inner.displays.iter_mut().find(|d| d.gdi_name == gdi) else {
            return Err(PlatformError(format!("找不到显示器 {gdi}")));
        };
        d.scale_percent = percent;
        inner.scale_calls.push((gdi.to_string(), percent));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TV_IFACE: &str =
        "\\\\?\\DISPLAY#LTN0001#5&36cc228&3&UID769#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
    const HID_IFACE: &str =
        "\\\\?\\HID#VID_1D50&PID_8572#8&10381e67&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";

    #[test]
    fn mock_binding_state_is_self_consistent() {
        let p = MockPlatform::new()
            .with_display(mock_display(
                r"\\.\DISPLAY2",
                TV_IFACE,
                "LTM TV",
                2160,
                1080,
                270,
            ))
            .with_touch(mock_touch(HID_IFACE, "VID_1D50&PID_8572", "touch"));
        // 未绑定:无 Digimon 值、无运行时映射
        let t = p.list_touch().unwrap().remove(0);
        assert!(t.digimon_value.is_none());
        assert!(t.current_display.is_none());
        // 绑定后:注册表值与运行时映射同时出现
        p.bind_touch(HID_IFACE, TV_IFACE).unwrap();
        let t = p.list_touch().unwrap().remove(0);
        assert_eq!(t.digimon_value.as_deref(), Some(TV_IFACE));
        assert_eq!(t.current_display.as_deref(), Some(r"\\.\DISPLAY2"));
        // 运行时映射丢失(瞬态):注册表值仍在
        p.lock().runtime_lost.insert(HID_IFACE.to_string());
        let t = p.list_touch().unwrap().remove(0);
        assert!(t.current_display.is_none());
        assert!(t.digimon_value.is_some());
        // 解绑后:两者都消失
        p.unbind_touch(HID_IFACE).unwrap();
        let t = p.list_touch().unwrap().remove(0);
        assert!(t.digimon_value.is_none());
        assert!(t.current_display.is_none());
    }

    #[test]
    fn mock_rotation_swaps_dimensions() {
        let p = MockPlatform::new().with_display(mock_display(
            r"\\.\DISPLAY1",
            r"\\?\DISPLAY#A#1",
            "A",
            3840,
            2160,
            0,
        ));
        p.set_rotation(r"\\.\DISPLAY1", 270).unwrap();
        // 注意:guard 只在块内存活,避免同线程二次 lock() 死锁
        let (rotation, wh) = {
            let inner = p.lock();
            let d = &inner.displays[0];
            (d.rotation, (d.w, d.h))
        };
        assert_eq!(rotation, 270);
        assert_eq!(wh, (2160, 3840));
        assert_eq!(p.lock().rotation_calls.len(), 1);
        // 非法角度被拒绝
        assert!(p.set_rotation(r"\\.\DISPLAY1", 45).is_err());
    }

    // ---------- 显示器管理扩展(步骤 4)----------

    fn mode(w: i32, h: i32, refresh: u32) -> DisplayMode {
        DisplayMode { w, h, refresh }
    }

    #[test]
    fn mock_list_modes_falls_back_to_current_mode() {
        let p = MockPlatform::new().with_display(mock_display(
            r"\\.\DISPLAY1",
            r"\\?\DISPLAY#A#1",
            "A",
            3840,
            2160,
            0,
        ));
        // 未配置模式表 → 当前模式单项
        assert_eq!(
            p.list_modes(r"\\.\DISPLAY1").unwrap(),
            vec![mode(3840, 2160, 0)]
        );
        // 配置后按配置返回
        let p = p.with_modes(
            r"\\.\DISPLAY1",
            vec![mode(1920, 1080, 60), mode(3840, 2160, 120)],
        );
        assert_eq!(
            p.list_modes(r"\\.\DISPLAY1").unwrap(),
            vec![mode(1920, 1080, 60), mode(3840, 2160, 120)]
        );
        // 未知显示器报错
        assert!(p.list_modes(r"\\.\DISPLAY9").is_err());
    }

    #[test]
    fn mock_set_mode_updates_wh_refresh_and_keeps_rotation() {
        let p = MockPlatform::new().with_display(mock_display(
            r"\\.\DISPLAY1",
            r"\\?\DISPLAY#A#1",
            "A",
            3840,
            2160,
            270,
        ));
        p.set_mode(r"\\.\DISPLAY1", &mode(2560, 1440, 120)).unwrap();
        let (wh_refresh, pos, calls) = {
            let inner = p.lock();
            let d = &inner.displays[0];
            ((d.w, d.h, d.refresh), d.pos, inner.mode_calls.clone())
        };
        // 只改分辨率/刷新率:旋转与位置不动
        assert_eq!(wh_refresh, (2560, 1440, 120));
        assert_eq!(pos, (0, 0));
        assert_eq!(calls, vec![(r"\\.\DISPLAY1".to_string(), 2560, 1440, 120)]);
        assert!(p.set_mode(r"\\.\DISPLAY9", &mode(1, 1, 60)).is_err());
    }

    #[test]
    fn mock_apply_layout_moves_only_listed_displays() {
        let mut a = mock_display(r"\\.\DISPLAY1", r"\\?\DISPLAY#A#1", "A", 1920, 1080, 0);
        a.pos = (0, 0);
        let mut b = mock_display(r"\\.\DISPLAY2", r"\\?\DISPLAY#B#1", "B", 1920, 1080, 0);
        b.pos = (1920, 0);
        let p = MockPlatform::new().with_displays_from(vec![a, b]);
        // 只移动 DISPLAY2;DISPLAY1 不在批次里保持原位
        p.apply_layout(&[(r"\\.\DISPLAY2".to_string(), (0, 1080))])
            .unwrap();
        let positions = {
            let inner = p.lock();
            (
                inner.displays[0].pos,
                inner.displays[1].pos,
                inner.layout_calls.clone(),
            )
        };
        assert_eq!(positions.0, (0, 0));
        assert_eq!(positions.1, (0, 1080));
        assert_eq!(
            positions.2,
            vec![vec![(r"\\.\DISPLAY2".to_string(), (0, 1080))]]
        );
        // 空 = 不动
        p.apply_layout(&[]).unwrap();
        assert_eq!(p.lock().layout_calls.len(), 1);
        // 未知显示器整体失败(不产生部分应用)
        assert!(p
            .apply_layout(&[(r"\\.\DISPLAY9".to_string(), (0, 0))])
            .is_err());
    }

    #[test]
    fn mock_set_primary_moves_target_to_origin_and_shifts_rest() {
        let mut a = mock_display(r"\\.\DISPLAY1", r"\\?\DISPLAY#A#1", "A", 1920, 1080, 0);
        a.pos = (1920, 0);
        a.primary = true;
        let mut b = mock_display(r"\\.\DISPLAY2", r"\\?\DISPLAY#B#1", "B", 1920, 1080, 0);
        b.pos = (3840, 0);
        let p = MockPlatform::new().with_displays_from(vec![a, b]);
        p.set_primary(r"\\.\DISPLAY2").unwrap();
        let (pos_a, pos_b, prim_a, prim_b, calls) = {
            let inner = p.lock();
            (
                inner.displays[0].pos,
                inner.displays[1].pos,
                inner.displays[0].primary,
                inner.displays[1].primary,
                inner.primary_calls.clone(),
            )
        };
        // b 移到 (0,0),a 平移同样位移(-3840+1920=-1920),相对布局保持
        assert_eq!(pos_b, (0, 0));
        assert_eq!(pos_a, (-1920, 0));
        assert!(prim_b && !prim_a);
        assert_eq!(calls, vec![r"\\.\DISPLAY2".to_string()]);
        assert!(p.set_primary(r"\\.\DISPLAY9").is_err());
    }

    #[test]
    fn mock_scale_roundtrip_and_readonly() {
        let p = MockPlatform::new().with_display(mock_display(
            r"\\.\DISPLAY1",
            r"\\?\DISPLAY#A#1",
            "A",
            3840,
            2160,
            0,
        ));
        // 默认档位可用
        assert_eq!(
            p.list_scale_percent(r"\\.\DISPLAY1").unwrap(),
            Some(vec![100, 125, 150])
        );
        p.set_scale_percent(r"\\.\DISPLAY1", 150).unwrap();
        assert_eq!(p.lock().displays[0].scale_percent, 150);
        // 非档位值被拒绝
        assert!(p.set_scale_percent(r"\\.\DISPLAY1", 133).is_err());
        // None = 平台不可改(worker 应提示"系统限制")
        let p = p.with_scale_options(None);
        assert_eq!(p.list_scale_percent(r"\\.\DISPLAY1").unwrap(), None);
    }
}
