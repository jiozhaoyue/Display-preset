//! 后台服务:UI 与平台后端之间的命令/事件通道。
//!
//! UI 线程只发命令、收事件;所有系统调用都在 worker 线程执行。
//! 显示模式/布局变更走 `ApplyPlan` 的可配置确认与回滚。

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{bounded, unbounded, Receiver, Sender};

use crate::core::capability::Capabilities;
use crate::core::error::Result;
use crate::core::identity::find_best;
use crate::core::model::{
    Display, DisplayId, DisplayTarget, Mode, Rotation, TouchDevice, TouchDeviceId,
};
use crate::core::plan::{execute, PlanOps, PlanOutcome};
use crate::core::preset::{Preset, TouchTarget};
use crate::core::touch::{self, RepairAction};
use crate::platform::{platform, Platform, PlatformEvent};
use crate::store::{Config, Store, STARTUP_PRESET_LAST};
use crate::watcher;

#[derive(Debug, Clone)]
pub enum Command {
    Refresh,
    ReloadConfig,
    ApplyMode(DisplayId, Mode),
    Rotate(DisplayId, Rotation),
    RotatePrimary(Rotation),
    SetScale(DisplayId, f32),
    SetPrimary(DisplayId),
    ApplyLayout(Vec<(DisplayId, (i32, i32))>),
    BindTouch(TouchDeviceId, DisplayId),
    UnbindTouch(TouchDeviceId),
    Repair,
    /// 拓扑/触控变化触发的自动修复；受 `config.auto_repair` 门控。
    RepairAuto,
    ApplyPreset(usize),
    SavePreset(String),
    ImportPreset(String),
    ExportPreset(String),
    SetAutostart(bool),
    SetAutoRepair(bool),
    UpdateConfig(Config),
    ResetConfig,
    OpenConfigDir,
    RestartDaemon,
    Quit,
}

#[derive(Debug, Clone)]
pub enum Event {
    Displays(Vec<Display>),
    Touches(Vec<TouchDevice>),
    Capabilities(Capabilities),
    Presets(Vec<Preset>),
    Config(Config),
    DaemonStatus {
        running: bool,
        autostart_backend: String,
        config_path: String,
    },
    Log(String),
    Error(String),
    Busy(bool),
    ConfirmRequest {
        seconds: u64,
    },
    ConfirmDone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmChoice {
    Keep,
    Revert,
}

#[derive(Clone)]
pub struct AppService {
    commands: Sender<Command>,
    events: Receiver<Event>,
    confirm: Arc<Mutex<Option<Sender<ConfirmChoice>>>>,
}

impl AppService {
    pub fn spawn() -> Self {
        let (commands, command_rx) = unbounded();
        let (event_tx, events) = unbounded();
        let confirm = Arc::new(Mutex::new(None));

        let worker_confirm = confirm.clone();
        let watcher_commands = commands.clone();

        let store = Store::new();
        let initial_config = store.load_config().unwrap_or_default();
        let poll_secs = Arc::new(AtomicU64::new(initial_config.poll_interval_secs));
        let hotkeys_enabled = Arc::new(AtomicBool::new(initial_config.hotkeys_enabled));

        crate::hotkeys::spawn(commands.clone(), hotkeys_enabled.clone());

        let worker_poll_secs = poll_secs.clone();
        let worker_hotkeys = hotkeys_enabled.clone();
        std::thread::spawn(move || {
            let platform: Arc<dyn Platform> = Arc::from(platform());

            let (platform_events_tx, platform_events_rx) = unbounded();
            watcher::spawn(platform.clone(), platform_events_tx, poll_secs);
            std::thread::spawn(move || {
                while let Ok(event) = platform_events_rx.recv() {
                    if matches!(
                        event,
                        PlatformEvent::TopologyChanged | PlatformEvent::TouchChanged
                    ) {
                        let _ = watcher_commands.send(Command::RepairAuto);
                    }
                }
            });

            let mut state = WorkerState {
                platform,
                store,
                config: initial_config,
                presets: Vec::new(),
                desired_touch: Vec::new(),
                event_tx: event_tx.clone(),
                confirm: worker_confirm,
                poll_secs: worker_poll_secs,
                hotkeys_enabled: worker_hotkeys,
            };

            // 与系统真实开机自启状态对齐，避免设置页显示假状态。
            let real_autostart = crate::autostart::query_enabled();
            if state.config.autostart != real_autostart {
                state.config.autostart = real_autostart;
                let _ = state.store.save_config(&state.config);
            }

            state.presets = state.store.load_presets().unwrap_or_default();
            state.desired_touch = desired_touch_from(&state.config, &state.presets);
            state.emit_config_and_status();
            state.refresh();
            let _ = state.event_tx.send(Event::Presets(state.presets.clone()));
            state.maybe_apply_startup_preset();
            state.maybe_auto_repair();

            while let Ok(command) = command_rx.recv() {
                state.handle(command);
            }
        });

        Self {
            commands,
            events,
            confirm,
        }
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    pub fn try_recv(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Option<Event> {
        self.events.recv_timeout(timeout).ok()
    }

    pub fn confirm(&self, choice: ConfirmChoice) {
        if let Some(sender) = self.confirm.lock().expect("confirm lock").take() {
            let _ = sender.send(choice);
        }
    }
}

struct WorkerState {
    platform: Arc<dyn Platform>,
    store: Store,
    config: Config,
    presets: Vec<Preset>,
    desired_touch: Vec<(TouchDeviceId, DisplayId)>,
    event_tx: Sender<Event>,
    confirm: Arc<Mutex<Option<Sender<ConfirmChoice>>>>,
    poll_secs: Arc<AtomicU64>,
    hotkeys_enabled: Arc<AtomicBool>,
}

#[derive(Debug, Clone)]
enum Change {
    Mode(DisplayId, Mode),
    Layout(Vec<(DisplayId, (i32, i32))>),
}

impl WorkerState {
    fn handle(&mut self, command: Command) {
        match command {
            Command::Refresh => {
                self.emit_config_and_status();
                self.refresh();
            }
            Command::ReloadConfig => self.reload_config(),
            Command::ApplyMode(id, mode) => self.run_confirm(Change::Mode(id, mode)),
            Command::ApplyLayout(positions) => self.run_confirm(Change::Layout(positions)),
            Command::Rotate(id, rotation) => {
                self.run_direct(|platform| platform.set_rotation(&id, rotation), "旋转")
            }
            Command::RotatePrimary(rotation) => match self.platform.list_displays() {
                Ok(displays) => {
                    if let Some(display) = displays
                        .iter()
                        .find(|display| display.primary)
                        .or_else(|| displays.first())
                    {
                        self.run_direct(
                            |platform| platform.set_rotation(&display.id, rotation),
                            "主屏旋转",
                        );
                    } else {
                        self.log("没有可用显示器");
                    }
                }
                Err(error) => self.log(&format!("读取显示器失败: {error}")),
            },
            Command::SetScale(id, scale) => {
                self.run_direct(|platform| platform.set_scale(&id, scale), "缩放")
            }
            Command::SetPrimary(id) => {
                self.run_direct(|platform| platform.set_primary(&id), "设置主屏")
            }
            Command::BindTouch(device, display) => self.run_direct(
                |platform| platform.bind_touch(&device, &display),
                "绑定触控",
            ),
            Command::UnbindTouch(device) => {
                self.run_direct(|platform| platform.unbind_touch(&device), "解绑触控")
            }
            Command::Repair => self.maybe_repair(),
            Command::RepairAuto => self.maybe_auto_repair(),
            Command::ApplyPreset(index) => self.apply_preset(index),
            Command::SavePreset(name) => self.save_preset(&name),
            Command::ImportPreset(path) => self.import_preset(&path),
            Command::ExportPreset(path) => self.export_preset(&path),
            Command::SetAutostart(enabled) => {
                let mut next = self.config.clone();
                next.autostart = enabled;
                self.update_config(next);
            }
            Command::SetAutoRepair(enabled) => {
                let mut next = self.config.clone();
                next.auto_repair = enabled;
                self.update_config(next);
                if enabled {
                    self.maybe_repair();
                }
            }
            Command::UpdateConfig(next) => self.update_config(next),
            Command::ResetConfig => self.reset_config(),
            Command::OpenConfigDir => match crate::platform::open_folder(self.store.config_dir()) {
                Ok(()) => self.log("已打开配置目录"),
                Err(error) => self.log(&format!("打开配置目录失败: {error}")),
            },
            Command::RestartDaemon => self.restart_daemon(),
            Command::Quit => std::process::exit(0),
        }
    }

    fn emit_config_and_status(&self) {
        let _ = self.event_tx.send(Event::Config(self.config.clone()));
        let _ = self.event_tx.send(Event::DaemonStatus {
            running: crate::platform::is_daemon_running(),
            autostart_backend: crate::autostart::backend_label().to_string(),
            config_path: self.store.config_path().to_string_lossy().to_string(),
        });
    }

    fn reload_config(&mut self) {
        if let Ok(mut cfg) = self.store.load_config() {
            cfg.autostart = crate::autostart::query_enabled();
            self.poll_secs
                .store(cfg.poll_interval_secs, Ordering::Relaxed);
            self.hotkeys_enabled
                .store(cfg.hotkeys_enabled, Ordering::Relaxed);
            self.config = cfg;
        }
        if let Ok(presets) = self.store.load_presets() {
            self.presets = presets;
            let _ = self.event_tx.send(Event::Presets(self.presets.clone()));
        }
        self.desired_touch = desired_touch_from(&self.config, &self.presets);
        self.emit_config_and_status();
        self.refresh();
    }

    fn update_config(&mut self, next: Config) {
        let mut next = next.normalized();
        let autostart_changed = next.autostart != self.config.autostart
            || (next.autostart && next.start_minimized != self.config.start_minimized);

        if autostart_changed {
            match crate::autostart::set_enabled(next.autostart, next.start_minimized) {
                Ok(()) => {
                    self.log(if next.autostart {
                        if next.start_minimized {
                            "已开启开机自启（静默托盘模式）"
                        } else {
                            "已开启开机自启（显示主界面）"
                        }
                    } else {
                        "已关闭开机自启"
                    });
                }
                Err(error) => {
                    self.log(&format!("设置开机自启失败: {error}"));
                    next.autostart = crate::autostart::query_enabled();
                }
            }
        }

        let tray_changed = next.tray_enabled != self.config.tray_enabled;
        if tray_changed {
            #[cfg(target_os = "linux")]
            {
                if next.tray_enabled {
                    self.spawn_linux_daemon();
                    self.log("已启用系统托盘与后台守护");
                } else {
                    crate::platform::notify_daemon_quit();
                    self.log("已停止后台托盘守护");
                }
            }
        }

        self.poll_secs
            .store(next.poll_interval_secs, Ordering::Relaxed);
        self.hotkeys_enabled
            .store(next.hotkeys_enabled, Ordering::Relaxed);
        self.config = next;

        if let Err(error) = self.store.save_config(&self.config) {
            self.log(&format!("保存设置失败: {error}"));
        } else if !autostart_changed && !tray_changed {
            self.log("设置已保存");
        }

        crate::platform::notify_daemon_reload();
        self.emit_config_and_status();
    }

    fn reset_config(&mut self) {
        let defaults = Config {
            last_preset: self.config.last_preset.clone(),
            ..Config::default()
        };
        if crate::autostart::query_enabled() {
            let _ = crate::autostart::set_enabled(false, defaults.start_minimized);
        }
        self.poll_secs
            .store(defaults.poll_interval_secs, Ordering::Relaxed);
        self.hotkeys_enabled
            .store(defaults.hotkeys_enabled, Ordering::Relaxed);
        self.config = defaults;
        if let Err(error) = self.store.save_config(&self.config) {
            self.log(&format!("重置设置失败: {error}"));
        } else {
            self.log("已重置为默认设置");
        }
        crate::platform::notify_daemon_reload();
        self.emit_config_and_status();
    }

    #[cfg(target_os = "linux")]
    fn spawn_linux_daemon(&self) {
        if crate::platform::is_daemon_running() {
            return;
        }
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe)
                .arg("--tray")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    fn restart_daemon(&mut self) {
        #[cfg(target_os = "linux")]
        {
            crate::platform::notify_daemon_quit();
            std::thread::sleep(Duration::from_millis(300));
            if self.config.tray_enabled {
                self.spawn_linux_daemon();
                self.log("后台托盘守护已重启");
            } else {
                self.log("后台托盘守护已停止");
            }
            self.emit_config_and_status();
        }
        #[cfg(not(target_os = "linux"))]
        {
            self.refresh();
            self.log("已刷新后台状态");
        }
    }

    fn maybe_apply_startup_preset(&mut self) {
        let Some(ref target) = self.config.startup_preset else {
            return;
        };
        let resolved_name = if target == STARTUP_PRESET_LAST {
            self.config.last_preset.clone()
        } else {
            Some(target.clone())
        };
        let Some(name) = resolved_name else {
            return;
        };
        if let Some(index) = self.presets.iter().position(|p| p.name == name) {
            self.apply_preset(index);
        }
    }

    fn refresh(&self) {
        let _ = self
            .event_tx
            .send(Event::Capabilities(self.platform.capabilities()));
        match self.platform.list_displays() {
            Ok(displays) => {
                let _ = self.event_tx.send(Event::Displays(displays));
            }
            Err(error) => {
                let _ = self.event_tx.send(Event::Error(error.to_string()));
            }
        }
        match self.platform.list_touch() {
            Ok(touches) => {
                let _ = self.event_tx.send(Event::Touches(touches));
            }
            Err(error) => {
                let _ = self.event_tx.send(Event::Error(error.to_string()));
            }
        }
    }

    fn run_direct<F>(&self, action: F, label: &str)
    where
        F: FnOnce(&dyn Platform) -> Result<()>,
    {
        let _ = self.event_tx.send(Event::Busy(true));
        match action(self.platform.as_ref()) {
            Ok(()) => self.log(&format!("{label}成功")),
            Err(error) => self.log(&format!("{label}失败: {error}")),
        }
        self.refresh();
        let _ = self.event_tx.send(Event::Busy(false));
    }

    fn is_noop_change(&self, change: &Change) -> bool {
        let Ok(displays) = self.platform.list_displays() else {
            return false;
        };
        match change {
            Change::Mode(id, target) => displays
                .iter()
                .find(|d| d.id.connector == id.connector)
                .and_then(|d| d.current_mode.as_ref())
                .map(|cur| {
                    cur.width == target.width
                        && cur.height == target.height
                        && (cur.refresh_hz - target.refresh_hz).abs() < 0.6
                })
                .unwrap_or(false),
            Change::Layout(positions) => positions.iter().all(|(id, (x, y))| {
                displays
                    .iter()
                    .find(|d| d.id.connector == id.connector)
                    .map(|d| d.geometry.x == *x && d.geometry.y == *y)
                    .unwrap_or(false)
            }),
        }
    }

    fn run_confirm(&self, change: Change) {
        if self.is_noop_change(&change) {
            return;
        }
        let _ = self.event_tx.send(Event::Busy(true));
        let outcome = if self.config.confirm_timeout_secs == 0 {
            match &change {
                Change::Mode(id, mode) => self.platform.set_mode(id, mode),
                Change::Layout(positions) => self.platform.apply_layout(positions),
            }
        } else {
            self.apply_with_confirm(change, self.config.confirm_timeout_secs)
        };
        match outcome {
            Ok(()) => self.log("显示设置已应用"),
            Err(error) => self.log(&format!("显示设置失败: {error}")),
        }
        self.refresh();
        let _ = self.event_tx.send(Event::Busy(false));
    }

    fn apply_with_confirm(&self, change: Change, seconds: u64) -> Result<()> {
        let (choice_tx, choice_rx) = bounded(1);
        *self.confirm.lock().expect("confirm lock") = Some(choice_tx);
        let _ = self.event_tx.send(Event::ConfirmRequest { seconds });

        let mut plan = DisplayPlan {
            platform: self.platform.as_ref(),
            change,
        };
        let result = execute(&mut plan, || {
            matches!(
                choice_rx.recv_timeout(Duration::from_secs(seconds)),
                Ok(ConfirmChoice::Keep)
            )
        });

        *self.confirm.lock().expect("confirm lock") = None;
        let _ = self.event_tx.send(Event::ConfirmDone);

        match result {
            Ok(PlanOutcome::Applied) => Ok(()),
            Ok(PlanOutcome::RolledBack { reason }) => {
                self.log(&format!("已还原: {reason}"));
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    fn maybe_auto_repair(&self) {
        if self.config.auto_repair {
            self.maybe_repair();
        }
    }

    fn maybe_repair(&self) {
        if self.desired_touch.is_empty() {
            return;
        }
        let Ok(touches) = self.platform.list_touch() else {
            return;
        };
        let supported = self.platform.capabilities().touch_binding.can_write();
        let mut acted = false;
        for action in touch::plan_repairs(&touches, &self.desired_touch, supported) {
            let RepairAction::Bind { device, display } = action;
            match self.platform.bind_touch(&device, &display) {
                Ok(()) => {
                    acted = true;
                    self.log(&format!(
                        "已自动修复触控绑定: {} → {}",
                        device.name, display.connector
                    ));
                }
                Err(error) => self.log(&format!("自动修复失败: {error}")),
            }
        }
        if acted {
            self.refresh();
        }
    }

    fn apply_preset(&mut self, index: usize) {
        let Some(preset) = self.presets.get(index).cloned() else {
            self.log("预设不存在");
            return;
        };

        let _ = self.event_tx.send(Event::Busy(true));
        match apply_preset_on(self.platform.as_ref(), &preset) {
            Ok(()) => {
                self.desired_touch = preset
                    .touch
                    .iter()
                    .map(|target| (target.device.clone(), target.display.clone()))
                    .collect();
                self.config.last_preset = Some(preset.name.clone());
                if let Err(error) = self.store.save_config(&self.config) {
                    self.log(&format!("保存设置失败: {error}"));
                }
                self.log(&format!("已应用预设「{}」", preset.name));
            }
            Err(error) => self.log(&format!("应用预设失败: {error}")),
        }
        self.refresh();
        let _ = self.event_tx.send(Event::Busy(false));
    }

    fn save_preset(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            self.log("预设名称不能为空");
            return;
        }

        let preset = match capture_preset(self.platform.as_ref(), name) {
            Ok(preset) => preset,
            Err(error) => {
                self.log(&format!("读取当前配置失败: {error}"));
                return;
            }
        };

        if let Some(existing) = self
            .presets
            .iter_mut()
            .find(|candidate| candidate.name == name)
        {
            *existing = preset;
        } else {
            self.presets.push(preset);
        }

        if let Err(error) = self.store.save_presets(&self.presets) {
            self.log(&format!("保存预设失败: {error}"));
        }
        self.desired_touch = self
            .presets
            .iter()
            .find(|candidate| candidate.name == name)
            .map(|preset| {
                preset
                    .touch
                    .iter()
                    .map(|target| (target.device.clone(), target.display.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let _ = self.event_tx.send(Event::Presets(self.presets.clone()));
        self.log(&format!("已保存预设「{name}」"));
    }

    fn import_preset(&mut self, path: &str) {
        match self.store.import_presets(Path::new(path)) {
            Ok(imported) => {
                for preset in imported {
                    if let Some(existing) = self
                        .presets
                        .iter_mut()
                        .find(|candidate| candidate.name == preset.name)
                    {
                        *existing = preset;
                    } else {
                        self.presets.push(preset);
                    }
                }
                if let Err(error) = self.store.save_presets(&self.presets) {
                    self.log(&format!("保存导入预设失败: {error}"));
                }
                let _ = self.event_tx.send(Event::Presets(self.presets.clone()));
                self.log("预设已导入");
            }
            Err(error) => self.log(&format!("导入失败: {error}")),
        }
    }

    fn export_preset(&self, path: &str) {
        match self.store.export_presets(&self.presets, Path::new(path)) {
            Ok(()) => self.log("预设已导出"),
            Err(error) => self.log(&format!("导出失败: {error}")),
        }
    }

    fn log(&self, message: &str) {
        log::info!("{message}");
        let _ = self.event_tx.send(Event::Log(message.to_string()));
    }
}

struct DisplayPlan<'a> {
    platform: &'a dyn Platform,
    change: Change,
}

impl PlanOps for DisplayPlan<'_> {
    type Snapshot = Vec<Display>;

    fn snapshot(&mut self) -> Result<Vec<Display>> {
        self.platform.list_displays()
    }

    fn apply(&mut self) -> Result<()> {
        match &self.change {
            Change::Mode(id, mode) => self.platform.set_mode(id, mode),
            Change::Layout(positions) => self.platform.apply_layout(positions),
        }
    }

    fn verify(&mut self) -> Result<()> {
        self.platform.list_displays().map(|_| ())
    }

    fn rollback(&mut self, snapshot: Vec<Display>) -> Result<()> {
        for display in &snapshot {
            if let Some(mode) = &display.current_mode {
                if mode.width > 0 {
                    let _ = self.platform.set_mode(&display.id, mode);
                }
            }
            let _ = self.platform.set_rotation(&display.id, display.rotation);
            let _ = self.platform.set_scale(&display.id, display.scale);
        }

        let positions: Vec<(DisplayId, (i32, i32))> = snapshot
            .iter()
            .map(|display| (display.id.clone(), (display.geometry.x, display.geometry.y)))
            .collect();
        self.platform.apply_layout(&positions)
    }
}

pub fn capture_preset(platform: &dyn Platform, name: &str) -> Result<Preset> {
    let mut preset = Preset::new(name);

    for display in platform.list_displays()? {
        preset.displays.push(DisplayTarget {
            id: display.id.clone(),
            mode: display.current_mode.clone(),
            rotation: Some(display.rotation),
            scale: Some(display.scale),
            primary: Some(display.primary),
            geometry: Some(display.geometry),
        });
    }

    if let Ok(touches) = platform.list_touch() {
        for device in touches {
            if let Some(bound) = device.bound_display {
                preset.touch.push(TouchTarget {
                    device: device.id,
                    display: bound,
                });
            }
        }
    }

    Ok(preset)
}

pub fn apply_preset_on(platform: &dyn Platform, preset: &Preset) -> Result<()> {
    let live = platform.list_displays()?;
    let live_ids: Vec<DisplayId> = live.iter().map(|display| display.id.clone()).collect();
    let mut positions = Vec::new();

    for target in &preset.displays {
        let Some((_, live_id)) = find_best(&target.id, &live_ids) else {
            continue;
        };
        let Some(display) = live.iter().find(|display| display.id == *live_id) else {
            continue;
        };

        if let Some(mode) = &target.mode {
            if mode.width > 0 {
                platform.set_mode(&display.id, mode)?;
            }
        }
        if let Some(rotation) = target.rotation {
            platform.set_rotation(&display.id, rotation)?;
        }
        if let Some(scale) = target.scale {
            platform.set_scale(&display.id, scale)?;
        }
        if let Some(geometry) = target.geometry {
            positions.push((display.id.clone(), (geometry.x, geometry.y)));
        }
        if target.primary == Some(true) {
            platform.set_primary(&display.id)?;
        }
    }

    if !positions.is_empty() {
        platform.apply_layout(&positions)?;
    }

    if let Ok(touches) = platform.list_touch() {
        for target in &preset.touch {
            let live_touch = touches.iter().find(|device| {
                device.id.vendor_id == target.device.vendor_id
                    && device.id.product_id == target.device.product_id
                    && device.id.name == target.device.name
            });
            let Some(live_touch) = live_touch else {
                continue;
            };
            let Some((_, live_display)) = find_best(&target.display, &live_ids) else {
                continue;
            };
            let _ = platform.bind_touch(&live_touch.id, live_display);
        }
    }

    Ok(())
}

/// 从「最近应用的预设」恢复触控修复目标;预设已删除时返回空表。
fn desired_touch_from(config: &Config, presets: &[Preset]) -> Vec<(TouchDeviceId, DisplayId)> {
    let Some(name) = config.last_preset.as_deref() else {
        return Vec::new();
    };
    presets
        .iter()
        .find(|preset| preset.name == name)
        .map(|preset| {
            preset
                .touch
                .iter()
                .map(|target| (target.device.clone(), target.display.clone()))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::mock::MockPlatform;

    fn worker(auto_repair: bool) -> (WorkerState, Receiver<Event>, Arc<MockPlatform>) {
        let platform = Arc::new(MockPlatform::default());
        let display = platform.list_displays().expect("mock displays")[0]
            .id
            .clone();
        let touch = platform.list_touch().expect("mock touch")[0].id.clone();
        let (event_tx, event_rx) = unbounded();
        let state = WorkerState {
            platform: platform.clone(),
            store: Store::with_dir(std::env::temp_dir().join("display-rig-app-tests")),
            config: Config {
                auto_repair,
                ..Config::default()
            },
            presets: Vec::new(),
            desired_touch: vec![(touch, display)],
            event_tx,
            confirm: Arc::new(Mutex::new(None)),
            poll_secs: Arc::new(AtomicU64::new(watcher::DEFAULT_POLL_SECS)),
            hotkeys_enabled: Arc::new(AtomicBool::new(true)),
        };
        (state, event_rx, platform)
    }

    fn touch_bound(platform: &MockPlatform) -> bool {
        platform.list_touch().expect("mock touch")[0]
            .bound_display
            .is_some()
    }

    #[test]
    fn auto_repair_is_gated_by_config() {
        let (mut disabled, _rx, platform) = worker(false);
        disabled.handle(Command::RepairAuto);
        assert!(!touch_bound(&platform), "关闭自动修复后不得重绑");

        let (mut enabled, _rx, platform) = worker(true);
        enabled.handle(Command::RepairAuto);
        assert!(touch_bound(&platform), "开启自动修复后才允许重绑");
    }

    #[test]
    fn manual_repair_ignores_config_gate() {
        let (mut state, _rx, platform) = worker(false);
        state.handle(Command::Repair);
        assert!(touch_bound(&platform), "手动修复不受自动修复开关影响");
    }

    #[test]
    fn startup_restores_last_applied_preset_touch_targets() {
        let device = TouchDeviceId {
            vendor_id: "04f3".to_string(),
            product_id: "2d4a".to_string(),
            name: "ELAN Touchscreen".to_string(),
            path: None,
        };
        let display = DisplayId {
            connector: "HDMI-1".to_string(),
            edid_vendor: None,
            edid_product: None,
            edid_serial: None,
            interface_path: None,
        };
        let mut preset = Preset::new("工作");
        preset.touch.push(TouchTarget {
            device: device.clone(),
            display: display.clone(),
        });

        let config = Config {
            last_preset: Some("工作".to_string()),
            ..Config::default()
        };
        assert_eq!(
            desired_touch_from(&config, &[preset.clone()]),
            vec![(device, display)]
        );

        let missing = Config {
            last_preset: Some("不存在".to_string()),
            ..Config::default()
        };
        assert!(desired_touch_from(&missing, &[preset]).is_empty());
        assert!(desired_touch_from(&Config::default(), &[]).is_empty());
    }
}
