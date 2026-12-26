//! Display Rig entry point.

#![allow(dead_code)]

use slint::ComponentHandle;

use crate::store::CloseAction;

mod app;
mod autostart;
mod cli;
mod core;
mod daemon;
mod hotkeys;
mod platform;
mod store;
mod ui;
mod watcher;

#[cfg(target_os = "linux")]
fn spawn_background_daemon() {
    if platform::is_daemon_running() {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe)
            .arg("--tray")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

fn parse_tab_index(name: &str) -> i32 {
    match name.to_ascii_lowercase().as_str() {
        "displays" | "display" | "0" => 0,
        "touch" | "1" => 1,
        "presets" | "preset" | "2" => 2,
        "settings" | "setting" | "3" => 3,
        "logs" | "log" | "4" => 4,
        _ => 0,
    }
}

fn run_gui(
    standalone_window: bool,
    start_hidden: bool,
    initial_tab: Option<i32>,
) -> Result<(), slint::PlatformError> {
    if !standalone_window && !platform::try_single_instance() {
        if !start_hidden {
            platform::notify_existing_instance();
        }
        return Ok(());
    }

    let service = app::AppService::spawn();
    let state = ui::new_state();

    let window = ui::create_main_window()?;
    if let Some(tab) = initial_tab {
        window.set_active_tab(tab);
    }
    ui::wire_callbacks(&window, &service, &state);
    let _event_timer = ui::start_event_pump(&window, &service, &state);
    let _confirm_timer = ui::start_confirm_countdown(&window, &service);

    if standalone_window {
        // 按需窗口模式（Linux）：根据设置决定关闭窗口是最小化到托盘还是完全退出。
        let close_state = state.clone();
        window.window().on_close_requested(move || {
            let cfg = close_state.borrow().config.clone();
            match cfg.close_action {
                CloseAction::MinimizeToTray => {
                    #[cfg(target_os = "linux")]
                    if cfg.tray_enabled {
                        spawn_background_daemon();
                    }
                    platform::notify_daemon_reload();
                }
                CloseAction::QuitApp => {
                    platform::notify_daemon_quit();
                }
            }
            slint::CloseRequestResponse::HideWindow
        });
    } else {
        // 传统单进程模式（Windows/macOS）：支持静默启动到托盘与自定义关闭行为。
        let weak = window.as_weak();
        let close_state = state.clone();
        window.window().on_close_requested(move || {
            let cfg = close_state.borrow().config.clone();
            if cfg.close_action == CloseAction::QuitApp || !cfg.tray_enabled {
                std::process::exit(0);
            }
            if let Some(window) = weak.upgrade() {
                let _ = window.hide();
            }
            slint::CloseRequestResponse::KeepWindowShown
        });

        let tray = ui::create_tray().ok();
        if let Some(tray) = &tray {
            ui::wire_tray(tray, &service, &window);
        }

        let weak = window.as_weak();
        platform::spawn_show_listener(move || {
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(window) = weak.upgrade() {
                    let _ = window.show();
                    window.window().request_redraw();
                }
            });
        });
    }

    service.send(app::Command::Refresh);

    let result = if start_hidden && !standalone_window {
        slint::run_event_loop_until_quit()
    } else {
        window.run()
    };

    if standalone_window {
        service.send(app::Command::Quit);
        platform::notify_daemon_reload();
    }
    result
}

fn main() -> Result<(), slint::PlatformError> {
    env_logger::init();

    let args: Vec<String> = std::env::args().collect();

    if args.len() == 2
        && matches!(
            args[1].as_str(),
            "--tray" | "--daemon" | "--start-minimized" | "--background"
        )
    {
        #[cfg(target_os = "linux")]
        {
            daemon::run();
            return Ok(());
        }
        #[cfg(not(target_os = "linux"))]
        {
            return run_gui(false, true, None);
        }
    }

    if args.len() >= 2 && args[1] == "--gui" {
        let mut initial_tab = None;
        if args.len() >= 4 && args[2] == "--tab" {
            initial_tab = Some(parse_tab_index(&args[3]));
        } else if let Some(val) = args.get(2).and_then(|a| a.strip_prefix("--tab=")) {
            initial_tab = Some(parse_tab_index(val));
        }
        return run_gui(true, false, initial_tab);
    }

    if args.len() > 1 {
        let json = args.iter().any(|argument| argument == "--json");
        match cli::run(&args) {
            Ok(()) => return Ok(()),
            Err(error) => {
                cli::report_error(&error, json);
                std::process::exit(error.exit_code());
            }
        }
    }

    // 无参数默认启动：Linux 按配置决定是否拉起 --tray 守护，并以按需模式打开主窗口。
    #[cfg(target_os = "linux")]
    {
        let cfg = crate::store::Store::new().load_config().unwrap_or_default();
        if cfg.tray_enabled {
            spawn_background_daemon();
        }
        run_gui(true, false, None)
    }

    #[cfg(not(target_os = "linux"))]
    {
        run_gui(false, false, None)
    }
}
