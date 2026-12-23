//! Display Rig entry point.

#![allow(dead_code)]

use slint::ComponentHandle;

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

fn run_gui(standalone_window: bool) -> Result<(), slint::PlatformError> {
    if !standalone_window && !platform::try_single_instance() {
        platform::notify_existing_instance();
        return Ok(());
    }

    let service = app::AppService::spawn();
    let state = ui::new_state();

    let window = ui::create_main_window()?;
    ui::wire_callbacks(&window, &service, &state);
    let _event_timer = ui::start_event_pump(&window, &service, &state);
    let _confirm_timer = ui::start_confirm_countdown(&window, &service);

    if standalone_window {
        // 按需窗口模式：关闭主窗口时直接退出 GUI 进程，100% 释放 Slint/GPU 内存，由后台 --tray 守护接管。
        window.window().on_close_requested(move || {
            platform::notify_daemon_reload();
            slint::CloseRequestResponse::HideWindow
        });
    } else {
        // 传统单进程模式（Windows/macOS 兜底）：关闭主窗口隐藏到托盘。
        let weak = window.as_weak();
        window.window().on_close_requested(move || {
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
    let result = window.run();
    if standalone_window {
        service.send(app::Command::Quit);
        platform::notify_daemon_reload();
    }
    result
}

fn main() -> Result<(), slint::PlatformError> {
    env_logger::init();

    let args: Vec<String> = std::env::args().collect();

    if args.len() == 2 && (args[1] == "--tray" || args[1] == "--daemon") {
        daemon::run();
        return Ok(());
    }

    if args.len() == 2 && args[1] == "--gui" {
        return run_gui(true);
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

    // 无参数默认启动：Linux 自动拉起超轻量 --tray 守护（<10MB RAM）并以按需模式打开主窗口。
    #[cfg(target_os = "linux")]
    {
        spawn_background_daemon();
        run_gui(true)
    }

    #[cfg(not(target_os = "linux"))]
    {
        run_gui(false)
    }
}
