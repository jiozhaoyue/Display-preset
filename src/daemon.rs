//! 超轻量后台托盘守护进程（`--tray` / `--daemon`）。
//!
//! 完全不初始化 Slint / winit / OpenGL 上下文，将常驻内存压在 20 MB 以内（Linux 实测 < 10 MB）。
//! 点击托盘或再次启动应用时按需拉起 `display-rig --gui` 子进程，关闭窗口即完整回收全部图形内存。

use std::process::{Child, Command as ProcessCommand};
use std::sync::{Arc, Mutex};

use crate::app::{AppService, Command, Event};
use crate::core::preset::Preset;

#[derive(Clone, Default)]
struct SharedDaemonState {
    presets: Arc<Mutex<Vec<Preset>>>,
    gui_child: Arc<Mutex<Option<Child>>>,
}

impl SharedDaemonState {
    fn open_gui(&self) {
        let mut guard = self.gui_child.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(child) = guard.as_mut() {
            match child.try_wait() {
                Ok(None) => return, // GUI 已在运行
                _ => {
                    *guard = None;
                }
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Ok(child) = ProcessCommand::new(exe).arg("--gui").spawn() {
                *guard = Some(child);
            }
        }
    }
}

pub fn run() {
    if !crate::platform::try_single_instance() {
        crate::platform::notify_existing_instance();
        return;
    }

    let service = AppService::spawn();
    let state = SharedDaemonState::default();

    // 监听单实例 IPC：SHOW 拉起按需 GUI，RELOAD 刷新后台配置与预设，QUIT 退出。
    {
        let state = state.clone();
        let service = service.clone();
        crate::platform::spawn_ipc_listener(move |signal| match signal {
            "RELOAD" => service.send(Command::Refresh),
            "QUIT" => {
                service.send(Command::Quit);
                crate::platform::cleanup_ipc();
                std::process::exit(0);
            }
            _ => state.open_gui(),
        });
    }

    // 后台排空 AppService 事件并同步预设列表供托盘动态菜单使用。
    {
        let service = service.clone();
        let presets_slot = state.presets.clone();
        std::thread::spawn(move || loop {
            match service.recv_timeout(std::time::Duration::from_secs(2)) {
                Some(Event::Presets(list)) => {
                    if let Ok(mut guard) = presets_slot.lock() {
                        *guard = list;
                    }
                }
                Some(_) => {}
                None => {}
            }
        });
    }

    #[cfg(target_os = "linux")]
    run_linux_tray(service, state);

    #[cfg(not(target_os = "linux"))]
    run_headless_loop(service);
}

#[cfg(target_os = "linux")]
fn run_linux_tray(service: AppService, state: SharedDaemonState) {
    use crate::core::model::Rotation;
    use ksni::blocking::TrayMethods;
    use ksni::menu::{StandardItem, SubMenu};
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
            ToolTip {
                title: "Display Rig".to_string(),
                description: "触控绑定与屏幕旋转管理".to_string(),
                ..Default::default()
            }
        }

        fn activate(&mut self, _x: i32, _y: i32) {
            self.state.open_gui();
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            let presets: Vec<String> = self
                .state
                .presets
                .lock()
                .map(|list| list.iter().map(|p| p.name.clone()).collect())
                .unwrap_or_default();

            let mut items: Vec<MenuItem<Self>> = vec![
                StandardItem {
                    label: "打开主界面".to_string(),
                    activate: Box::new(|this: &mut Self| this.state.open_gui()),
                    ..Default::default()
                }
                .into(),
                StandardItem {
                    label: "立即修复触控绑定".to_string(),
                    activate: Box::new(|this: &mut Self| this.service.send(Command::Repair)),
                    ..Default::default()
                }
                .into(),
                MenuItem::Separator,
                SubMenu {
                    label: "快速旋转主屏".to_string(),
                    submenu: vec![
                        StandardItem {
                            label: "0° (正常)".to_string(),
                            activate: Box::new(|this: &mut Self| {
                                this.service.send(Command::RotatePrimary(Rotation::R0));
                            }),
                            ..Default::default()
                        }
                        .into(),
                        StandardItem {
                            label: "90° (左转)".to_string(),
                            activate: Box::new(|this: &mut Self| {
                                this.service.send(Command::RotatePrimary(Rotation::R90));
                            }),
                            ..Default::default()
                        }
                        .into(),
                        StandardItem {
                            label: "180° (倒置)".to_string(),
                            activate: Box::new(|this: &mut Self| {
                                this.service.send(Command::RotatePrimary(Rotation::R180));
                            }),
                            ..Default::default()
                        }
                        .into(),
                        StandardItem {
                            label: "270° (右转)".to_string(),
                            activate: Box::new(|this: &mut Self| {
                                this.service.send(Command::RotatePrimary(Rotation::R270));
                            }),
                            ..Default::default()
                        }
                        .into(),
                    ],
                    ..Default::default()
                }
                .into(),
            ];

            if !presets.is_empty() {
                let preset_items: Vec<MenuItem<Self>> = presets
                    .into_iter()
                    .enumerate()
                    .map(|(index, name)| {
                        StandardItem {
                            label: name,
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
                        label: "应用预设".to_string(),
                        submenu: preset_items,
                        ..Default::default()
                    }
                    .into(),
                );
            }

            items.push(MenuItem::Separator);
            items.push(
                StandardItem {
                    label: "退出".to_string(),
                    activate: Box::new(|this: &mut Self| {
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
        state,
    };

    // 若桌面暂未就绪 StatusNotifierWatcher，不退出，继续保持无头守护循环。
    let _handle = tray.spawn().ok();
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
