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

    let window = ui::create_main_window()?;
    // 后台监听"唤起面板"信号;回调在 Slint 事件循环线程上执行,避免跨线程操作窗口。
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
    window.run()
}
