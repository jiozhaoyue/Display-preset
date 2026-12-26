//! Slint 视图模型、事件泵与回调接线。

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};

use crate::app::{AppService, Command, ConfirmChoice, Event};
use crate::core::capability::{Access, Capabilities};
use crate::core::model::{Display, Mode, Rotation, TouchDevice};
use crate::core::preset::Preset;
use crate::store::{CloseAction, Config, TrayClickAction, STARTUP_PRESET_LAST};

slint::include_modules!();

#[derive(Debug, Clone)]
pub struct LogEntry {
    pub time: String,
    pub level: &'static str,
    pub text: String,
}

pub struct UiState {
    pub displays: Vec<Display>,
    pub touches: Vec<TouchDevice>,
    pub capabilities: Capabilities,
    pub presets: Vec<Preset>,
    pub config: Config,
    pub logs: Vec<LogEntry>,
    pub selected_display: i32,
    pub staged_positions: Vec<(i32, i32)>,
    pub layout_dirty: bool,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            displays: Vec::new(),
            touches: Vec::new(),
            capabilities: Capabilities::unsupported(),
            presets: Vec::new(),
            config: Config::default(),
            logs: Vec::new(),
            selected_display: 0,
            staged_positions: Vec::new(),
            layout_dirty: false,
        }
    }
}

pub fn new_state() -> Rc<RefCell<UiState>> {
    Rc::new(RefCell::new(UiState::default()))
}

pub fn create_main_window() -> Result<MainWindow, slint::PlatformError> {
    let window = MainWindow::new()?;
    window.set_app_version(env!("CARGO_PKG_VERSION").into());
    Ok(window)
}

pub fn create_tray() -> Result<Tray, slint::PlatformError> {
    Tray::new()
}

fn current_time_label() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let offset_secs: u64 = 8 * 3600;
    let day_secs = (secs + offset_secs) % 86_400;
    let h = day_secs / 3600;
    let m = (day_secs % 3600) / 60;
    let s = day_secs % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

fn format_mode(mode: &Mode) -> String {
    format!(
        "{}×{}@{}Hz",
        mode.width,
        mode.height,
        mode.refresh_hz.round() as u32
    )
}

/// 根据当前模式、旋转角度与缩放倍率计算显示器在桌面坐标系中的真实逻辑宽高。
pub fn logical_size(display: &Display) -> (i32, i32) {
    let (raw_w, raw_h) = display
        .current_mode
        .as_ref()
        .map(|mode| (mode.width as f32, mode.height as f32))
        .unwrap_or((1920.0, 1080.0));
    let (rot_w, rot_h) = match display.rotation {
        Rotation::R90 | Rotation::R270 => (raw_h, raw_w),
        Rotation::R0 | Rotation::R180 => (raw_w, raw_h),
    };
    let scale = if display.scale.is_finite() && display.scale > 0.05 {
        display.scale
    } else {
        1.0
    };
    (
        (rot_w / scale).round() as i32,
        (rot_h / scale).round() as i32,
    )
}

fn position_for(state: &UiState, index: usize, display: &Display) -> (i32, i32) {
    state
        .staged_positions
        .get(index)
        .copied()
        .unwrap_or((display.geometry.x, display.geometry.y))
}

fn build_display_rows(state: &UiState) -> (Vec<DisplayRow>, i32, i32, i32, i32) {
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;

    let rows: Vec<DisplayRow> = state
        .displays
        .iter()
        .enumerate()
        .map(|(index, display)| {
            let modes: Vec<SharedString> = display
                .available_modes
                .iter()
                .map(|mode| format_mode(mode).into())
                .collect();
            let selected = display
                .current_mode
                .as_ref()
                .and_then(|current| {
                    display.available_modes.iter().position(|mode| {
                        mode.width == current.width
                            && mode.height == current.height
                            && (mode.refresh_hz - current.refresh_hz).abs() < 0.6
                    })
                })
                .map(|idx| idx as i32)
                .unwrap_or(-1);

            let (px, py) = position_for(state, index, display);
            let (lw, lh) = logical_size(display);

            min_x = min_x.min(px);
            min_y = min_y.min(py);
            max_x = max_x.max(px + lw);
            max_y = max_y.max(py + lh);

            let touch_label = state
                .touches
                .iter()
                .find(|t| {
                    t.bound_display
                        .as_ref()
                        .map(|d| d.connector == display.id.connector)
                        .unwrap_or(false)
                })
                .map(|t| t.id.name.clone())
                .unwrap_or_default();

            let refresh_label = display
                .current_mode
                .as_ref()
                .map(|m| format!("{}Hz", m.refresh_hz.round() as u32))
                .unwrap_or_else(|| "—".to_string());

            let scale_percent = (display.scale * 100.0).round() as i32;

            DisplayRow {
                index: index as i32,
                connector: display.id.connector.clone().into(),
                name: display.name.clone().into(),
                mode: display
                    .current_mode
                    .as_ref()
                    .map(format_mode)
                    .unwrap_or_else(|| "—".to_string())
                    .into(),
                refresh: refresh_label.into(),
                rotation_deg: display.rotation.degrees() as i32,
                rotation: format!("{}°", display.rotation.degrees()).into(),
                scale_percent,
                scale: format!("{scale_percent}%").into(),
                primary: display.primary,
                modes: ModelRc::new(VecModel::from(modes)),
                selected_mode: selected,
                can_write: state.capabilities.modes.can_write()
                    || state.capabilities.rotation.can_write()
                    || state.capabilities.scale.can_write()
                    || state.capabilities.primary.can_write(),
                can_write_scale: state.capabilities.scale.can_write(),
                x: px,
                y: py,
                w: lw.max(100),
                h: lh.max(100),
                raw_size: display
                    .current_mode
                    .as_ref()
                    .map(|m| format!("{}×{}", m.width, m.height))
                    .unwrap_or_else(|| "—".to_string())
                    .into(),
                logical_size: format!("{lw}×{lh}").into(),
                touch_label: touch_label.into(),
            }
        })
        .collect();

    if rows.is_empty() {
        return (rows, 0, 0, 1920, 1080);
    }
    let span_w = (max_x - min_x).max(400);
    let span_h = (max_y - min_y).max(300);
    (rows, min_x, min_y, span_w, span_h)
}

fn build_touch_rows(
    touches: &[TouchDevice],
    displays: &[Display],
    capabilities: &Capabilities,
) -> Vec<TouchRow> {
    let options: Vec<SharedString> = displays
        .iter()
        .map(|display| display.name.clone().into())
        .collect();

    touches
        .iter()
        .enumerate()
        .map(|(index, device)| {
            let bound = device.bound_display.as_ref().and_then(|bound| {
                displays
                    .iter()
                    .find(|display| display.id.connector == bound.connector)
            });
            let bound_index = bound
                .and_then(|bound| {
                    displays
                        .iter()
                        .position(|display| display.id.connector == bound.id.connector)
                })
                .map(|idx| idx as i32)
                .unwrap_or(-1);
            let bound_label = bound
                .map(|display| display.name.clone())
                .unwrap_or_else(|| "未绑定".to_string());
            let (status, status_code) = if !capabilities.touch_binding.can_write() {
                ("不支持", 0)
            } else if device.pending_verify {
                ("待生效", 2)
            } else if device.bound_display.is_some() {
                ("已绑定", 1)
            } else {
                ("未绑定", 3)
            };

            TouchRow {
                index: index as i32,
                name: device.id.name.clone().into(),
                vendor: device.id.vendor_id.clone().into(),
                product: device.id.product_id.clone().into(),
                status: status.into(),
                status_code,
                bound: bound_label.into(),
                can_write: capabilities.touch_binding.can_write(),
                bound_index,
                display_options: ModelRc::new(VecModel::from(options.clone())),
            }
        })
        .collect()
}

fn build_preset_rows(presets: &[Preset]) -> Vec<PresetRow> {
    presets
        .iter()
        .enumerate()
        .map(|(index, preset)| PresetRow {
            index: index as i32,
            name: preset.name.clone().into(),
            summary: format!("{} 屏 · {} 触控", preset.displays.len(), preset.touch.len()).into(),
        })
        .collect()
}

fn rebuild_displays(window: &MainWindow, state: &UiState) {
    let (rows, min_x, min_y, span_w, span_h) = build_display_rows(state);
    window.set_displays(ModelRc::new(VecModel::from(rows)));
    window.set_display_count(state.displays.len() as i32);
    window.set_layout_min_x(min_x);
    window.set_layout_min_y(min_y);
    window.set_layout_span_w(span_w);
    window.set_layout_span_h(span_h);
    window.set_layout_dirty(state.layout_dirty);
    window.set_selected_display(state.selected_display);
}

fn rebuild_touches(window: &MainWindow, state: &UiState) {
    window.set_touches(ModelRc::new(VecModel::from(build_touch_rows(
        &state.touches,
        &state.displays,
        &state.capabilities,
    ))));
    window.set_touch_count(state.touches.len() as i32);
}

fn rebuild_presets(window: &MainWindow, state: &UiState) {
    window.set_presets(ModelRc::new(VecModel::from(build_preset_rows(
        &state.presets,
    ))));
    window.set_preset_count(state.presets.len() as i32);
    rebuild_startup_preset_options(window, state);
}

fn rebuild_startup_preset_options(window: &MainWindow, state: &UiState) {
    let mut options: Vec<SharedString> = vec!["不自动应用".into(), "上次应用的预设".into()];
    for preset in &state.presets {
        options.push(preset.name.clone().into());
    }
    let selected = match state.config.startup_preset.as_deref() {
        None => 0,
        Some(STARTUP_PRESET_LAST) => 1,
        Some(name) => state
            .presets
            .iter()
            .position(|p| p.name == name)
            .map(|i| (i + 2) as i32)
            .unwrap_or(0),
    };
    window.set_startup_preset_options(ModelRc::new(VecModel::from(options)));
    window.set_startup_preset_index(selected);
}

fn apply_config_to_window(window: &MainWindow, state: &UiState) {
    let cfg = &state.config;
    window.set_autostart(cfg.autostart);
    window.set_start_minimized(cfg.start_minimized);
    window.set_tray_enabled(cfg.tray_enabled);
    window.set_close_action(cfg.close_action.as_index());
    window.set_tray_click_action(cfg.tray_click_action.as_index());
    window.set_auto_repair(cfg.auto_repair);
    window.set_poll_interval_secs(cfg.poll_interval_secs as i32);
    window.set_confirm_timeout_secs(cfg.confirm_timeout_secs as i32);
    window.set_layout_snap(cfg.layout_snap);
    window.set_hotkeys_enabled(cfg.hotkeys_enabled);
    rebuild_startup_preset_options(window, state);
}

fn rebuild_logs(window: &MainWindow, state: &UiState) {
    let rows: Vec<LogRow> = state
        .logs
        .iter()
        .rev()
        .enumerate()
        .map(|(index, entry)| LogRow {
            index: index as i32,
            time: entry.time.clone().into(),
            level: entry.level.into(),
            text: entry.text.clone().into(),
        })
        .collect();
    window.set_logs(ModelRc::new(VecModel::from(rows)));
    window.set_log_count(state.logs.len() as i32);
}

fn push_log(state: &mut UiState, level: &'static str, text: String) {
    state.logs.push(LogEntry {
        time: current_time_label(),
        level,
        text,
    });
    if state.logs.len() > 200 {
        state.logs.remove(0);
    }
}

fn access_label(access: Access) -> &'static str {
    match access {
        Access::ReadOnly => "只读",
        Access::ReadWrite => "可写",
        Access::Unsupported => "不支持",
    }
}

fn capabilities_text(capabilities: &Capabilities) -> String {
    let mut text = format!(
        "显示器 {} · 模式 {} · 旋转 {} · 缩放 {} · 主屏 {} · 排列 {} · 触控 {} · 热键 {} · 自启 {}",
        access_label(capabilities.displays),
        access_label(capabilities.modes),
        access_label(capabilities.rotation),
        access_label(capabilities.scale),
        access_label(capabilities.primary),
        access_label(capabilities.layout),
        access_label(capabilities.touch_binding),
        access_label(capabilities.hotkeys),
        access_label(capabilities.autostart),
    );
    for note in &capabilities.notes {
        text.push(char::from(10));
        text.push_str(note);
    }
    text
}

pub fn apply_event(window: &MainWindow, state: &Rc<RefCell<UiState>>, event: Event) {
    match event {
        Event::Displays(displays) => {
            {
                let mut s = state.borrow_mut();
                if !s.layout_dirty {
                    s.staged_positions = displays
                        .iter()
                        .map(|d| (d.geometry.x, d.geometry.y))
                        .collect();
                }
                if s.selected_display as usize >= displays.len() {
                    s.selected_display = 0;
                }
                s.displays = displays;
            }
            let s = state.borrow();
            rebuild_displays(window, &s);
            rebuild_touches(window, &s);
        }
        Event::Touches(touches) => {
            state.borrow_mut().touches = touches;
            let s = state.borrow();
            rebuild_displays(window, &s);
            rebuild_touches(window, &s);
        }
        Event::Capabilities(capabilities) => {
            state.borrow_mut().capabilities = capabilities;
            let s = state.borrow();
            window.set_capabilities_text(capabilities_text(&s.capabilities).into());
            window.set_autostart_supported(s.capabilities.autostart.can_write());
            window.set_auto_repair_supported(s.capabilities.touch_auto_repair.can_write());
            window.set_hotkeys_supported(s.capabilities.hotkeys.can_write());
            rebuild_displays(window, &s);
            rebuild_touches(window, &s);
        }
        Event::Presets(presets) => {
            state.borrow_mut().presets = presets;
            let s = state.borrow();
            rebuild_presets(window, &s);
        }
        Event::Config(config) => {
            state.borrow_mut().config = config;
            let s = state.borrow();
            apply_config_to_window(window, &s);
        }
        Event::DaemonStatus {
            running,
            autostart_backend,
            config_path,
        } => {
            window.set_daemon_running(running);
            window.set_autostart_backend(autostart_backend.into());
            window.set_config_path(config_path.into());
        }
        Event::Log(line) => {
            let mut s = state.borrow_mut();
            window.set_status_text(line.clone().into());
            window.set_status_error(false);
            push_log(&mut s, "信息", line);
            rebuild_logs(window, &s);
        }
        Event::Error(line) => {
            let mut s = state.borrow_mut();
            window.set_status_text(line.clone().into());
            window.set_status_error(true);
            push_log(&mut s, "错误", line);
            rebuild_logs(window, &s);
        }
        Event::Busy(busy) => window.set_busy(busy),
        Event::ConfirmRequest { seconds } => {
            window.set_confirm_seconds(seconds as i32);
            window.set_confirm_visible(true);
        }
        Event::ConfirmDone => window.set_confirm_visible(false),
    }
}

/// 将拖动后的坐标吸附到其它显示器边缘（阈值以逻辑像素计）。
fn snap_position(
    target_idx: usize,
    raw_x: i32,
    raw_y: i32,
    displays: &[Display],
    positions: &[(i32, i32)],
) -> (i32, i32) {
    let Some(target) = displays.get(target_idx) else {
        return (raw_x, raw_y);
    };
    let (tw, th) = logical_size(target);
    let threshold = 64;
    let mut best_x = raw_x;
    let mut best_dx = threshold + 1;
    let mut best_y = raw_y;
    let mut best_dy = threshold + 1;

    for (idx, other) in displays.iter().enumerate() {
        if idx == target_idx {
            continue;
        }
        let (ox, oy) = positions
            .get(idx)
            .copied()
            .unwrap_or((other.geometry.x, other.geometry.y));
        let (ow, oh) = logical_size(other);

        for cand_x in [ox, ox + ow - tw, ox + ow, ox - tw] {
            let d = (raw_x - cand_x).abs();
            if d < best_dx {
                best_dx = d;
                best_x = cand_x;
            }
        }
        for cand_y in [oy, oy + oh - th, oy + oh, oy - th] {
            let d = (raw_y - cand_y).abs();
            if d < best_dy {
                best_dy = d;
                best_y = cand_y;
            }
        }
    }

    (best_x, best_y)
}

fn dispatch_config_update(
    state: &Rc<RefCell<UiState>>,
    service: &AppService,
    mutate: impl FnOnce(&mut Config),
) {
    let next = {
        let mut s = state.borrow_mut();
        mutate(&mut s.config);
        s.config.clone()
    };
    service.send(Command::UpdateConfig(next));
}

pub fn wire_callbacks(window: &MainWindow, service: &AppService, state: &Rc<RefCell<UiState>>) {
    {
        let service = service.clone();
        window.on_refresh(move || service.send(Command::Refresh));
    }

    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_select_display(move |index| {
            let mut s = state.borrow_mut();
            if (index as usize) < s.displays.len() {
                s.selected_display = index;
                if let Some(w) = weak.upgrade() {
                    w.set_selected_display(index);
                }
            }
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_apply_mode(move |display_index, label| {
            let s = state.borrow();
            let Some(display) = s.displays.get(display_index as usize) else {
                return;
            };
            let Some(mode) = display
                .available_modes
                .iter()
                .find(|mode| format_mode(mode) == label.as_str())
            else {
                return;
            };
            if let Some(cur) = &display.current_mode {
                if cur.width == mode.width
                    && cur.height == mode.height
                    && (cur.refresh_hz - mode.refresh_hz).abs() < 0.6
                {
                    return;
                }
            }
            service.send(Command::ApplyMode(display.id.clone(), mode.clone()));
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_rotate(move |display_index, degrees| {
            let s = state.borrow();
            let Some(display) = s.displays.get(display_index as usize) else {
                return;
            };
            let Some(rotation) = Rotation::from_degrees(degrees as u32) else {
                return;
            };
            if display.rotation == rotation {
                return;
            }
            service.send(Command::Rotate(display.id.clone(), rotation));
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_set_scale(move |display_index, percent| {
            let s = state.borrow();
            let Some(display) = s.displays.get(display_index as usize) else {
                return;
            };
            let factor = (percent as f32) / 100.0;
            if (display.scale - factor).abs() < 0.01 {
                return;
            }
            service.send(Command::SetScale(display.id.clone(), factor));
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_set_primary(move |display_index| {
            let s = state.borrow();
            let Some(display) = s.displays.get(display_index as usize) else {
                return;
            };
            if display.primary {
                return;
            }
            service.send(Command::SetPrimary(display.id.clone()));
        });
    }

    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_layout_preview(move |display_index, x, y| {
            let mut s = state.borrow_mut();
            let idx = display_index as usize;
            if idx >= s.displays.len() {
                return;
            }
            if s.staged_positions.len() != s.displays.len() {
                s.staged_positions = s
                    .displays
                    .iter()
                    .map(|d| (d.geometry.x, d.geometry.y))
                    .collect();
            }
            let (sx, sy) = if s.config.layout_snap {
                snap_position(idx, x, y, &s.displays, &s.staged_positions)
            } else {
                (x, y)
            };
            s.staged_positions[idx] = (sx, sy);

            let min_x = s.staged_positions.iter().map(|p| p.0).min().unwrap_or(0);
            let min_y = s.staged_positions.iter().map(|p| p.1).min().unwrap_or(0);
            for pos in &mut s.staged_positions {
                pos.0 -= min_x;
                pos.1 -= min_y;
            }

            let dirty = s
                .displays
                .iter()
                .zip(s.staged_positions.iter())
                .any(|(d, (px, py))| d.geometry.x != *px || d.geometry.y != *py);
            s.layout_dirty = dirty;
            s.selected_display = display_index;
            if let Some(w) = weak.upgrade() {
                rebuild_displays(&w, &s);
            }
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        let weak = window.as_weak();
        window.on_apply_staged_layout(move || {
            let mut s = state.borrow_mut();
            if !s.layout_dirty {
                return;
            }
            let positions: Vec<(crate::core::model::DisplayId, (i32, i32))> = s
                .displays
                .iter()
                .enumerate()
                .map(|(index, display)| (display.id.clone(), position_for(&s, index, display)))
                .collect();
            s.layout_dirty = false;
            if let Some(w) = weak.upgrade() {
                w.set_layout_dirty(false);
            }
            service.send(Command::ApplyLayout(positions));
        });
    }

    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_reset_staged_layout(move || {
            let mut s = state.borrow_mut();
            s.staged_positions = s
                .displays
                .iter()
                .map(|d| (d.geometry.x, d.geometry.y))
                .collect();
            s.layout_dirty = false;
            if let Some(w) = weak.upgrade() {
                rebuild_displays(&w, &s);
            }
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_bind_touch(move |touch_index, display_name| {
            let s = state.borrow();
            let Some(device) = s.touches.get(touch_index as usize) else {
                return;
            };
            let Some(display) = s
                .displays
                .iter()
                .find(|display| display.name == display_name.as_str())
            else {
                return;
            };
            if device
                .bound_display
                .as_ref()
                .map(|b| b.connector == display.id.connector)
                .unwrap_or(false)
            {
                return;
            }
            service.send(Command::BindTouch(device.id.clone(), display.id.clone()));
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_unbind_touch(move |touch_index| {
            let s = state.borrow();
            let Some(device) = s.touches.get(touch_index as usize) else {
                return;
            };
            service.send(Command::UnbindTouch(device.id.clone()));
        });
    }

    {
        let service = service.clone();
        window.on_apply_preset(move |index| service.send(Command::ApplyPreset(index as usize)));
    }

    {
        let service = service.clone();
        window.on_save_preset(move |name| service.send(Command::SavePreset(name.to_string())));
    }

    {
        let service = service.clone();
        window.on_import_preset(move || {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Display Rig preset", &["json"])
                .pick_file()
            {
                service.send(Command::ImportPreset(path.to_string_lossy().to_string()));
            }
        });
    }

    {
        let service = service.clone();
        window.on_export_preset(move || {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Display Rig preset", &["json"])
                .save_file()
            {
                service.send(Command::ExportPreset(path.to_string_lossy().to_string()));
            }
        });
    }

    // ---------- Settings callbacks ----------

    {
        let service = service.clone();
        let state = state.clone();
        window.on_set_autostart(move |enabled| {
            dispatch_config_update(&state, &service, |c| c.autostart = enabled);
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_set_start_minimized(move |enabled| {
            dispatch_config_update(&state, &service, |c| c.start_minimized = enabled);
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_set_tray_enabled(move |enabled| {
            dispatch_config_update(&state, &service, |c| c.tray_enabled = enabled);
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_set_close_action(move |index| {
            dispatch_config_update(&state, &service, |c| {
                c.close_action = CloseAction::from_index(index);
            });
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_set_tray_click_action(move |index| {
            dispatch_config_update(&state, &service, |c| {
                c.tray_click_action = TrayClickAction::from_index(index);
            });
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_set_startup_preset(move |index| {
            let selected = {
                let s = state.borrow();
                match index {
                    0 => None,
                    1 => Some(STARTUP_PRESET_LAST.to_string()),
                    i if i >= 2 => s.presets.get((i - 2) as usize).map(|p| p.name.clone()),
                    _ => None,
                }
            };
            dispatch_config_update(&state, &service, |c| c.startup_preset = selected);
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_set_auto_repair(move |enabled| {
            dispatch_config_update(&state, &service, |c| c.auto_repair = enabled);
            if enabled {
                service.send(Command::Repair);
            }
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_set_poll_interval(move |secs| {
            let secs = (secs as u64).clamp(2, 60);
            dispatch_config_update(&state, &service, |c| c.poll_interval_secs = secs);
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_set_confirm_timeout(move |secs| {
            let secs = (secs as u64).min(60);
            dispatch_config_update(&state, &service, |c| c.confirm_timeout_secs = secs);
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_set_layout_snap(move |enabled| {
            dispatch_config_update(&state, &service, |c| c.layout_snap = enabled);
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_set_hotkeys_enabled(move |enabled| {
            dispatch_config_update(&state, &service, |c| c.hotkeys_enabled = enabled);
        });
    }

    {
        let service = service.clone();
        window.on_repair_touch_now(move || service.send(Command::Repair));
    }

    {
        let service = service.clone();
        window.on_open_config_dir(move || service.send(Command::OpenConfigDir));
    }

    {
        let service = service.clone();
        window.on_restart_daemon(move || service.send(Command::RestartDaemon));
    }

    {
        let service = service.clone();
        window.on_reset_config(move || service.send(Command::ResetConfig));
    }

    {
        let weak = window.as_weak();
        window.on_minimize_to_tray(move || {
            #[cfg(target_os = "linux")]
            {
                if !crate::platform::is_daemon_running() {
                    if let Ok(exe) = std::env::current_exe() {
                        let _ = std::process::Command::new(exe)
                            .arg("--tray")
                            .stdin(std::process::Stdio::null())
                            .stdout(std::process::Stdio::null())
                            .stderr(std::process::Stdio::null())
                            .spawn();
                    }
                }
                crate::platform::notify_daemon_reload();
                if let Some(w) = weak.upgrade() {
                    let _ = w.hide();
                }
                let _ = slint::quit_event_loop();
            }
            #[cfg(not(target_os = "linux"))]
            {
                if let Some(w) = weak.upgrade() {
                    let _ = w.hide();
                }
            }
        });
    }

    window.on_quit_all(|| {
        crate::platform::notify_daemon_quit();
        std::process::exit(0);
    });

    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_clear_logs(move || {
            let mut s = state.borrow_mut();
            s.logs.clear();
            if let Some(w) = weak.upgrade() {
                rebuild_logs(&w, &s);
            }
        });
    }

    {
        let service = service.clone();
        window.on_confirm_keep(move || {
            service.confirm(ConfirmChoice::Keep);
        });
    }

    {
        let service = service.clone();
        window.on_confirm_revert(move || {
            service.confirm(ConfirmChoice::Revert);
        });
    }

    window.on_quit(|| std::process::exit(0));
}

pub fn start_event_pump(
    window: &MainWindow,
    service: &AppService,
    state: &Rc<RefCell<UiState>>,
) -> Timer {
    let timer = Timer::default();
    let window = window.as_weak();
    let service = service.clone();
    let state = state.clone();

    timer.start(TimerMode::Repeated, Duration::from_millis(100), move || {
        let Some(window) = window.upgrade() else {
            return;
        };
        while let Some(event) = service.try_recv() {
            apply_event(&window, &state, event);
        }
    });
    timer
}

pub fn start_confirm_countdown(window: &MainWindow, service: &AppService) -> Timer {
    let timer = Timer::default();
    let window = window.as_weak();
    let service = service.clone();

    timer.start(TimerMode::Repeated, Duration::from_secs(1), move || {
        let Some(window) = window.upgrade() else {
            return;
        };
        if !window.get_confirm_visible() {
            return;
        }
        let remaining = window.get_confirm_seconds() - 1;
        window.set_confirm_seconds(remaining);
        if remaining <= 0 {
            service.confirm(ConfirmChoice::Revert);
            window.set_confirm_visible(false);
        }
    });
    timer
}

pub fn wire_tray(tray: &Tray, service: &AppService, window: &MainWindow) {
    let refresh = service.clone();
    tray.on_refresh(move || refresh.send(Command::Refresh));
    tray.on_quit(|| std::process::exit(0));

    let window = window.as_weak();
    tray.on_show_window(move || {
        if let Some(window) = window.upgrade() {
            let _ = window.show();
            window.window().request_redraw();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::{DisplayId, Geometry};

    fn make_display(
        name: &str,
        w: u32,
        h: u32,
        scale: f32,
        rotation: Rotation,
        x: i32,
        y: i32,
    ) -> Display {
        Display {
            id: DisplayId::from_connector(name),
            name: name.to_string(),
            enabled: true,
            primary: false,
            rotation,
            scale,
            geometry: Geometry { x, y },
            current_mode: Some(Mode::new(w, h, 60.0)),
            available_modes: vec![Mode::new(w, h, 60.0)],
        }
    }

    #[test]
    fn logical_size_swaps_for_quarter_turns_and_divides_by_scale() {
        let dp = make_display("DP-1", 3840, 2160, 1.7, Rotation::R0, 0, 0);
        assert_eq!(logical_size(&dp), (2259, 1271));

        let hdmi = make_display("HDMI-A-1", 1080, 2160, 1.5, Rotation::R270, 0, 1271);
        assert_eq!(logical_size(&hdmi), (1440, 720));
    }

    #[test]
    fn snap_position_aligns_edges_cleanly() {
        let dp = make_display("DP-1", 3840, 2160, 1.7, Rotation::R0, 0, 0);
        let hdmi = make_display("HDMI-A-1", 1080, 2160, 1.5, Rotation::R270, 0, 1271);
        let positions = vec![(0, 0), (0, 1271)];
        let (sx, sy) = snap_position(1, 20, 1290, &[dp, hdmi], &positions);
        assert_eq!((sx, sy), (0, 1271));
    }
}
