//! 核心数据模型 + 命令通道 + 后台 worker 线程。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::logging;
use crate::platform::Platform;
use crate::repair;
use crate::store::{HotkeyBinding, Settings};

pub type SharedState = Arc<Mutex<UiState>>;

#[derive(Clone, Debug, Default, Serialize)]
pub struct DisplayInfo {
    /// \\.\DISPLAY2
    pub gdi_name: String,
    /// \??\DISPLAY#LTN0001#...#{monitor guid}(Digimon 绑定值的数据格式)
    pub iface_path: String,
    /// EDID 名称,如 "LTM TV"
    pub edid_name: String,
    /// 当前方向下的分辨率
    pub w: i32,
    pub h: i32,
    pub refresh: u32,
    pub pos: (i32, i32),
    /// 0/90/180/270
    pub rotation: u32,
    pub primary: bool,
    /// 缩放百分比(96dpi = 100%)
    pub scale_percent: u32,
}

impl DisplayInfo {
    /// 自定义名的存储键(design §2):EDID 名优先;无 EDID 时退回显示器接口路径
    /// (完整路径,稳定且唯一)。
    pub fn name_key(&self) -> String {
        if self.edid_name.is_empty() {
            self.iface_path.clone()
        } else {
            self.edid_name.clone()
        }
    }
    pub fn is_landscape(&self) -> bool {
        self.w >= self.h
    }
    /// 面板物理朝向(排除当前旋转的影响):原生竖屏面板在 90°/270° 旋转后是横向。
    pub fn native_is_landscape(&self) -> bool {
        let eff = self.w >= self.h;
        if matches!(self.rotation, 90 | 270) {
            !eff
        } else {
            eff
        }
    }
    /// 指定旋转角下的方向文案(按面板物理朝向推算,而非假设 0°=横向)。
    pub fn orientation_label_for(&self, rot: u32) -> String {
        let eff_landscape =
            crate::platform::common::effective_landscape(self.native_is_landscape(), rot);
        let word = if eff_landscape { "横向" } else { "纵向" };
        match rot {
            0 => format!("{word} 0°"),
            90 => format!("{word} 90°"),
            180 => {
                if eff_landscape {
                    "倒向 180°".to_string()
                } else {
                    format!("{word}倒置 180°")
                }
            }
            270 => format!("{word} 270°"),
            _ => "未知".to_string(),
        }
    }
    pub fn rotation_label(&self) -> String {
        self.orientation_label_for(self.rotation)
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct TouchInfo {
    /// \??\HID#VID_..&PID_..#<实例>#{hid guid}
    pub interface_path: String,
    /// VID_1D50&PID_8572
    pub vid_pid: String,
    pub product: String,
    /// 实际映射到的显示器 gdi_name(GetPointerDeviceRects 交集)
    pub current_display: Option<String>,
    /// Digimon 注册表中当前存的显示器接口路径(若有)
    pub digimon_value: Option<String>,
}

#[derive(Clone, Default)]
pub struct UiState {
    pub displays: Vec<DisplayInfo>,
    pub touches: Vec<TouchInfo>,
    pub settings: Settings,
    pub issues: Vec<String>,
    pub busy: bool,
    pub elevated: bool,
    pub identify_until: Option<Instant>,
    pub wizard_hint: Option<String>,
    pub last_refresh: Option<Instant>,
    /// 自启状态缓存(worker 查询 schtasks 后填)
    pub autostart_enabled: Option<bool>,
    /// GUI 一次性提示
    pub notice: Option<String>,
    /// 托盘"退出"已请求:GUI 收到关闭请求时不再取消,让 eframe 真正退出(R15)
    pub exit_requested: bool,
    /// 托盘图标未注册(watchdog 探测失败):GUI 显示横幅与 Win11 溢出区指引
    pub tray_missing: bool,
    /// 模式变更待确认(黑屏保护,PRD R5):15 秒内未确认/还原则 worker 自动回退。
    /// UI 据此显示倒计时横幅(保留/还原)。
    pub pending_confirm: Option<PendingModeConfirm>,
    /// 每屏可用显示模式缓存(key = gdi_name;worker 在 finish_no_repair 填充,
    /// 查询失败不写入 → UI 降级为只读文本)。
    pub modes: BTreeMap<String, Vec<DisplayMode>>,
    /// 每屏缩放档位缓存(key = gdi_name;平台不可改(Ok(None))或查询失败不写入
    /// → UI 降级为只读文本「系统限制」)。
    pub scale_options: BTreeMap<String, Vec<u32>>,
}

/// 可用显示模式(分辨率 + 刷新率),Platform::list_modes 返回(design §1)。
/// 宽高与 DisplayInfo.w/h 同一坐标系(当前旋转方向下的显示分辨率)。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct DisplayMode {
    pub w: i32,
    pub h: i32,
    pub refresh: u32,
}

/// 模式变更黑屏保护(PRD R5):应用新模式后 15 秒内未确认则自动回退 previous。
#[derive(Clone, Debug)]
pub struct PendingModeConfirm {
    /// 应用新模式的目标显示器
    pub gdi: String,
    /// 应用前的模式(回退目标)
    pub previous: DisplayMode,
    /// 确认截止时刻(超时由 worker 的 dispatch 循环检查)
    pub until: Instant,
}

/// 模式确认窗口时长(秒)
pub const MODE_CONFIRM_SECS: u64 = 15;

/// 触控绑定状态徽标(R6:以「注册表绑定值」与「实际映射」为准;
/// 与触控档案目标的比对仍由 compute_issues 负责,不在此混入)。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindStatus {
    /// 注册表值存在,且解析目标与实际映射一致
    BoundOk,
    /// 注册表有值,但尚未获得实际映射(设备可能仍在重启)
    PendingVerify,
    /// 注册表目标 ≠ 实际映射(含注册表目标显示器不在当前拓扑)
    Mismatch,
    /// 无注册表绑定值
    Unbound,
}

impl UiState {
    pub fn find_display(&self, gdi: &str) -> Option<&DisplayInfo> {
        self.displays.iter().find(|d| d.gdi_name == gdi)
    }
    /// 友好名主标识(R2):自定义名 > EDID 名 > "显示器 N"。
    /// 委托至自由函数 [`friendly_display_name`](供 CLI 等无 UiState 上下文复用)。
    pub fn display_name(&self, gdi: &str) -> String {
        friendly_display_name(&self.displays, &self.settings, gdi)
    }
    /// 短标签(识别浮层/托盘用):自定义名 > EDID 名 > 序号数字
    /// (浮层自带大编号,无名显示器不再重复"显示器"前缀)。
    pub fn short_label(&self, gdi: &str) -> String {
        match self.find_display(gdi) {
            Some(d) => {
                if let Some(name) = custom_display_name(&self.settings, d) {
                    return name;
                }
                if !d.edid_name.is_empty() {
                    return d.edid_name.clone();
                }
                display_ordinal(&self.displays, &d.gdi_name).to_string()
            }
            None => gdi.to_string(),
        }
    }
    /// "显示器 N" 的 N:公开供识别浮层使用(浮层大编号与「显示器 N」命名保持一致)。
    pub fn ordinal_of(&self, gdi: &str) -> usize {
        display_ordinal(&self.displays, gdi)
    }
    pub fn is_tv(&self, d: &DisplayInfo) -> bool {
        !d.edid_name.is_empty()
            && d.edid_name
                .to_ascii_lowercase()
                .contains(&self.settings.tv_match.to_ascii_lowercase())
            && !self.settings.tv_match.trim().is_empty()
    }
}

/// 已设置且非空白的自定义名(未设置/空白返回 None)。
fn custom_display_name(settings: &Settings, d: &DisplayInfo) -> Option<String> {
    settings
        .display_names
        .get(&d.name_key())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// "显示器 N" 的 N:按位置排序(先 y 后 x,行优先)后的 1 起序号;
/// 找不到时回退 1(防御:调用方传入不在枚举中的 gdi)。
pub fn display_ordinal(displays: &[DisplayInfo], gdi: &str) -> usize {
    let mut sorted: Vec<&DisplayInfo> = displays.iter().collect();
    sorted.sort_by_key(|d| (d.pos.1, d.pos.0));
    sorted
        .iter()
        .position(|d| d.gdi_name == gdi)
        .map_or(1, |i| i + 1)
}

/// 友好名(R2 主标识):自定义名 > EDID 名 > "显示器 N"
/// (N = 按 pos 排序的 1 起序号)。`\\.\DISPLAYx` 不作为主标识,仅保留在
/// gdi_name 字段。自由函数版供 CLI 等无 UiState 上下文的调用方复用;
/// `UiState::display_name` 委托至此,两处行为始终一致。
pub fn friendly_display_name(displays: &[DisplayInfo], settings: &Settings, gdi: &str) -> String {
    match displays.iter().find(|d| d.gdi_name == gdi) {
        Some(d) => {
            if let Some(name) = custom_display_name(settings, d) {
                return name;
            }
            if !d.edid_name.is_empty() {
                return d.edid_name.clone();
            }
            format!("显示器 {}", display_ordinal(displays, gdi))
        }
        None => gdi.to_string(),
    }
}

/// UI / 托盘 / watcher → worker
#[derive(Clone, Debug)]
pub enum Command {
    Refresh,
    Rotate {
        gdi: String,
        rotation: u32,
    },
    RotateStep {
        gdi: String,
        clockwise: bool,
    },
    /// 热键:把触控屏旋转 90°(watcher::command_for_action 构造)
    RotateTouch90,
    Bind {
        iface: String,
        monitor_iface: String,
    },
    Unbind {
        iface: String,
    },
    LaunchWizard,
    Repair,
    Identify,
    ShowWindow,
    ExitApp,
    SetAutoRepair(bool),
    SetAutoOrientation(bool),
    SetStartHidden(bool),
    SetTvMatch(String),
    /// 设置显示器自定义名(key 见 DisplayInfo::name_key;空白名 = 清除自定义)
    SetDisplayName {
        key: String,
        name: String,
    },
    /// 设置分辨率/刷新率(方向/位置不变;worker 负责 15 秒确认与回退)
    SetMode {
        gdi: String,
        w: i32,
        h: i32,
        refresh: u32,
    },
    /// 模式变更 15 秒内确认保留
    ConfirmMode {
        gdi: String,
    },
    /// 模式变更超时/手动还原(带还原参数;worker 超时自动回退也构造)
    RevertMode {
        gdi: String,
        w: i32,
        h: i32,
        refresh: u32,
    },
    /// 应用布局图拖拽结果(gdi → 新位置)
    ApplyLayout(Vec<(String, (i32, i32))>),
    /// 设为主屏
    SetPrimary {
        gdi: String,
    },
    /// 设置缩放档位(百分比,96dpi = 100%)
    SetScale {
        gdi: String,
        percent: u32,
    },
    /// 主窗口始终置顶(开/关;置顶实现 = egui WindowLevel 视口命令)
    SetAlwaysOnTop(bool),
    /// 热键:切换主窗口置顶(worker 读当前状态取反后转 SetAlwaysOnTop)
    ToggleAlwaysOnTop,
    /// 按 settings.hotkeys 全量重载热键注册(worker 启动与配置变更时)
    ReloadHotkeys,
    /// 修改热键表第 index 项并即时生效(保存 + 重注册)
    SetHotkey {
        index: usize,
        binding: HotkeyBinding,
    },
    /// 热键:循环应用下一个场景档案(watcher::command_for_action 构造)
    CycleProfile,
    /// 热键:触控屏左转 90°(watcher::command_for_action 构造)
    RotateTouchLeft,
    /// 热键:触控屏右转 90°(watcher::command_for_action 构造)
    RotateTouchRight,
    /// 热键:触控屏转到 0°(watcher::command_for_action 构造)
    RotateTouch0,
    /// 热键:触控屏转到 180°(watcher::command_for_action 构造)
    RotateTouch180,
    /// 勾选/取消"记住此方向"(按显示器)
    RememberOrientation {
        gdi: String,
        remember: bool,
    },
    EnableAutostart(bool),
    /// 导出配置到文件(None = 默认路径 config 目录下 touchbind-export-v1.json)
    ExportConfig(Option<PathBuf>),
    /// 从导出文件导入配置并热生效(方向恢复 + 触控修复)
    ImportConfig(PathBuf),
    /// 场景档案:把当前方向记忆 + 触控档案存为命名场景
    SaveProfile(String),
    /// 场景档案:载入场景并热生效
    ApplyProfile(String),
    /// 场景档案:删除场景
    DeleteProfile(String),
    OpenConfigDir,
}

/// worker → 托盘线程
#[derive(Clone, Debug)]
pub enum TrayCommand {
    /// 根据当前状态重建菜单 + 更新 tooltip
    Update,
    /// 气泡通知
    Notify(String),
}

/// 解析托盘菜单 ID 为 Command(与 tray.rs 的编码规则一致)。
/// 格式:动作|参数1|参数2...(路径中的 \| 字符不会出现在设备/显示器路径中)
pub fn command_from_menu_id(id: &str) -> Option<Command> {
    let parts: Vec<&str> = id.splitn(3, '|').collect();
    match parts[0] {
        "open" => Some(Command::ShowWindow),
        "exit" => Some(Command::ExitApp),
        "refresh" => Some(Command::Refresh),
        "identify" => Some(Command::Identify),
        "repair" => Some(Command::Repair),
        "wizard" => Some(Command::LaunchWizard),
        "autorepair" => Some(Command::SetAutoRepair(parts.get(1)? == &"1")),
        "autostart" => Some(Command::EnableAutostart(parts.get(1)? == &"1")),
        // 托盘置顶开关(top|1 = 开,top|0 = 关)
        "top" => Some(Command::SetAlwaysOnTop(parts.get(1)? == &"1")),
        "rotate" => Some(Command::Rotate {
            gdi: parts.get(1)?.to_string(),
            rotation: parts.get(2)?.parse().ok()?,
        }),
        "unbind" => Some(Command::Unbind {
            iface: parts.get(1)?.to_string(),
        }),
        "bind" => Some(Command::Bind {
            iface: parts.get(1)?.to_string(),
            monitor_iface: parts.get(2)?.to_string(),
        }),
        // 场景名允许含 '|' :splitn(3) 后把剩余部分拼回
        "profile" => Some(Command::ApplyProfile(parts[1..].join("|"))),
        _ => None,
    }
}

/// 拓扑签名:显示器(GDI,方向)+ 触控(VID/PID,当前映射)的快照,
/// 用于判断是否需要触发自动修复。必须始终从同一次枚举的数据构建。
fn topology_signature(displays: &[DisplayInfo], touches: &[TouchInfo]) -> String {
    format!(
        "{:?}|{:?}",
        displays
            .iter()
            .map(|d| (d.gdi_name.clone(), d.rotation))
            .collect::<Vec<_>>(),
        touches
            .iter()
            .map(|t| (t.vid_pid.clone(), t.current_display.clone()))
            .collect::<Vec<_>>()
    )
}

pub struct Worker {
    pub state: SharedState,
    pub cmd_rx: std::sync::mpsc::Receiver<Command>,
    pub tray_tx: std::sync::mpsc::Sender<TrayCommand>,
    pub platform: Arc<dyn Platform>,
    pub ctx: egui::Context,
    last_repair_attempt: Option<Instant>,
    last_signature: String,
}

pub fn spawn_worker(
    state: SharedState,
    platform: Arc<dyn Platform>,
    ctx: egui::Context,
    tray_tx: std::sync::mpsc::Sender<TrayCommand>,
    cmd_rx: std::sync::mpsc::Receiver<Command>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut worker = Worker {
            state,
            cmd_rx,
            tray_tx,
            platform,
            ctx,
            last_repair_attempt: None,
            last_signature: String::new(),
        };
        worker.run();
    })
}

impl Worker {
    fn run(&mut self) {
        // 启动即按配置注册全局热键(design §4:启动与配置变更都走 set_hotkeys)
        self.dispatch(Command::ReloadHotkeys);
        // 启动时按配置应用一次窗口置顶(design §5)
        if self.state.lock().unwrap().settings.always_on_top {
            self.dispatch(Command::SetAlwaysOnTop(true));
        }
        // 首次刷新
        self.dispatch(Command::Refresh);
        loop {
            // 托盘菜单/点击事件 → Command(muda 全局 channel,跨平台)
            crate::tray::poll_global_events(|cmd| self.dispatch(cmd));
            match self.cmd_rx.recv_timeout(Duration::from_millis(150)) {
                Ok(cmd) => self.dispatch(cmd),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
            // 模式变更 15 秒确认窗口(黑屏保护):每轮 tick 轻量检查一次
            self.check_pending_confirm();
        }
    }

    pub fn dispatch(&mut self, cmd: Command) {
        match cmd {
            Command::Refresh => self.do_refresh(),
            Command::Rotate { gdi, rotation } => self.do_rotate(&gdi, rotation),
            Command::RotateStep { gdi, clockwise } => {
                let cur = {
                    let st = self.state.lock().unwrap();
                    st.find_display(&gdi).map(|d| d.rotation).unwrap_or(0)
                };
                // DMDO_90 为逆时针内容旋转;⟲(左转)取 +90,⟳(右转)取 -90
                let next = if clockwise {
                    (cur + 270) % 360
                } else {
                    (cur + 90) % 360
                };
                self.do_rotate(&gdi, next);
            }
            Command::RotateTouch90 => {
                self.do_rotate_touch(|cur| (cur + 90) % 360);
            }
            // 热键动作变体:左转 +90 / 右转 -90(与 RotateStep 的 ⟲/⟳ 约定一致),
            // 0°/180° 为绝对目标
            Command::RotateTouchLeft => {
                self.do_rotate_touch(|cur| (cur + 90) % 360);
            }
            Command::RotateTouchRight => {
                self.do_rotate_touch(|cur| (cur + 270) % 360);
            }
            Command::RotateTouch0 => self.do_rotate_touch(|_| 0),
            Command::RotateTouch180 => self.do_rotate_touch(|_| 180),
            Command::Bind {
                iface,
                monitor_iface,
            } => self.do_bind(&iface, &monitor_iface, None),
            Command::Unbind { iface } => self.do_unbind(&iface),
            Command::LaunchWizard => self.do_launch_wizard(),
            Command::Repair => {
                self.do_repair(true);
                self.do_refresh();
            }
            Command::Identify => self.do_identify(),
            Command::ShowWindow => {
                self.ctx
                    .send_viewport_cmd(egui::ViewportCommand::Visible(true));
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            Command::ExitApp => {
                logging::info("退出(TouchBind)");
                // 标记真退出:GUI 的 close 处理器看到此标记后不再 CancelClose(R15)
                self.state.lock().unwrap().exit_requested = true;
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Command::SetAutoRepair(v) => {
                let notify = {
                    let mut st = self.state.lock().unwrap();
                    st.settings.auto_repair = v;
                    crate::store::save(&st.settings);
                    v
                };
                logging::info(&format!("自动修复: {}", if notify { "开" } else { "关" }));
                let _ = self.tray_tx.send(TrayCommand::Update);
            }
            Command::SetAutoOrientation(v) => {
                let mut st = self.state.lock().unwrap();
                st.settings.auto_orientation = v;
                crate::store::save(&st.settings);
                logging::info(&format!("方向记忆恢复: {}", if v { "开" } else { "关" }));
            }
            Command::SetStartHidden(v) => {
                let mut st = self.state.lock().unwrap();
                st.settings.start_hidden = v;
                crate::store::save(&st.settings);
            }
            Command::SetTvMatch(v) => {
                let mut st = self.state.lock().unwrap();
                st.settings.tv_match = v;
                crate::store::save(&st.settings);
            }
            Command::SetDisplayName { key, name } => {
                let trimmed = name.trim().to_string();
                let mut st = self.state.lock().unwrap();
                if trimmed.is_empty() {
                    st.settings.display_names.remove(&key);
                } else {
                    st.settings
                        .display_names
                        .insert(key.clone(), trimmed.clone());
                }
                crate::store::save(&st.settings);
                logging::info(&format!(
                    "显示器命名已更新:{key} → {}",
                    if trimmed.is_empty() {
                        "(清除)"
                    } else {
                        &trimmed
                    }
                ));
                let _ = self.tray_tx.send(TrayCommand::Update);
            }
            Command::SetMode { gdi, w, h, refresh } => {
                self.do_set_mode(&gdi, w, h, refresh);
            }
            Command::ConfirmMode { gdi } => {
                let mut st = self.state.lock().unwrap();
                match st.pending_confirm.take() {
                    Some(p) if p.gdi == gdi => {
                        logging::info(&format!("已保留 {gdi} 的新模式(黑屏保护解除)"));
                    }
                    other => {
                        // 不属于该屏的待确认继续保留
                        st.pending_confirm = other;
                        logging::warn(&format!("ConfirmMode({gdi}):没有匹配的待确认模式"));
                    }
                }
            }
            Command::RevertMode { gdi, w, h, refresh } => {
                self.state.lock().unwrap().pending_confirm = None;
                self.do_set_mode_inner(
                    &gdi,
                    DisplayMode { w, h, refresh },
                    &format!("还原 {gdi} 模式 → {w}x{h}@{refresh}"),
                );
            }
            Command::ApplyLayout(positions) => {
                if positions.is_empty() {
                    return; // 空布局 = 不动,也无需重绘
                }
                let brief = positions
                    .iter()
                    .map(|(g, p)| format!("{g}({},{})", p.0, p.1))
                    .collect::<Vec<_>>()
                    .join(", ");
                {
                    let mut st = self.state.lock().unwrap();
                    st.busy = true;
                }
                match self.platform.apply_layout(&positions) {
                    Ok(()) => {
                        logging::info(&format!("已应用布局: {brief}"));
                        self.force_refresh();
                    }
                    Err(e) => {
                        logging::error(&format!("应用布局失败: {e}"));
                        let mut st = self.state.lock().unwrap();
                        st.busy = false;
                        st.notice = Some(format!("应用布局失败: {e}"));
                    }
                }
            }
            Command::SetPrimary { gdi } => {
                let name = {
                    let st = self.state.lock().unwrap();
                    st.display_name(&gdi)
                };
                {
                    let mut st = self.state.lock().unwrap();
                    st.busy = true;
                }
                match self.platform.set_primary(&gdi) {
                    Ok(()) => {
                        logging::info(&format!("已将 {name} 设为主屏"));
                        self.force_refresh();
                    }
                    Err(e) => {
                        logging::error(&format!("设为主屏失败: {e}"));
                        let mut st = self.state.lock().unwrap();
                        st.busy = false;
                        st.notice = Some(format!("设为主屏失败: {e}"));
                    }
                }
            }
            Command::SetScale { gdi, percent } => {
                self.do_set_scale(&gdi, percent);
            }
            Command::SetAlwaysOnTop(v) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.settings.always_on_top = v;
                    crate::store::save(&st.settings);
                }
                // 置顶由 worker 直接向视口下发命令(egui 0.36 WindowLevel)
                self.ctx
                    .send_viewport_cmd(egui::ViewportCommand::WindowLevel(if v {
                        egui::WindowLevel::AlwaysOnTop
                    } else {
                        egui::WindowLevel::Normal
                    }));
                logging::info(&format!("窗口置顶: {}", if v { "开" } else { "关" }));
                let _ = self.tray_tx.send(TrayCommand::Update);
            }
            Command::ToggleAlwaysOnTop => {
                // 读当前状态取反后走 SetAlwaysOnTop 既有处理(保存 + WindowLevel + 托盘更新)。
                // WindowLevel 视口命令对已隐藏到托盘的窗口同样有效,无需先显示窗口。
                let v = self.state.lock().unwrap().settings.always_on_top;
                self.dispatch(Command::SetAlwaysOnTop(!v));
            }
            Command::ReloadHotkeys => {
                let hotkeys = self.state.lock().unwrap().settings.hotkeys.clone();
                // 非 Windows 为无操作存根;Windows 侧由 watcher 线程记录注册结果
                crate::watcher::set_hotkeys(hotkeys);
            }
            Command::SetHotkey { index, binding } => {
                let ok = {
                    let mut st = self.state.lock().unwrap();
                    match st.settings.hotkeys.get_mut(index) {
                        Some(slot) => {
                            *slot = binding;
                            crate::store::save(&st.settings);
                            true
                        }
                        None => false,
                    }
                };
                if ok {
                    // 保存后全量重注册(即时生效)
                    let hotkeys = self.state.lock().unwrap().settings.hotkeys.clone();
                    crate::watcher::set_hotkeys(hotkeys);
                } else {
                    logging::warn(&format!("热键修改失败:下标 {index} 越界"));
                }
            }
            Command::CycleProfile => {
                // 按 BTreeMap 键升序循环:当前档案 = 内容与顶层 prefs 一致的第一个;
                // 无匹配(用户手动改过设置)则从头开始
                let next = {
                    let st = self.state.lock().unwrap();
                    next_profile_name(&st.settings)
                };
                match next {
                    Some(name) => self.dispatch(Command::ApplyProfile(name)),
                    None => {
                        let msg = "没有场景档案,请先在 GUI 中保存一个场景".to_string();
                        logging::warn(&format!("循环应用场景档案: {msg}"));
                        self.state.lock().unwrap().notice = Some(msg);
                    }
                }
            }
            Command::RememberOrientation { gdi, remember } => {
                let (edid, rotation) = {
                    let st = self.state.lock().unwrap();
                    match st.find_display(&gdi) {
                        Some(d) => (d.edid_name.clone(), d.rotation),
                        None => return,
                    }
                };
                if edid.is_empty() {
                    logging::warn("该显示器无 EDID 名称,无法记住方向");
                    return;
                }
                let mut st = self.state.lock().unwrap();
                if remember {
                    st.settings.orientation_prefs.insert(edid.clone(), rotation);
                    logging::info(&format!("已记住 {edid} 的方向 {}°", rotation));
                } else {
                    st.settings.orientation_prefs.remove(&edid);
                    logging::info(&format!("已删除 {edid} 的方向记忆"));
                }
                crate::store::save(&st.settings);
                let _ = self.tray_tx.send(TrayCommand::Update);
            }
            Command::EnableAutostart(enable) => {
                let r = crate::autostart::set_enabled(enable);
                let mut st = self.state.lock().unwrap();
                match r {
                    Ok(()) => {
                        st.autostart_enabled = Some(enable);
                        st.notice = Some(if enable {
                            "已开启开机自启".to_string()
                        } else {
                            "已关闭开机自启".to_string()
                        });
                        logging::info(if enable {
                            "已开启开机自启(计划任务)"
                        } else {
                            "已关闭开机自启"
                        });
                    }
                    Err(e) => {
                        st.notice = Some(format!("自启设置失败: {e}"));
                        logging::error(&format!("自启设置失败: {e}"));
                    }
                }
                let _ = self.tray_tx.send(TrayCommand::Update);
            }
            Command::ExportConfig(path) => {
                let target = path
                    .unwrap_or_else(|| crate::store::config_dir().join("touchbind-export-v1.json"));
                let settings = self.state.lock().unwrap().settings.clone();
                let msg = match crate::store::export_to(&target, &settings) {
                    Ok(()) => format!("已导出配置到 {}", target.display()),
                    Err(e) => format!("导出失败: {e}"),
                };
                logging::info(&msg);
                self.state.lock().unwrap().notice = Some(msg);
            }
            Command::ImportConfig(path) => match crate::store::import_from(&path) {
                Ok(new_settings) => {
                    {
                        let mut st = self.state.lock().unwrap();
                        st.settings = new_settings;
                        crate::store::save(&st.settings);
                    }
                    logging::info(&format!(
                        "已导入配置 {},正在应用(方向恢复 + 触控修复)…",
                        path.display()
                    ));
                    self.force_refresh();
                    let msg = format!("导入成功并已应用:{}", path.display());
                    logging::info(&msg);
                    self.state.lock().unwrap().notice = Some(msg);
                    let _ = self.tray_tx.send(TrayCommand::Update);
                }
                Err(e) => {
                    let msg = format!("导入失败: {e}");
                    logging::warn(&msg);
                    self.state.lock().unwrap().notice = Some(msg);
                }
            },
            Command::SaveProfile(name) => {
                let msg = {
                    let mut st = self.state.lock().unwrap();
                    crate::store::save_profile(&mut st.settings, &name);
                    crate::store::save(&st.settings);
                    format!("已保存场景「{name}」(方向记忆 + 触控档案)")
                };
                logging::info(&msg);
                self.state.lock().unwrap().notice = Some(msg);
                let _ = self.tray_tx.send(TrayCommand::Update);
            }
            Command::ApplyProfile(name) => {
                let exists = {
                    let mut st = self.state.lock().unwrap();
                    let ok = crate::store::apply_profile(&mut st.settings, &name);
                    if ok {
                        crate::store::save(&st.settings);
                    }
                    ok
                };
                if exists {
                    logging::info(&format!("应用场景「{name}」:载入方向记忆与触控档案并恢复…"));
                    self.force_refresh();
                    let msg = format!("场景「{name}」已应用");
                    logging::info(&msg);
                    self.state.lock().unwrap().notice = Some(msg);
                    let _ = self.tray_tx.send(TrayCommand::Update);
                } else {
                    let msg = format!("场景「{name}」不存在");
                    logging::warn(&msg);
                    self.state.lock().unwrap().notice = Some(msg);
                }
            }
            Command::DeleteProfile(name) => {
                let msg = {
                    let mut st = self.state.lock().unwrap();
                    if crate::store::delete_profile(&mut st.settings, &name) {
                        crate::store::save(&st.settings);
                        format!("已删除场景「{name}」")
                    } else {
                        format!("场景「{name}」不存在")
                    }
                };
                logging::info(&msg);
                self.state.lock().unwrap().notice = Some(msg);
                let _ = self.tray_tx.send(TrayCommand::Update);
            }
            Command::OpenConfigDir => {
                let dir = crate::store::config_dir();
                let _ = std::fs::create_dir_all(&dir);
                #[cfg(target_os = "windows")]
                let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                #[cfg(not(target_os = "windows"))]
                let _ = std::process::Command::new("xdg-open").arg(&dir).spawn();
            }
        }
        self.ctx.request_repaint();
    }

    /// 触控屏(热键/自动逻辑用):第一个触控设备当前映射到的显示器,
    /// 找不到时回退按 tv_match 匹配的显示器。
    fn find_touch_target(&self, st: &UiState) -> Option<String> {
        for t in &st.touches {
            if let Some(gdi) = &t.current_display {
                return Some(gdi.clone());
            }
        }
        st.displays
            .iter()
            .find(|d| st.is_tv(d))
            .map(|d| d.gdi_name.clone())
    }

    /// 热键旋转触控屏:next 由当前方向推算目标方向(相对步进或绝对角度)。
    fn do_rotate_touch(&mut self, next: impl FnOnce(u32) -> u32) {
        let gdi = {
            let st = self.state.lock().unwrap();
            self.find_touch_target(&st)
        };
        match gdi {
            Some(gdi) => {
                let cur = {
                    let st = self.state.lock().unwrap();
                    st.find_display(&gdi).map(|d| d.rotation).unwrap_or(0)
                };
                self.do_rotate(&gdi, next(cur));
            }
            None => logging::warn("热键旋转:未找到触控屏对应的显示器"),
        }
    }

    /// 设置模式(用户发起):记录当前模式 → 应用 → 刷新 → 进入 15 秒确认窗口。
    fn do_set_mode(&mut self, gdi: &str, w: i32, h: i32, refresh: u32) {
        let (name, previous) = {
            let st = self.state.lock().unwrap();
            (
                st.display_name(gdi),
                st.find_display(gdi).map(|d| DisplayMode {
                    w: d.w,
                    h: d.h,
                    refresh: d.refresh,
                }),
            )
        };
        let applied = self.do_set_mode_inner(
            gdi,
            DisplayMode { w, h, refresh },
            &format!("设置 {name} 模式 → {w}x{h}@{refresh}"),
        );
        if !applied {
            return;
        }
        // 黑屏保护(PRD R5):新模式 ≠ 原模式才进入确认窗口;previous 取自应用前枚举
        if let Some(prev) = previous {
            if (prev.w, prev.h, prev.refresh) == (w, h, refresh) {
                return;
            }
            let pending = PendingModeConfirm {
                gdi: gdi.to_string(),
                previous: prev,
                until: Instant::now() + Duration::from_secs(MODE_CONFIRM_SECS),
            };
            self.state.lock().unwrap().pending_confirm = Some(pending);
            let _ = self.tray_tx.send(TrayCommand::Notify(format!(
                "{name}:新模式 {w}x{h}@{refresh},{MODE_CONFIRM_SECS} 秒内未确认将自动还原"
            )));
        }
    }

    /// 应用一个模式并刷新枚举(SetMode 与 RevertMode 共用)。
    /// 返回 true = 应用成功(已刷新);false = 失败(已置 busy=false 与 notice)。
    fn do_set_mode_inner(&mut self, gdi: &str, mode: DisplayMode, what: &str) -> bool {
        logging::info(what);
        {
            let mut st = self.state.lock().unwrap();
            st.busy = true;
        }
        match self.platform.set_mode(gdi, &mode) {
            Ok(()) => {
                // 模式切换后稍候再枚举,给驱动一点稳定时间(与 do_rotate 的 600ms 一致)
                std::thread::sleep(Duration::from_millis(600));
                // 枚举失败时保留旧数据,避免 GUI 突然清空(与 do_rotate 相同策略)
                let displays = match self.platform.list_displays() {
                    Ok(v) => v,
                    Err(e) => {
                        logging::warn(&format!("模式变更后枚举显示器失败: {e}"));
                        self.state.lock().unwrap().displays.clone()
                    }
                };
                let touches = match self.platform.list_touch() {
                    Ok(v) => v,
                    Err(e) => {
                        logging::warn(&format!("模式变更后枚举触控设备失败: {e}"));
                        self.state.lock().unwrap().touches.clone()
                    }
                };
                self.last_signature = topology_signature(&displays, &touches);
                self.finish_no_repair(displays, touches, true);
                true
            }
            Err(e) => {
                logging::error(&format!("{what} 失败: {e}"));
                let mut st = self.state.lock().unwrap();
                st.busy = false;
                st.notice = Some(format!("{what} 失败: {e}"));
                false
            }
        }
    }

    /// 15 秒确认窗口超时检查(dispatch 循环每轮调用):过期 → 自动回退 previous。
    fn check_pending_confirm(&mut self) {
        let expired = {
            let st = self.state.lock().unwrap();
            st.pending_confirm
                .as_ref()
                .is_some_and(|p| Instant::now() >= p.until)
        };
        if !expired {
            return;
        }
        let pending = self.state.lock().unwrap().pending_confirm.take();
        let Some(p) = pending else {
            return;
        };
        logging::warn(&format!(
            "{p_gdi} 的模式变更 {MODE_CONFIRM_SECS} 秒内未确认,自动还原",
            p_gdi = p.gdi
        ));
        self.dispatch(Command::RevertMode {
            gdi: p.gdi.clone(),
            w: p.previous.w,
            h: p.previous.h,
            refresh: p.previous.refresh,
        });
        let name = {
            let st = self.state.lock().unwrap();
            st.display_name(&p.gdi)
        };
        self.state.lock().unwrap().notice = Some(format!(
            "{name} 模式已自动还原({MODE_CONFIRM_SECS} 秒内未确认)"
        ));
    }

    /// 设置缩放档位:list_scale_percent 为 None = 平台不可改(只读)→ 提示"系统限制"。
    fn do_set_scale(&mut self, gdi: &str, percent: u32) {
        let name = {
            let st = self.state.lock().unwrap();
            st.display_name(gdi)
        };
        match self.platform.list_scale_percent(gdi) {
            Ok(None) => {
                let msg = "系统限制,暂不支持修改缩放".to_string();
                logging::warn(&format!("{name}: {msg}"));
                self.state.lock().unwrap().notice = Some(msg);
            }
            Ok(Some(_)) => {
                logging::info(&format!("设置 {name} 缩放 → {percent}%"));
                {
                    let mut st = self.state.lock().unwrap();
                    st.busy = true;
                }
                match self.platform.set_scale_percent(gdi, percent) {
                    Ok(()) => {
                        logging::info(&format!("已设置 {name} 缩放 {percent}%"));
                        self.force_refresh();
                    }
                    Err(e) => {
                        logging::error(&format!("设置缩放失败: {e}"));
                        let mut st = self.state.lock().unwrap();
                        st.busy = false;
                        st.notice = Some(format!("设置缩放失败: {e}"));
                    }
                }
            }
            Err(e) => {
                logging::error(&format!("读取缩放档位失败: {e}"));
                self.state.lock().unwrap().notice = Some(format!("读取缩放档位失败: {e}"));
            }
        }
    }

    fn do_refresh(&mut self) {
        {
            let mut st = self.state.lock().unwrap();
            st.busy = true;
        }
        let displays = match self.platform.list_displays() {
            Ok(v) => v,
            Err(e) => {
                logging::error(&format!("枚举显示器失败: {e}"));
                Vec::new()
            }
        };
        let touches = match self.platform.list_touch() {
            Ok(v) => v,
            Err(e) => {
                logging::error(&format!("枚举触控设备失败: {e}"));
                Vec::new()
            }
        };

        // 方向记忆自动恢复(R7)
        let mut restored_any = false;
        if self.auto_orientation_on() {
            for d in &displays {
                let pref = {
                    let st = self.state.lock().unwrap();
                    st.settings.orientation_prefs.get(&d.edid_name).copied()
                };
                if let Some(pref) = pref {
                    if pref != d.rotation && (0..=270).contains(&pref) && !d.edid_name.is_empty() {
                        logging::info(&format!(
                            "方向恢复: {} 从 {}° 转到记忆方向 {}°",
                            d.edid_name, d.rotation, pref
                        ));
                        match self.platform.set_rotation(&d.gdi_name, pref) {
                            Ok(()) => {
                                restored_any = true;
                                std::thread::sleep(Duration::from_millis(600));
                            }
                            Err(e) => logging::warn(&format!("方向恢复失败: {e}")),
                        }
                    }
                }
            }
            // 旋转后重新枚举(触控映射矩形也随方向变化,touches 不能用旋转前的旧数据)
            let displays2 = self.platform.list_displays().unwrap_or(displays.clone());
            let touches = if restored_any {
                self.platform.list_touch().unwrap_or(touches.clone())
            } else {
                touches
            };
            self.finish_refresh(displays2, touches);
        } else {
            self.finish_refresh(displays, touches);
        }
    }

    fn auto_orientation_on(&self) -> bool {
        self.state.lock().unwrap().settings.auto_orientation
    }

    /// 强制执行一次完整刷新(方向恢复 + 自动修复),跳过拓扑签名/60s 节流。
    /// 用于"导入配置 / 应用场景"后的热生效路径。
    fn force_refresh(&mut self) {
        self.last_signature.clear();
        self.last_repair_attempt = None;
        self.do_refresh();
    }

    fn finish_refresh(&mut self, displays: Vec<DisplayInfo>, touches: Vec<TouchInfo>) {
        // 触控档案自动修复(R8):仅当拓扑签名变化或距上次尝试超过 60 秒
        let signature = topology_signature(&displays, &touches);
        let topology_changed = signature != self.last_signature;
        let can_repair = topology_changed
            || self
                .last_repair_attempt
                .map(|t| t.elapsed() > Duration::from_secs(60))
                .is_some();
        if can_repair {
            let (settings, auto_repair) = {
                let st = self.state.lock().unwrap();
                (st.settings.clone(), st.settings.auto_repair)
            };
            if auto_repair && self.platform.supports_touch_binding() {
                let mut report =
                    repair::auto_repair(self.platform.as_ref(), &settings, &displays, &touches);
                if report.changed {
                    logging::info("触控档案自动修复已应用,重新枚举…");
                    self.last_repair_attempt = Some(Instant::now());
                    // 重新枚举以获得修复后的真实状态
                    std::thread::sleep(Duration::from_millis(1200));
                    let d2 = self.platform.list_displays().unwrap_or(displays.clone());
                    let t2 = self.platform.list_touch().unwrap_or(touches.clone());
                    for msg in report.actions.drain(..) {
                        logging::info(&format!("自动修复: {msg}"));
                    }
                    for msg in report.failures.drain(..) {
                        logging::warn(&format!("自动修复失败: {msg}"));
                    }
                    let _ = self.tray_tx.send(TrayCommand::Notify(
                        "TouchBind:触控绑定已自动修复".to_string(),
                    ));
                    // 用修复后的真实拓扑更新签名,避免下次刷新误判"拓扑又变了"
                    let sig2 = topology_signature(&d2, &t2);
                    self.finish_no_repair(d2, t2, true);
                    self.last_signature = sig2;
                    return;
                }
                for msg in report.failures.drain(..) {
                    // 设备不在线等属正常情况,仅记录
                    logging::warn(&format!("校验: {msg}"));
                }
            }
        }
        self.finish_no_repair(displays, touches, topology_changed);
        self.last_signature = signature;
    }

    fn finish_no_repair(
        &mut self,
        displays: Vec<DisplayInfo>,
        touches: Vec<TouchInfo>,
        _changed: bool,
    ) {
        // 每屏可用模式 / 缩放档位缓存(PRD R5):查询失败或平台不支持(Ok(None))
        // 时不写入 → UI 据此降级为只读展示。
        let mut modes: BTreeMap<String, Vec<DisplayMode>> = BTreeMap::new();
        let mut scale_options: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        for d in &displays {
            modes.insert(
                d.gdi_name.clone(),
                self.platform.list_modes(&d.gdi_name).unwrap_or_default(),
            );
            if let Ok(Some(opts)) = self.platform.list_scale_percent(&d.gdi_name) {
                scale_options.insert(d.gdi_name.clone(), opts);
            }
        }
        let issues;
        let need_autostart_query;
        {
            let mut st = self.state.lock().unwrap();
            st.displays = displays;
            st.touches = touches;
            st.modes = modes;
            st.scale_options = scale_options;
            issues = compute_issues(&st.settings, &st.displays, &st.touches);
            st.issues = issues.clone();
            st.busy = false;
            st.last_refresh = Some(Instant::now());
            need_autostart_query = st.autostart_enabled.is_none();
        }
        if need_autostart_query {
            let enabled = crate::autostart::query_enabled();
            self.state.lock().unwrap().autostart_enabled = Some(enabled);
        }
        // 托盘 tooltip/菜单
        let _ = self.tray_tx.send(TrayCommand::Update);
    }

    fn do_rotate(&mut self, gdi: &str, rotation: u32) {
        let name = {
            let st = self.state.lock().unwrap();
            st.display_name(gdi)
        };
        logging::info(&format!("旋转 {name} → {rotation}°"));
        {
            let mut st = self.state.lock().unwrap();
            st.busy = true;
        }
        match self.platform.set_rotation(gdi, rotation) {
            Ok(()) => {
                std::thread::sleep(Duration::from_millis(600));
                // 枚举失败时保留旧数据,避免 GUI 突然清空
                let displays = match self.platform.list_displays() {
                    Ok(v) => v,
                    Err(e) => {
                        logging::warn(&format!("旋转后枚举显示器失败: {e}"));
                        self.state.lock().unwrap().displays.clone()
                    }
                };
                let touches = match self.platform.list_touch() {
                    Ok(v) => v,
                    Err(e) => {
                        logging::warn(&format!("旋转后枚举触控设备失败: {e}"));
                        self.state.lock().unwrap().touches.clone()
                    }
                };
                // 直接用本轮枚举的新数据更新签名(不重复加锁读状态)
                self.last_signature = topology_signature(&displays, &touches);
                self.finish_no_repair(displays, touches, true);
            }
            Err(e) => {
                logging::error(&format!("旋转 {name} 失败: {e}"));
                let mut st = self.state.lock().unwrap();
                st.busy = false;
                st.notice = Some(format!("旋转失败: {e}"));
            }
        }
    }

    fn do_bind(&mut self, iface: &str, monitor_iface: &str, _label: Option<&str>) {
        if !self.platform.supports_touch_binding() {
            logging::warn("当前平台不支持直接触控绑定");
            return;
        }
        {
            let mut st = self.state.lock().unwrap();
            st.busy = true;
        }
        match self.platform.bind_touch(iface, monitor_iface) {
            Ok(()) => {
                logging::info("触控绑定完成并通过验证");
                let _ = self
                    .tray_tx
                    .send(TrayCommand::Notify("触控绑定成功".to_string()));
                // 更新档案
                let vid_pid = {
                    let st = self.state.lock().unwrap();
                    st.touches
                        .iter()
                        .find(|t| paths_equal(&t.interface_path, iface))
                        .map(|t| t.vid_pid.clone())
                };
                if let Some(vid_pid) = vid_pid {
                    let target = {
                        let st = self.state.lock().unwrap();
                        st.displays
                            .iter()
                            .find(|d| paths_equal(&d.iface_path, monitor_iface))
                            .map(|d| d.edid_name.clone())
                            .unwrap_or_default()
                    };
                    if !vid_pid.is_empty() && !target.is_empty() {
                        let mut st = self.state.lock().unwrap();
                        st.settings.touch_prefs.insert(vid_pid, target);
                        crate::store::save(&st.settings);
                    }
                }
                std::thread::sleep(Duration::from_millis(800));
                let displays = match self.platform.list_displays() {
                    Ok(v) => v,
                    Err(e) => {
                        logging::warn(&format!("绑定后枚举显示器失败: {e}"));
                        self.state.lock().unwrap().displays.clone()
                    }
                };
                let touches = match self.platform.list_touch() {
                    Ok(v) => v,
                    Err(e) => {
                        logging::warn(&format!("绑定后枚举触控设备失败: {e}"));
                        self.state.lock().unwrap().touches.clone()
                    }
                };
                self.last_signature = topology_signature(&displays, &touches);
                self.finish_no_repair(displays, touches, true);
            }
            Err(e) => {
                let hint = if self.state.lock().unwrap().elevated {
                    String::new()
                } else {
                    "(请以管理员身份运行 TouchBind,或使用系统向导)".to_string()
                };
                logging::error(&format!("触控绑定失败: {e}{hint}"));
                let mut st = self.state.lock().unwrap();
                st.busy = false;
                st.notice = Some(format!("绑定失败:{e}{hint}"));
                st.wizard_hint = Some("绑定失败时可尝试 [系统向导]".to_string());
            }
        }
    }

    fn do_unbind(&mut self, iface: &str) {
        if !self.platform.supports_touch_binding() {
            logging::warn("当前平台不支持直接触控绑定");
            return;
        }
        {
            let mut st = self.state.lock().unwrap();
            st.busy = true;
        }
        match self.platform.unbind_touch(iface) {
            Ok(()) => {
                logging::info("触控解绑完成");
                let vid_pid = {
                    let st = self.state.lock().unwrap();
                    st.touches
                        .iter()
                        .find(|t| paths_equal(&t.interface_path, iface))
                        .map(|t| t.vid_pid.clone())
                };
                if let Some(vid_pid) = vid_pid {
                    let mut st = self.state.lock().unwrap();
                    if st.settings.touch_prefs.remove(&vid_pid).is_some() {
                        crate::store::save(&st.settings);
                        logging::info(&format!("已删除 {vid_pid} 的触控档案"));
                    }
                }
                std::thread::sleep(Duration::from_millis(800));
                let displays = match self.platform.list_displays() {
                    Ok(v) => v,
                    Err(e) => {
                        logging::warn(&format!("解绑后枚举显示器失败: {e}"));
                        self.state.lock().unwrap().displays.clone()
                    }
                };
                let touches = match self.platform.list_touch() {
                    Ok(v) => v,
                    Err(e) => {
                        logging::warn(&format!("解绑后枚举触控设备失败: {e}"));
                        self.state.lock().unwrap().touches.clone()
                    }
                };
                self.last_signature = topology_signature(&displays, &touches);
                self.finish_no_repair(displays, touches, true);
            }
            Err(e) => {
                logging::error(&format!("触控解绑失败: {e}"));
                let mut st = self.state.lock().unwrap();
                st.busy = false;
                st.notice = Some(format!("解绑失败:{e}"));
            }
        }
    }

    fn do_repair(&mut self, manual: bool) {
        let (settings, displays, touches) = {
            let st = self.state.lock().unwrap();
            (st.settings.clone(), st.displays.clone(), st.touches.clone())
        };
        let report = repair::auto_repair(self.platform.as_ref(), &settings, &displays, &touches);
        for msg in &report.actions {
            logging::info(&format!("修复: {msg}"));
        }
        for msg in &report.failures {
            logging::warn(&format!("修复失败: {msg}"));
        }
        if report.actions.is_empty() && report.failures.is_empty() && manual {
            logging::info("校验完成:一切正常,无需修复");
        }
        if report.changed {
            let _ = self
                .tray_tx
                .send(TrayCommand::Notify("TouchBind:修复完成".to_string()));
            self.last_repair_attempt = Some(Instant::now());
        }
    }

    fn do_launch_wizard(&mut self) {
        match self.platform.launch_wizard() {
            Ok(()) => {
                logging::info("已启动系统绑定向导(multidigimon -touch),请在 tv 屏幕上按提示触摸")
            }
            Err(e) => logging::error(&format!("启动向导失败: {e}")),
        }
    }

    fn do_identify(&mut self) {
        logging::info("识别显示器:屏幕上将短暂显示编号");
        let mut st = self.state.lock().unwrap();
        st.identify_until = Some(Instant::now() + Duration::from_secs(3));
    }
}

/// 接口路径宽松比较(统一 `\\?\` 与 `\??\`,忽略大小写)— 纯逻辑已下沉
/// platform/common,此处保留 re-export 兼容既有调用方。
pub use crate::platform::common::paths_equal;

pub fn compute_issues(
    settings: &Settings,
    displays: &[DisplayInfo],
    touches: &[TouchInfo],
) -> Vec<String> {
    let mut issues = Vec::new();
    for t in touches {
        if t.digimon_value.is_some() && t.current_display.is_none() {
            issues.push(format!("触控 {} 有绑定但未映射到任何显示器", t.product));
        }
    }
    for (vid_pid, target) in &settings.touch_prefs {
        let display = displays.iter().find(|d| {
            (!d.edid_name.is_empty()
                && d.edid_name
                    .to_ascii_lowercase()
                    .contains(&target.to_ascii_lowercase()))
                || d.iface_path
                    .to_ascii_lowercase()
                    .contains(&target.to_ascii_lowercase())
        });
        let Some(d) = display else {
            issues.push(format!("触控档案目标显示器不在当前配置中: {target}"));
            continue;
        };
        match touches.iter().find(|t| &t.vid_pid == vid_pid) {
            None => issues.push(format!("触控档案设备不在线: {vid_pid}")),
            Some(t) => {
                if t.current_display.as_deref() != Some(d.gdi_name.as_str()) {
                    issues.push(format!(
                        "触控 {} 未绑定到档案显示器 {}",
                        if t.product.is_empty() {
                            vid_pid.as_str()
                        } else {
                            &t.product
                        },
                        target
                    ));
                }
            }
        }
    }
    issues
}

/// 循环应用场景档案(R3/design §3):按 BTreeMap 键升序返回"下一个"档案名。
/// 当前档案 = 内容(方向记忆 + 触控档案)与顶层 prefs 完全一致的第一个档案;
/// 无匹配(顶层被手动改过)则从头(键最小)开始;空表返回 None。
pub fn next_profile_name(settings: &Settings) -> Option<String> {
    let names: Vec<&String> = settings.profiles.keys().collect();
    if names.is_empty() {
        return None;
    }
    let current_idx = settings.profiles.iter().position(|(_, p)| {
        p.orientation_prefs == settings.orientation_prefs && p.touch_prefs == settings.touch_prefs
    });
    let next_idx = match current_idx {
        Some(i) => (i + 1) % names.len(),
        None => 0,
    };
    Some(names[next_idx].clone())
}

/// 触控绑定四态状态(R6/design §3):以「注册表绑定值」与「实际映射」为准。
/// 注意:design 原签名为 `(t, &Settings)`,但注册表值(显示器接口路径)与实际
/// 映射(gdi 名)分属两个命名空间,解析目标必须依赖当前显示器枚举;Settings
/// 只服务触控档案比对(明确留给 compute_issues),故此处参数为 displays。
pub fn compute_bind_status(t: &TouchInfo, displays: &[DisplayInfo]) -> BindStatus {
    let Some(reg) = t.digimon_value.as_deref() else {
        return BindStatus::Unbound;
    };
    // 注册表目标解析:绑定值为显示器接口路径,在当前枚举中找到对应显示器
    let reg_target = displays
        .iter()
        .find(|d| paths_equal(&d.iface_path, reg))
        .map(|d| d.gdi_name.clone());
    match &t.current_display {
        // 注册表有值但无实际映射(设备可能仍在重启)
        None => BindStatus::PendingVerify,
        Some(actual) => match reg_target {
            Some(target) if &target == actual => BindStatus::BoundOk,
            // 实际映射与注册表目标不一致(含注册表目标不在当前拓扑)
            _ => BindStatus::Mismatch,
        },
    }
}

/// 过长的路径/值截断中段(绑定徽标里展示未解析的注册表值用)。
fn compact_path(s: &str) -> String {
    if s.chars().count() > 48 {
        let head: String = s.chars().take(28).collect();
        let tail: String = s.chars().skip(s.chars().count() - 16).collect();
        format!("{head}…{tail}")
    } else {
        s.to_string()
    }
}

impl UiState {
    /// 触控绑定徽标文案(R6,四态 → 用户可读;着色由 UI 层按 BindStatus 处理):
    /// ✅ 已绑定 → 目标友好名 / ⏳ 已写入待生效 / ⚠ 注册表指向 X 但实际映射 Y / ⛔ 未绑定。
    pub fn bind_badge_text(&self, t: &TouchInfo) -> String {
        match compute_bind_status(t, &self.displays) {
            BindStatus::BoundOk => {
                let target = self
                    .displays
                    .iter()
                    .find(|d| {
                        t.digimon_value
                            .as_deref()
                            .is_some_and(|reg| paths_equal(&d.iface_path, reg))
                    })
                    .map(|d| self.display_name(&d.gdi_name))
                    .unwrap_or_else(|| "未知".to_string());
                format!("✅ 已绑定 → {target}")
            }
            BindStatus::PendingVerify => "⏳ 已写入,等待设备重启生效".to_string(),
            BindStatus::Mismatch => {
                let reg = t.digimon_value.as_deref().unwrap_or_default();
                let reg_target = self
                    .displays
                    .iter()
                    .find(|d| paths_equal(&d.iface_path, reg))
                    .map(|d| self.display_name(&d.gdi_name))
                    .unwrap_or_else(|| compact_path(reg));
                let actual = t
                    .current_display
                    .as_deref()
                    .map(|gdi| self.display_name(gdi))
                    .unwrap_or_else(|| "未知".to_string());
                format!("⚠ 注册表指向 {reg_target} 但实际映射 {actual}")
            }
            BindStatus::Unbound => "⛔ 未绑定".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::save_profile;

    fn display(gdi: &str, iface: &str, edid: &str, w: i32, h: i32, rotation: u32) -> DisplayInfo {
        DisplayInfo {
            gdi_name: gdi.into(),
            iface_path: iface.into(),
            edid_name: edid.into(),
            w,
            h,
            rotation,
            ..Default::default()
        }
    }

    fn touch(vid_pid: &str, iface: &str, current: Option<&str>) -> TouchInfo {
        TouchInfo {
            interface_path: iface.into(),
            vid_pid: vid_pid.into(),
            product: "HID touch".into(),
            current_display: current.map(|s| s.to_string()),
            digimon_value: None,
        }
    }

    fn tv_display(rotation: u32) -> DisplayInfo {
        display(
            r"\\.\DISPLAY2",
            r"\\?\DISPLAY#LTN0001#5&36cc228&3&UID769#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}",
            "LTM TV",
            if rotation == 90 || rotation == 270 {
                2160
            } else {
                1080
            },
            if rotation == 90 || rotation == 270 {
                1080
            } else {
                2160
            },
            rotation,
        )
    }

    const HID_IFACE: &str =
        r"\\?\HID#VID_1D50&PID_8572#8&10381e67&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";

    #[test]
    fn topology_signature_is_stable_and_sensitive() {
        let d = tv_display(270);
        let t = touch("VID_1D50&PID_8572", HID_IFACE, Some(r"\\.\DISPLAY2"));
        let one_d = std::slice::from_ref(&d);
        let one_t = std::slice::from_ref(&t);
        let s1 = topology_signature(one_d, one_t);
        let s2 = topology_signature(one_d, one_t);
        assert_eq!(s1, s2, "同一枚举结果签名必须稳定");
        // 方向变化 → 签名变化
        let d90 = tv_display(90);
        assert_ne!(s1, topology_signature(&[d90], one_t));
        // 触控映射变化 → 签名变化
        let t_moved = touch("VID_1D50&PID_8572", HID_IFACE, Some(r"\\.\DISPLAY1"));
        assert_ne!(s1, topology_signature(one_d, &[t_moved]));
    }

    #[test]
    fn compute_issues_all_ok() {
        let mut settings = Settings::default();
        settings
            .touch_prefs
            .insert("VID_1D50&PID_8572".into(), "LTM TV".into());
        let issues = compute_issues(
            &settings,
            &[tv_display(270)],
            &[touch("VID_1D50&PID_8572", HID_IFACE, Some(r"\\.\DISPLAY2"))],
        );
        assert!(issues.is_empty(), "应为空,实际: {issues:?}");
    }

    #[test]
    fn compute_issues_flags_offline_device() {
        let mut settings = Settings::default();
        settings
            .touch_prefs
            .insert("VID_1D50&PID_8572".into(), "LTM TV".into());
        let issues = compute_issues(&settings, &[tv_display(270)], &[]);
        assert_eq!(issues.len(), 1);
        assert!(issues[0].contains("不在线"), "实际: {}", issues[0]);
    }

    #[test]
    fn compute_issues_flags_wrong_mapping() {
        let mut settings = Settings::default();
        settings
            .touch_prefs
            .insert("VID_1D50&PID_8572".into(), "LTM TV".into());
        let issues = compute_issues(
            &settings,
            &[
                tv_display(270),
                display(r"\\.\DISPLAY1", r"\\?\DISPLAY#GX#1", "GX", 3840, 2160, 0),
            ],
            &[touch("VID_1D50&PID_8572", HID_IFACE, Some(r"\\.\DISPLAY1"))],
        );
        assert_eq!(issues.len(), 1);
        assert!(
            issues[0].contains("未绑定到档案显示器"),
            "实际: {}",
            issues[0]
        );
    }

    #[test]
    fn compute_issues_flags_missing_target_display() {
        let mut settings = Settings::default();
        settings
            .touch_prefs
            .insert("VID_1D50&PID_8572".into(), "GHOST".into());
        let issues = compute_issues(
            &settings,
            &[tv_display(270)],
            &[touch("VID_1D50&PID_8572", HID_IFACE, Some(r"\\.\DISPLAY2"))],
        );
        assert_eq!(issues.len(), 1);
        assert!(issues[0].contains("不在当前配置中"), "实际: {}", issues[0]);
    }

    #[test]
    fn command_from_menu_id_parses_all_forms() {
        assert!(matches!(
            command_from_menu_id("open"),
            Some(Command::ShowWindow)
        ));
        assert!(matches!(
            command_from_menu_id("exit"),
            Some(Command::ExitApp)
        ));
        assert!(matches!(
            command_from_menu_id("autorepair|1"),
            Some(Command::SetAutoRepair(true))
        ));
        assert!(matches!(
            command_from_menu_id("autostart|0"),
            Some(Command::EnableAutostart(false))
        ));
        match command_from_menu_id(r"rotate|\\.\DISPLAY2|90") {
            Some(Command::Rotate { gdi, rotation }) => {
                assert_eq!(gdi, r"\\.\DISPLAY2");
                assert_eq!(rotation, 90);
            }
            other => panic!("rotate 解析失败: {other:?}"),
        }
        match command_from_menu_id("bind|hid-iface|mon-iface") {
            Some(Command::Bind {
                iface,
                monitor_iface,
            }) => {
                assert_eq!(iface, "hid-iface");
                assert_eq!(monitor_iface, "mon-iface");
            }
            other => panic!("bind 解析失败: {other:?}"),
        }
        assert!(matches!(
            command_from_menu_id("unbind|hid-iface"),
            Some(Command::Unbind { .. })
        ));
        match command_from_menu_id("profile|tv竖屏") {
            Some(Command::ApplyProfile(name)) => assert_eq!(name, "tv竖屏"),
            other => panic!("profile 解析失败: {other:?}"),
        }
        // 场景名允许包含 '|'
        match command_from_menu_id("profile|a|b") {
            Some(Command::ApplyProfile(name)) => assert_eq!(name, "a|b"),
            other => panic!("profile(a|b) 解析失败: {other:?}"),
        }
        assert!(command_from_menu_id("unknown|1").is_none());
    }

    #[test]
    fn orientation_label_for_portrait_panel() {
        // 原生竖屏面板(1080x2160):270° 时显示为 2160x1080 横向
        let d = tv_display(270);
        assert!(!d.native_is_landscape());
        assert_eq!(d.orientation_label_for(0), "纵向 0°");
        assert_eq!(d.orientation_label_for(90), "横向 90°");
        assert_eq!(d.orientation_label_for(180), "纵向倒置 180°");
        assert_eq!(d.orientation_label_for(270), "横向 270°");
    }

    #[test]
    fn orientation_label_for_landscape_panel() {
        let d = display(r"\\.\DISPLAY1", r"\\?\DISPLAY#GX#1", "GX", 3840, 2160, 0);
        assert!(d.native_is_landscape());
        assert_eq!(d.orientation_label_for(0), "横向 0°");
        assert_eq!(d.orientation_label_for(90), "纵向 90°");
        assert_eq!(d.orientation_label_for(270), "纵向 270°");
    }

    #[test]
    fn profile_roundtrip_via_settings() {
        let mut s = Settings::default();
        s.orientation_prefs.insert("LTM TV".into(), 270);
        save_profile(&mut s, "tv");
        s.orientation_prefs.clear();
        assert!(crate::store::apply_profile(&mut s, "tv"));
        assert_eq!(s.orientation_prefs["LTM TV"], 270);
    }

    // ---------- 友好名优先级(R2)----------

    fn state_with(displays: Vec<DisplayInfo>, names: &[(&str, &str)]) -> UiState {
        UiState {
            displays,
            settings: Settings {
                display_names: names
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn display_name_priority_custom_edid_ordinal() {
        // tv 在 (1920,0)(EDID 名),ghost 在 (0,0)(无 EDID)
        let mut tv = tv_display(0);
        tv.pos = (1920, 0);
        let mut ghost = display(r"\\.\DISPLAY1", r"\\?\DISPLAY#AAA#1", "", 1920, 1080, 0);
        ghost.pos = (0, 0);
        let mk = |names: &[(&str, &str)]| state_with(vec![ghost.clone(), tv.clone()], names);
        // EDID 名优先于序号
        assert_eq!(mk(&[]).display_name(r"\\.\DISPLAY2"), "LTM TV");
        // 无 EDID → "显示器 N"(按 pos 排序序号,ghost 在 (0,0) 排第 1)
        assert_eq!(mk(&[]).display_name(r"\\.\DISPLAY1"), "显示器 1");
        // 自定义名最高优先;空白自定义名视为未设置
        assert_eq!(
            mk(&[("LTM TV", "客厅电视")]).display_name(r"\\.\DISPLAY2"),
            "客厅电视"
        );
        assert_eq!(
            mk(&[("LTM TV", "   ")]).display_name(r"\\.\DISPLAY2"),
            "LTM TV"
        );
        // 未知 gdi 原样返回
        assert_eq!(mk(&[]).display_name(r"\\.\DISPLAY9"), r"\\.\DISPLAY9");
    }

    #[test]
    fn display_name_ordinal_sorts_by_pos_row_major() {
        // 先 y 后 x(行优先):位于下方一行的屏序号更大
        let mut top = display(r"\\.\DISPLAY1", r"\\?\DISPLAY#A#1", "", 1920, 1080, 0);
        top.pos = (1920, 0);
        let mut bottom = display(r"\\.\DISPLAY2", r"\\?\DISPLAY#B#1", "", 1920, 1080, 0);
        bottom.pos = (0, 1080);
        let st = state_with(vec![bottom, top], &[]);
        assert_eq!(st.display_name(r"\\.\DISPLAY1"), "显示器 1");
        assert_eq!(st.display_name(r"\\.\DISPLAY2"), "显示器 2");
    }

    #[test]
    fn short_label_compact_fallback() {
        let mut tv = tv_display(0);
        tv.pos = (1920, 0);
        let mut ghost = display(r"\\.\DISPLAY1", r"\\?\DISPLAY#AAA#1", "", 1920, 1080, 0);
        ghost.pos = (0, 0);
        let mk = |names: &[(&str, &str)]| state_with(vec![ghost.clone(), tv.clone()], names);
        // EDID 名 / 序号数字
        assert_eq!(mk(&[]).short_label(r"\\.\DISPLAY2"), "LTM TV");
        assert_eq!(mk(&[]).short_label(r"\\.\DISPLAY1"), "1");
        // 自定义名
        assert_eq!(
            mk(&[("LTM TV", "客厅电视")]).short_label(r"\\.\DISPLAY2"),
            "客厅电视"
        );
    }

    // ---------- 绑定状态四态(R6)----------

    #[test]
    fn compute_bind_status_four_states() {
        let tv = tv_display(0); // iface: \\?\DISPLAY#LTN0001#...
        let displays = [tv];
        // 无注册表值 → Unbound(即便有实际映射)
        let t_unbound = touch("VID_A&PID_B", HID_IFACE, Some(r"\\.\DISPLAY2"));
        assert_eq!(
            compute_bind_status(&t_unbound, &displays),
            BindStatus::Unbound
        );
        // 注册表有值(接口路径与显示器一致)+ 实际映射一致 → BoundOk
        let reg = r"\\?\DISPLAY#LTN0001#5&36cc228&3&UID769#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
        let t_ok = touch("VID_A&PID_B", HID_IFACE, Some(r"\\.\DISPLAY2"));
        let t_ok = TouchInfo {
            digimon_value: Some(reg.to_string()),
            ..t_ok
        };
        assert_eq!(compute_bind_status(&t_ok, &displays), BindStatus::BoundOk);
        // 注册表目标解析容忍 \??\ 前缀与大小写差异
        let reg_nt =
            "\\??\\DISPLAY#ltn0001#5&36cc228&3&UID769#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
        let t_ok_nt = TouchInfo {
            digimon_value: Some(reg_nt.to_string()),
            ..t_ok.clone()
        };
        assert_eq!(
            compute_bind_status(&t_ok_nt, &displays),
            BindStatus::BoundOk
        );
        // 注册表有值但无实际映射 → PendingVerify
        let t_pending = touch("VID_A&PID_B", HID_IFACE, None);
        let t_pending = TouchInfo {
            digimon_value: Some(reg.to_string()),
            ..t_pending
        };
        assert_eq!(
            compute_bind_status(&t_pending, &displays),
            BindStatus::PendingVerify
        );
        // 实际映射 ≠ 注册表目标 → Mismatch
        let t_moved = touch("VID_A&PID_B", HID_IFACE, Some(r"\\.\DISPLAY1"));
        let t_moved = TouchInfo {
            digimon_value: Some(reg.to_string()),
            ..t_moved
        };
        assert_eq!(
            compute_bind_status(&t_moved, &displays),
            BindStatus::Mismatch
        );
        // 注册表目标不在当前拓扑(解析不到)且实际映射存在 → Mismatch
        let t_ghost = touch("VID_A&PID_B", HID_IFACE, Some(r"\\.\DISPLAY2"));
        let t_ghost = TouchInfo {
            digimon_value: Some(r"\\?\DISPLAY#GONE#1#{g}".to_string()),
            ..t_ghost
        };
        assert_eq!(
            compute_bind_status(&t_ghost, &displays),
            BindStatus::Mismatch
        );
    }

    // ---------- 绑定徽标文案(R6 UI 映射)----------

    #[test]
    fn bind_badge_text_maps_four_states() {
        let reg = r"\\?\DISPLAY#LTN0001#5&36cc228&3&UID769#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
        let st = state_with(vec![tv_display(0)], &[("LTM TV", "客厅电视")]);
        // BoundOk:徽标带目标友好名(自定义名优先)
        let t_ok = TouchInfo {
            digimon_value: Some(reg.to_string()),
            ..touch("VID_A&PID_B", HID_IFACE, Some(r"\\.\DISPLAY2"))
        };
        assert_eq!(st.bind_badge_text(&t_ok), "✅ 已绑定 → 客厅电视");
        // PendingVerify:注册表有值但无实际映射
        let t_pending = TouchInfo {
            digimon_value: Some(reg.to_string()),
            ..touch("VID_A&PID_B", HID_IFACE, None)
        };
        assert_eq!(st.bind_badge_text(&t_pending), "⏳ 已写入,等待设备重启生效");
        // Mismatch:注册表目标不在拓扑 → 截断原始值;实际映射显示友好名
        let t_moved = TouchInfo {
            digimon_value: Some(r"\\?\DISPLAY#GONE#1#{g}".to_string()),
            ..touch("VID_A&PID_B", HID_IFACE, Some(r"\\.\DISPLAY2"))
        };
        let badge = st.bind_badge_text(&t_moved);
        assert!(badge.starts_with("⚠ 注册表指向 "), "实际: {badge}");
        assert!(badge.contains("DISPLAY#GONE#1#{g}"), "实际: {badge}");
        assert!(badge.ends_with("但实际映射 客厅电视"), "实际: {badge}");
        // Unbound:无注册表值
        let t_unbound = touch("VID_A&PID_B", HID_IFACE, Some(r"\\.\DISPLAY2"));
        assert_eq!(st.bind_badge_text(&t_unbound), "⛔ 未绑定");
    }

    #[test]
    fn compact_path_truncates_long_values_only() {
        let long = format!("\\\\?\\{}", "X".repeat(60));
        let c = compact_path(&long);
        assert!(c.chars().count() < long.chars().count());
        assert!(c.contains('…'));
        assert_eq!(compact_path("short-path"), "short-path");
    }

    // ---------- worker:模式/缩放缓存(步骤 6 UI 数据源)----------

    #[test]
    fn worker_refresh_caches_modes_and_scale_options() {
        use crate::platform::mock::MockPlatform;
        let (_cmd_tx, cmd_rx) = std::sync::mpsc::channel();
        let (_tray_tx, tray_rx) = std::sync::mpsc::channel();
        let state: SharedState = Arc::new(Mutex::new(UiState {
            autostart_enabled: Some(false),
            ..Default::default()
        }));
        let display = DisplayInfo {
            gdi_name: r"\\.\DISPLAY1".into(),
            edid_name: "A".into(),
            w: 1920,
            h: 1080,
            refresh: 60,
            ..Default::default()
        };
        let platform = Arc::new(MockPlatform::new().with_display(display).with_modes(
            r"\\.\DISPLAY1",
            vec![
                DisplayMode {
                    w: 1920,
                    h: 1080,
                    refresh: 60,
                },
                DisplayMode {
                    w: 2560,
                    h: 1440,
                    refresh: 120,
                },
            ],
        ));
        let mut worker = Worker {
            state: state.clone(),
            cmd_rx,
            tray_tx: _tray_tx,
            platform: platform.clone(),
            ctx: egui::Context::default(),
            last_repair_attempt: None,
            last_signature: String::new(),
        };
        let _ = tray_rx; // 保持托盘接收端存活,Notify 不会失败
        worker.dispatch(Command::Refresh);
        {
            let st = state.lock().unwrap();
            assert_eq!(
                st.modes.get(r"\\.\DISPLAY1").map(|m| m.len()),
                Some(2),
                "list_modes 结果应缓存进 UiState"
            );
            assert_eq!(
                st.scale_options.get(r"\\.\DISPLAY1"),
                Some(&vec![100, 125, 150]),
                "mock 默认档位应进入缓存"
            );
        }
        // 平台不可改(Ok(None))→ 不写入,UI 降级只读
        platform.lock().scale_options = None;
        worker.dispatch(Command::Refresh);
        assert!(!state
            .lock()
            .unwrap()
            .scale_options
            .contains_key(r"\\.\DISPLAY1"));
    }

    // ---------- 菜单 id(top 置顶开关)----------

    #[test]
    fn command_from_menu_id_parses_top_toggle() {
        assert!(matches!(
            command_from_menu_id("top|1"),
            Some(Command::SetAlwaysOnTop(true))
        ));
        assert!(matches!(
            command_from_menu_id("top|0"),
            Some(Command::SetAlwaysOnTop(false))
        ));
        // 非 "1" 参数按 false 处理(与 autorepair/autostart 分支的既有约定一致)
        assert!(matches!(
            command_from_menu_id("top|x"),
            Some(Command::SetAlwaysOnTop(false))
        ));
        // 缺参数 → None
        assert!(command_from_menu_id("top").is_none());
    }

    // ---------- worker(步骤 5):模式黑屏保护 / 场景档案循环 ----------

    /// 构造 worker + mock 平台(含一台 1920x1080@60 显示器)。
    /// autostart_enabled 预置 Some 以跳过 finish_no_repair 内的 schtasks 子进程查询。
    fn worker_with_display() -> (Worker, SharedState) {
        use crate::platform::mock::MockPlatform;
        let (_cmd_tx, cmd_rx) = std::sync::mpsc::channel();
        let (_tray_tx, tray_rx) = std::sync::mpsc::channel();
        let state: SharedState = Arc::new(Mutex::new(UiState {
            autostart_enabled: Some(false),
            ..Default::default()
        }));
        let display = DisplayInfo {
            gdi_name: r"\\.\DISPLAY1".into(),
            edid_name: "A".into(),
            w: 1920,
            h: 1080,
            refresh: 60,
            ..Default::default()
        };
        state.lock().unwrap().displays.push(display.clone());
        let worker = Worker {
            state: state.clone(),
            cmd_rx,
            tray_tx: _tray_tx,
            platform: Arc::new(MockPlatform::new().with_display(display)),
            ctx: egui::Context::default(),
            last_repair_attempt: None,
            last_signature: String::new(),
        };
        let _ = tray_rx; // 保持托盘接收端存活,Notify 不会失败
        (worker, state)
    }

    #[test]
    fn worker_set_mode_enters_pending_and_auto_reverts() {
        let (mut worker, state) = worker_with_display();
        worker.dispatch(Command::SetMode {
            gdi: r"\\.\DISPLAY1".into(),
            w: 2560,
            h: 1440,
            refresh: 120,
        });
        {
            let st = state.lock().unwrap();
            assert_eq!(
                (st.displays[0].w, st.displays[0].h, st.displays[0].refresh),
                (2560, 1440, 120),
                "新模式应已应用到枚举结果"
            );
            let p = st.pending_confirm.as_ref().expect("应有待确认记录");
            assert_eq!(p.gdi, r"\\.\DISPLAY1");
            assert_eq!(
                (p.previous.w, p.previous.h, p.previous.refresh),
                (1920, 1080, 60),
                "previous 应为应用前模式"
            );
            assert!(p.until > Instant::now());
        }
        // 确认保留 → 解除黑屏保护
        worker.dispatch(Command::ConfirmMode {
            gdi: r"\\.\DISPLAY1".into(),
        });
        assert!(state.lock().unwrap().pending_confirm.is_none());

        // 再次变更(还原到旧模式)后把 until 拨到过去 → tick 超时自动回退
        worker.dispatch(Command::SetMode {
            gdi: r"\\.\DISPLAY1".into(),
            w: 1920,
            h: 1080,
            refresh: 60,
        });
        {
            let mut st = state.lock().unwrap();
            let p = st.pending_confirm.as_mut().expect("应有待确认记录");
            p.until = Instant::now() - Duration::from_secs(1);
        }
        worker.check_pending_confirm();
        let st = state.lock().unwrap();
        assert!(st.pending_confirm.is_none(), "超时后 pending 应清除");
        assert_eq!(
            (st.displays[0].w, st.displays[0].h, st.displays[0].refresh),
            (2560, 1440, 120),
            "应回退到变更前的 2560x1440@120"
        );
        assert!(
            st.notice
                .as_deref()
                .unwrap_or_default()
                .contains("自动还原"),
            "应有超时还原提示,实际: {:?}",
            st.notice
        );
    }

    #[test]
    fn worker_set_mode_same_mode_no_pending() {
        let (mut worker, state) = worker_with_display();
        // 与当前相同的模式:不进入确认窗口
        worker.dispatch(Command::SetMode {
            gdi: r"\\.\DISPLAY1".into(),
            w: 1920,
            h: 1080,
            refresh: 60,
        });
        let st = state.lock().unwrap();
        assert!(st.pending_confirm.is_none());
        assert!(!st.busy);
    }

    #[test]
    fn worker_cycle_profile_applies_next_in_key_order() {
        let (mut worker, state) = worker_with_display();
        {
            let mut st = state.lock().unwrap();
            // a = 空内容;b = LTM TV 270°
            crate::store::save_profile(&mut st.settings, "a");
            st.settings.orientation_prefs.insert("LTM TV".into(), 270);
            crate::store::save_profile(&mut st.settings, "b");
            // 顶层与 a 一致 → 第一次循环应应用 b
            st.settings.orientation_prefs.clear();
        }
        worker.dispatch(Command::CycleProfile);
        {
            let st = state.lock().unwrap();
            assert_eq!(
                st.settings.orientation_prefs.get("LTM TV"),
                Some(&270),
                "应循环到档案 b"
            );
            assert_eq!(
                st.notice.as_deref(),
                Some("场景「b」已应用"),
                "复用 ApplyProfile 的提示"
            );
        }
        // b 现在与顶层一致 → 第二次循环回到 a
        worker.dispatch(Command::CycleProfile);
        let st = state.lock().unwrap();
        assert!(
            st.settings.orientation_prefs.is_empty(),
            "应循环回档案 a(空内容),实际: {:?}",
            st.settings.orientation_prefs
        );
    }

    #[test]
    fn next_profile_name_cycles_and_wraps() {
        let mut s = Settings::default();
        // 空表 → None
        assert_eq!(next_profile_name(&s), None);
        // 三个内容互异的档案:a 空内容,b {X:90},c {Y:180}
        crate::store::save_profile(&mut s, "a");
        s.orientation_prefs.insert("X".into(), 90);
        crate::store::save_profile(&mut s, "b");
        s.orientation_prefs.clear();
        s.orientation_prefs.insert("Y".into(), 180);
        crate::store::save_profile(&mut s, "c");
        s.orientation_prefs.clear();
        // 顶层与 a 一致(第一个匹配)→ 下一个是 b
        assert_eq!(next_profile_name(&s).as_deref(), Some("b"));
        // 顶层 == b → 下一个是 c
        s.orientation_prefs.insert("X".into(), 90);
        assert_eq!(next_profile_name(&s).as_deref(), Some("c"));
        // 顶层 == c(最后一个)→ 回绕到 a
        s.orientation_prefs.clear();
        s.orientation_prefs.insert("Y".into(), 180);
        assert_eq!(next_profile_name(&s).as_deref(), Some("a"));
        // 顶层与任何档案都不一致 → 从键最小的 a 开始
        s.orientation_prefs.insert("Z".into(), 270);
        assert_eq!(next_profile_name(&s).as_deref(), Some("a"));
    }
}
