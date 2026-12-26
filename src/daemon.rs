//! 超轻量后台托盘守护进程（`--tray` / `--daemon`）。
//!
//! 完全不初始化 Slint / winit / OpenGL 上下文，将常驻内存压在 20 MB 以内（Linux 实测 ~11 MB）。
//! 所有日常操作（触控绑定/解绑、每块屏独立旋转/缩放/设主屏、应用预设、修复触控、快捷设置）均可在托盘菜单直接完成。

use std::process::{Child, Command as ProcessCommand};
use std::sync::{Arc, Mutex};

use crate::app::{AppService, Command, Event};
use crate::core::model::{Display, TouchDevice};
use crate::core::preset::Preset;
use crate::store::Config;

#[derive(Clone, Default)]
struct SharedDaemonState {
    displays: Arc<Mutex<Vec<Display>>>,
    touches: Arc<Mutex<Vec<TouchDevice>>>,
    presets: Arc<Mutex<Vec<Preset>>>,
    config: Arc<Mutex<Config>>,
    gui_child: Arc<Mutex<Option<Child>>>,
}

impl SharedDaemonState {
    fn open_gui(&self, tab: Option<&str>) {
        let mut guard = self.gui_child.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(child) = guard.as_mut() {
            match child.try_wait() {
                Ok(None) => return,
                _ => {
                    *guard = None;
                }
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            let mut cmd = ProcessCommand::new(exe);
            cmd.arg("--gui");
            if let Some(tab) = tab {
                cmd.arg("--tab").arg(tab);
            }
            if let Ok(child) = cmd.spawn() {
                *guard = Some(child);
            }
        }
    }

    fn kill_gui(&self) {
        let mut guard = self.gui_child.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mut child) = guard.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub fn run() {
    if !crate::platform::try_single_instance() {
        // 已有守护进程在运行：静默退出，绝不发送 SHOW 避免开机或双启时误弹主界面！
        return;
    }

    let service = AppService::spawn();
    let state = SharedDaemonState::default();

    // 监听单实例 IPC：SHOW / SHOW:<tab> 拉起按需 GUI，RELOAD 重新加载配置，QUIT 退出。
    {
        let state = state.clone();
        let service = service.clone();
        crate::platform::spawn_ipc_listener(move |signal| match signal {
            "PING" | "" => {}
            "RELOAD" => service.send(Command::ReloadConfig),
            "QUIT" => {
                state.kill_gui();
                service.send(Command::Quit);
                crate::platform::cleanup_ipc();
                std::process::exit(0);
            }
            "SHOW" => state.open_gui(None),
            s if s.starts_with("SHOW:") => {
                let tab = s.trim_start_matches("SHOW:");
                state.open_gui(Some(tab));
            }
            _ => {}
        });
    }

    #[cfg(target_os = "linux")]
    run_linux_tray(service, state);

    #[cfg(not(target_os = "linux"))]
    {
        spawn_event_drain(service.clone(), state, None);
        run_headless_loop(service);
    }
}

fn spawn_event_drain(
    service: AppService,
    state: SharedDaemonState,
    on_update: Option<Box<dyn Fn() + Send + 'static>>,
) {
    std::thread::spawn(move || loop {
        let Some(event) = service.recv_timeout(std::time::Duration::from_secs(2)) else {
            continue;
        };
        let mut changed = false;
        match event {
            Event::Displays(list) => {
                if let Ok(mut guard) = state.displays.lock() {
                    *guard = list;
                    changed = true;
                }
            }
            Event::Touches(list) => {
                if let Ok(mut guard) = state.touches.lock() {
                    *guard = list;
                    changed = true;
                }
            }
            Event::Presets(list) => {
                if let Ok(mut guard) = state.presets.lock() {
                    *guard = list;
                    changed = true;
                }
            }
            Event::Config(cfg) => {
                if let Ok(mut guard) = state.config.lock() {
                    *guard = cfg;
                    changed = true;
                }
            }
            _ => {}
        }
        if changed {
            if let Some(ref notify) = on_update {
                notify();
            }
        }
    });
}

#[cfg(target_os = "linux")]
fn run_linux_tray(service: AppService, state: SharedDaemonState) {
    use crate::core::model::Rotation;
    use crate::store::TrayClickAction;
    use ksni::blocking::TrayMethods;
    use ksni::menu::{CheckmarkItem, StandardItem, SubMenu};
    use ksni::{MenuItem, ToolTip, Tray};

    struct DisplayRigTray {
        service: AppService,
        state: SharedDaemonState,
    }

    impl Tray for DisplayRigTray {
        fn id(&self) -> String {
            "display-rig".to_string()
        }

        fn icon_name(&self) -> String {
            "display-rig".to_string()
        }

        fn title(&self) -> String {
            "Display Rig".to_string()
        }

        fn tool_tip(&self) -> ToolTip {
            let d_count = self.state.displays.lock().map(|v| v.len()).unwrap_or(0);
            let t_count = self.state.touches.lock().map(|v| v.len()).unwrap_or(0);
            ToolTip {
                title: "Display Rig".to_string(),
                description: format!("{d_count} 块显示器 · {t_count} 个触控设备"),
                ..Default::default()
            }
        }

        fn activate(&mut self, _x: i32, _y: i32) {
            let action = self
                .state
                .config
                .lock()
                .map(|c| c.tray_click_action)
                .unwrap_or_default();
            match action {
                TrayClickAction::OpenWindow => self.state.open_gui(None),
                TrayClickAction::RepairTouch => self.service.send(Command::Repair),
                TrayClickAction::RotatePrimary => {
                    self.service.send(Command::RotatePrimary(Rotation::R90));
                }
            }
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            let displays = self
                .state
                .displays
                .lock()
                .map(|v| v.clone())
                .unwrap_or_default();
            let touches = self
                .state
                .touches
                .lock()
                .map(|v| v.clone())
                .unwrap_or_default();
            let presets = self
                .state
                .presets
                .lock()
                .map(|v| v.clone())
                .unwrap_or_default();
            let config = self
                .state
                .config
                .lock()
                .map(|c| c.clone())
                .unwrap_or_default();

            let mut items: Vec<MenuItem<Self>> = Vec::new();

            // 1. 触控绑定
            if !touches.is_empty() {
                let mut touch_menus: Vec<MenuItem<Self>> = Vec::new();
                for device in &touches {
                    let current_conn = device
                        .bound_display
                        .as_ref()
                        .map(|d| d.connector.clone())
                        .unwrap_or_default();
                    let label = if current_conn.is_empty() {
                        format!("{} [未绑定]", device.id.name)
                    } else {
                        format!("{} → {}", device.id.name, current_conn)
                    };

                    let mut sub: Vec<MenuItem<Self>> = displays
                        .iter()
                        .map(|disp| {
                            let dev_id = device.id.clone();
                            let disp_id = disp.id.clone();
                            let checked = current_conn == disp.id.connector;
                            let suffix = if disp.primary { " (主屏)" } else { "" };
                            CheckmarkItem {
                                label: format!("绑定到 {}{}", disp.name, suffix),
                                checked,
                                activate: Box::new(move |this: &mut Self| {
                                    this.service
                                        .send(Command::BindTouch(dev_id.clone(), disp_id.clone()));
                                }),
                                ..Default::default()
                            }
                            .into()
                        })
                        .collect();

                    sub.push(MenuItem::Separator);
                    let dev_id_unbind = device.id.clone();
                    sub.push(
                        StandardItem {
                            label: "解除绑定".to_string(),
                            enabled: !current_conn.is_empty(),
                            activate: Box::new(move |this: &mut Self| {
                                this.service
                                    .send(Command::UnbindTouch(dev_id_unbind.clone()));
                            }),
                            ..Default::default()
                        }
                        .into(),
                    );

                    touch_menus.push(
                        SubMenu {
                            label,
                            submenu: sub,
                            ..Default::default()
                        }
                        .into(),
                    );
                }

                touch_menus.push(MenuItem::Separator);
                touch_menus.push(
                    StandardItem {
                        label: "立即修复触控绑定".to_string(),
                        activate: Box::new(|this: &mut Self| this.service.send(Command::Repair)),
                        ..Default::default()
                    }
                    .into(),
                );

                items.push(
                    SubMenu {
                        label: format!("触控绑定 ({})", touches.len()),
                        submenu: touch_menus,
                        ..Default::default()
                    }
                    .into(),
                );
            }

            // 2. 每块显示器独立控制
            if !displays.is_empty() {
                let mut disp_menus: Vec<MenuItem<Self>> = Vec::new();
                for disp in &displays {
                    let scale_pct = (disp.scale * 100.0).round() as i32;
                    let star = if disp.primary { "★ " } else { "" };
                    let label = format!(
                        "{}{} ({}° · {}%)",
                        star,
                        disp.name,
                        disp.rotation.degrees(),
                        scale_pct
                    );

                    let next_rot = match disp.rotation {
                        Rotation::R0 => Rotation::R90,
                        Rotation::R90 => Rotation::R180,
                        Rotation::R180 => Rotation::R270,
                        Rotation::R270 => Rotation::R0,
                    };
                    let id_next = disp.id.clone();

                    let mut sub: Vec<MenuItem<Self>> = vec![
                        StandardItem {
                            label: format!("顺时针旋转 90° (→ {}°)", next_rot.degrees()),
                            activate: Box::new(move |this: &mut Self| {
                                this.service
                                    .send(Command::Rotate(id_next.clone(), next_rot));
                            }),
                            ..Default::default()
                        }
                        .into(),
                        MenuItem::Separator,
                    ];

                    for (rot, text) in [
                        (Rotation::R0, "旋转 0° (正常)"),
                        (Rotation::R90, "旋转 90° (左转)"),
                        (Rotation::R180, "旋转 180° (倒置)"),
                        (Rotation::R270, "旋转 270° (右转)"),
                    ] {
                        let id_r = disp.id.clone();
                        sub.push(
                            CheckmarkItem {
                                label: text.to_string(),
                                checked: disp.rotation == rot,
                                activate: Box::new(move |this: &mut Self| {
                                    this.service.send(Command::Rotate(id_r.clone(), rot));
                                }),
                                ..Default::default()
                            }
                            .into(),
                        );
                    }

                    sub.push(MenuItem::Separator);
                    let mut scale_items: Vec<MenuItem<Self>> = Vec::new();
                    for pct in [100, 125, 150, 175, 200] {
                        let id_s = disp.id.clone();
                        scale_items.push(
                            CheckmarkItem {
                                label: format!("{pct}%"),
                                checked: (scale_pct - pct).abs() <= 5,
                                activate: Box::new(move |this: &mut Self| {
                                    this.service
                                        .send(Command::SetScale(id_s.clone(), pct as f32 / 100.0));
                                }),
                                ..Default::default()
                            }
                            .into(),
                        );
                    }
                    sub.push(
                        SubMenu {
                            label: format!("缩放 ({scale_pct}%)"),
                            submenu: scale_items,
                            ..Default::default()
                        }
                        .into(),
                    );

                    let id_p = disp.id.clone();
                    sub.push(
                        CheckmarkItem {
                            label: "设为主显示器".to_string(),
                            checked: disp.primary,
                            enabled: !disp.primary,
                            activate: Box::new(move |this: &mut Self| {
                                this.service.send(Command::SetPrimary(id_p.clone()));
                            }),
                            ..Default::default()
                        }
                        .into(),
                    );

                    disp_menus.push(
                        SubMenu {
                            label,
                            submenu: sub,
                            ..Default::default()
                        }
                        .into(),
                    );
                }

                items.push(
                    SubMenu {
                        label: format!("显示器控制 ({})", displays.len()),
                        submenu: disp_menus,
                        ..Default::default()
                    }
                    .into(),
                );
            }

            // 3. 预设快速切换
            if !presets.is_empty() {
                let preset_items: Vec<MenuItem<Self>> = presets
                    .iter()
                    .enumerate()
                    .map(|(index, p)| {
                        StandardItem {
                            label: p.name.clone(),
                            activate: Box::new(move |this: &mut Self| {
                                this.service.send(Command::ApplyPreset(index));
                            }),
                            ..Default::default()
                        }
                        .into()
                    })
                    .collect();
                items.push(
                    SubMenu {
                        label: format!("应用预设 ({})", presets.len()),
                        submenu: preset_items,
                        ..Default::default()
                    }
                    .into(),
                );
            }

            items.push(MenuItem::Separator);

            // 4. 快捷开关
            let next_autostart = !config.autostart;
            items.push(
                CheckmarkItem {
                    label: "开机自启".to_string(),
                    checked: config.autostart,
                    activate: Box::new(move |this: &mut Self| {
                        this.service.send(Command::SetAutostart(next_autostart));
                    }),
                    ..Default::default()
                }
                .into(),
            );
            let next_repair = !config.auto_repair;
            items.push(
                CheckmarkItem {
                    label: "触控自动修复".to_string(),
                    checked: config.auto_repair,
                    activate: Box::new(move |this: &mut Self| {
                        this.service.send(Command::SetAutoRepair(next_repair));
                    }),
                    ..Default::default()
                }
                .into(),
            );

            items.push(MenuItem::Separator);
            items.push(
                StandardItem {
                    label: "刷新设备状态".to_string(),
                    activate: Box::new(|this: &mut Self| this.service.send(Command::Refresh)),
                    ..Default::default()
                }
                .into(),
            );
            items.push(
                StandardItem {
                    label: "打开完整界面...".to_string(),
                    activate: Box::new(|this: &mut Self| this.state.open_gui(None)),
                    ..Default::default()
                }
                .into(),
            );
            items.push(
                StandardItem {
                    label: "打开设置...".to_string(),
                    activate: Box::new(|this: &mut Self| this.state.open_gui(Some("settings"))),
                    ..Default::default()
                }
                .into(),
            );
            items.push(MenuItem::Separator);
            items.push(
                StandardItem {
                    label: "退出守护进程".to_string(),
                    activate: Box::new(|this: &mut Self| {
                        this.state.kill_gui();
                        this.service.send(Command::Quit);
                        crate::platform::cleanup_ipc();
                        std::process::exit(0);
                    }),
                    ..Default::default()
                }
                .into(),
            );
            items
        }
    }

    let tray = DisplayRigTray {
        service: service.clone(),
        state: state.clone(),
    };

    let handle = tray.spawn().ok();
    let notifier: Option<Box<dyn Fn() + Send + 'static>> = handle.as_ref().map(|h| {
        let h = h.clone();
        Box::new(move || {
            h.update(|_| {});
        }) as Box<dyn Fn() + Send + 'static>
    });

    spawn_event_drain(service, state, notifier);
    loop {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}

#[cfg(not(target_os = "linux"))]
fn run_headless_loop(_service: AppService) {
    loop {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}
