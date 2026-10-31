//! Slint 视图模型、事件泵与回调接线。

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};

use crate::app::{AppService, Command, ConfirmChoice, Event};
use crate::core::capability::{Access, Capabilities};
use crate::core::model::{Display, Mode, TouchDevice};
use crate::core::preset::Preset;

slint::include_modules!();

pub struct UiState {
    pub displays: Vec<Display>,
    pub touches: Vec<TouchDevice>,
    pub capabilities: Capabilities,
    pub presets: Vec<Preset>,
    pub logs: Vec<String>,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            displays: Vec::new(),
            touches: Vec::new(),
            capabilities: Capabilities::unsupported(),
            presets: Vec::new(),
            logs: Vec::new(),
        }
    }
}

pub fn new_state() -> Rc<RefCell<UiState>> {
    Rc::new(RefCell::new(UiState::default()))
}

pub fn create_main_window() -> Result<MainWindow, slint::PlatformError> {
    MainWindow::new()
}

pub fn create_tray() -> Result<Tray, slint::PlatformError> {
    Tray::new()
}

fn format_mode(mode: &Mode) -> String {
    format!(
        "{}x{}@{}",
        mode.width,
        mode.height,
        mode.refresh_hz.round() as u32
    )
}

fn build_display_rows(displays: &[Display], capabilities: &Capabilities) -> Vec<DisplayRow> {
    displays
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
                .map(|index| index as i32)
                .unwrap_or(-1);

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
                rotation: format!("{}°", display.rotation.degrees()).into(),
                scale: format!("{:.2}", display.scale).into(),
                primary: display.primary,
                modes: ModelRc::new(VecModel::from(modes)),
                selected_mode: selected,
                can_write: capabilities.modes.can_write()
                    || capabilities.rotation.can_write()
                    || capabilities.scale.can_write()
                    || capabilities.primary.can_write(),
                x: display.geometry.x,
                y: display.geometry.y,
                w: display
                    .current_mode
                    .as_ref()
                    .map(|mode| mode.width as i32)
                    .unwrap_or(1920),
                h: display
                    .current_mode
                    .as_ref()
                    .map(|mode| mode.height as i32)
                    .unwrap_or(1080),
            }
        })
        .collect()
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
                .map(|index| index as i32)
                .unwrap_or(-1);
            let bound_label = bound
                .map(|display| display.name.clone())
                .unwrap_or_else(|| "—".to_string());
            let status = if !capabilities.touch_binding.can_write() {
                "不支持"
            } else if device.pending_verify {
                "待生效"
            } else if device.bound_display.is_some() {
                "已绑定"
            } else {
                "未绑定"
            };

            TouchRow {
                index: index as i32,
                name: device.id.name.clone().into(),
                vendor: device.id.vendor_id.clone().into(),
                product: device.id.product_id.clone().into(),
                status: status.into(),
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
            summary: format!("{} 屏 / {} 触控", preset.displays.len(), preset.touch.len()).into(),
        })
        .collect()
}

fn rebuild_displays(window: &MainWindow, state: &UiState) {
    window.set_displays(ModelRc::new(VecModel::from(build_display_rows(
        &state.displays,
        &state.capabilities,
    ))));
}

fn rebuild_touches(window: &MainWindow, state: &UiState) {
    window.set_touches(ModelRc::new(VecModel::from(build_touch_rows(
        &state.touches,
        &state.displays,
        &state.capabilities,
    ))));
}

fn rebuild_presets(window: &MainWindow, state: &UiState) {
    window.set_presets(ModelRc::new(VecModel::from(build_preset_rows(
        &state.presets,
    ))));
}

fn rebuild_logs(window: &MainWindow, state: &UiState) {
    let rows: Vec<LogRow> = state
        .logs
        .iter()
        .enumerate()
        .map(|(index, text)| LogRow {
            index: index as i32,
            text: text.clone().into(),
        })
        .collect();
    window.set_logs(ModelRc::new(VecModel::from(rows)));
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
        "显示器 {} | 模式 {} | 旋转 {} | 缩放 {} | 主屏 {} | 排列 {} | 触控 {} | 热键 {} | 自启 {}",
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
        text.push('\n');
        text.push_str(note);
    }
    text
}

pub fn apply_event(window: &MainWindow, state: &Rc<RefCell<UiState>>, event: Event) {
    match event {
        Event::Displays(displays) => {
            state.borrow_mut().displays = displays;
            let state = state.borrow();
            rebuild_displays(window, &state);
            rebuild_touches(window, &state);
        }
        Event::Touches(touches) => {
            state.borrow_mut().touches = touches;
            let state = state.borrow();
            rebuild_touches(window, &state);
        }
        Event::Capabilities(capabilities) => {
            state.borrow_mut().capabilities = capabilities;
            let state = state.borrow();
            window.set_capabilities_text(capabilities_text(&state.capabilities).into());
            // 设置页控件按能力矩阵禁用:不支持的能力不得"看似可点但必然失败"。
            window.set_autostart_supported(state.capabilities.autostart.can_write());
            window.set_auto_repair_supported(state.capabilities.touch_auto_repair.can_write());
            window.set_hotkeys_supported(state.capabilities.hotkeys.can_write());
            rebuild_displays(window, &state);
            rebuild_touches(window, &state);
        }
        Event::Presets(presets) => {
            state.borrow_mut().presets = presets;
            let state = state.borrow();
            rebuild_presets(window, &state);
        }
        Event::Log(line) => {
            let mut state = state.borrow_mut();
            state.logs.push(line);
            if state.logs.len() > 200 {
                state.logs.remove(0);
            }
            rebuild_logs(window, &state);
        }
        Event::Error(line) => {
            window.set_status_text(format!("错误: {line}").into());
            let mut state = state.borrow_mut();
            state.logs.push(format!("错误: {line}"));
            if state.logs.len() > 200 {
                state.logs.remove(0);
            }
            rebuild_logs(window, &state);
        }
        Event::Busy(busy) => window.set_busy(busy),
        Event::ConfirmRequest { seconds } => {
            window.set_confirm_seconds(seconds as i32);
            window.set_confirm_visible(true);
        }
        Event::ConfirmDone => window.set_confirm_visible(false),
    }
}

pub fn wire_callbacks(window: &MainWindow, service: &AppService, state: &Rc<RefCell<UiState>>) {
    {
        let service = service.clone();
        window.on_refresh(move || service.send(Command::Refresh));
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_apply_mode(move |display_index, label| {
            let state = state.borrow();
            let Some(display) = state.displays.get(display_index as usize) else {
                return;
            };
            let Some(mode) = display
                .available_modes
                .iter()
                .find(|mode| format_mode(mode) == label.as_str())
            else {
                return;
            };
            service.send(Command::ApplyMode(display.id.clone(), mode.clone()));
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_rotate(move |display_index, degrees| {
            let state = state.borrow();
            let Some(display) = state.displays.get(display_index as usize) else {
                return;
            };
            let Some(rotation) = crate::core::model::Rotation::from_degrees(degrees as u32) else {
                return;
            };
            service.send(Command::Rotate(display.id.clone(), rotation));
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_set_primary(move |display_index| {
            let state = state.borrow();
            let Some(display) = state.displays.get(display_index as usize) else {
                return;
            };
            service.send(Command::SetPrimary(display.id.clone()));
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_layout_changed(move |display_index, x, y| {
            let state = state.borrow();
            let positions: Vec<(crate::core::model::DisplayId, (i32, i32))> = state
                .displays
                .iter()
                .enumerate()
                .map(|(index, display)| {
                    let position = if index == display_index as usize {
                        (x, y)
                    } else {
                        (display.geometry.x, display.geometry.y)
                    };
                    (display.id.clone(), position)
                })
                .collect();
            service.send(Command::ApplyLayout(positions));
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_bind_touch(move |touch_index, display_name| {
            let state = state.borrow();
            let Some(device) = state.touches.get(touch_index as usize) else {
                return;
            };
            let Some(display) = state
                .displays
                .iter()
                .find(|display| display.name == display_name.as_str())
            else {
                return;
            };
            service.send(Command::BindTouch(device.id.clone(), display.id.clone()));
        });
    }

    {
        let service = service.clone();
        let state = state.clone();
        window.on_unbind_touch(move |touch_index| {
            let state = state.borrow();
            let Some(device) = state.touches.get(touch_index as usize) else {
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

    {
        let service = service.clone();
        window.on_set_autostart(move |enabled| service.send(Command::SetAutostart(enabled)));
    }

    {
        let service = service.clone();
        window.on_set_auto_repair(move |enabled| service.send(Command::SetAutoRepair(enabled)));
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
