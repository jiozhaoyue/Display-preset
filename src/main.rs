//! Display Rig entry point.

#![allow(dead_code)] // M1 scaffolding; remove once all backends and UI are wired.

use slint::ComponentHandle;

mod app;
mod autostart;
mod cli;
mod core;
mod hotkeys;
mod platform;
mod store;
mod ui;
mod watcher;

fn main() -> Result<(), slint::PlatformError> {
    env_logger::init();

    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|arg| arg == "--version" || arg == "-V") {
        println!("{}", cli::version_line());
        return Ok(());
    }

    if args.iter().any(|arg| arg == "--capabilities") {
        match cli::capabilities_json() {
            Ok(json) => println!("{json}"),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(error.exit_code());
            }
        }
        return Ok(());
    }

    if args.iter().any(|arg| arg == "--list") {
        match cli::list_displays_json() {
            Ok(json) => println!("{json}"),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(error.exit_code());
            }
        }
        return Ok(());
    }

    if args.iter().any(|arg| arg == "--touch-list") {
        match cli::list_touch_json() {
            Ok(json) => println!("{json}"),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(error.exit_code());
            }
        }
        return Ok(());
    }

    // 单实例:已有实例则唤醒它的主窗口后退出。
    if !platform::try_single_instance() {
        platform::notify_existing_instance();
        return Ok(());
    }

    let service = app::AppService::spawn();
    let state = ui::new_state();

    let window = ui::create_main_window()?;
    ui::wire_callbacks(&window, &service, &state);
    let _event_timer = ui::start_event_pump(&window, &service, &state);
    let _confirm_timer = ui::start_confirm_countdown(&window, &service);

    // 关闭主窗口 = 隐藏到托盘,进程继续运行。
    let weak = window.as_weak();
    window.window().on_close_requested(move || {
        if let Some(window) = weak.upgrade() {
            let _ = window.hide();
        }
        slint::CloseRequestResponse::KeepWindowShown
    });

    // 托盘失败不影响主窗口(某些 Linux 桌面没有托盘宿主)。
    let tray = ui::create_tray().ok();
    if let Some(tray) = &tray {
        ui::wire_tray(tray, &service, &window);
    }

    // 第二实例唤醒本窗口;回调在 Slint 事件循环线程上执行。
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

    service.send(app::Command::Refresh);
    window.run()
}
