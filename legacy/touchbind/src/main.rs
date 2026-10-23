//! TouchBind — 触控绑定与屏幕方向管理(Rust 原生托盘应用,无任何 Web 技术)。

#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod app;
mod autostart;
mod cli;
mod identify;
mod logging;
mod platform;
mod repair;
mod state;
mod store;
mod tray;
mod ui_map;
mod watcher;

use std::sync::{Arc, Mutex};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    // CLI 分发(不创建托盘/窗口/单实例)
    if cli::is_cli_mode(&args) {
        let code = cli::run(&args);
        std::process::exit(code);
    }

    run_gui();
}

fn run_gui() {
    // 1) 日志与配置
    logging::init();
    let settings = store::load();
    let elevated = platform::create().is_elevated();

    // 2) 单实例 + 提权(仅 GUI 模式;R15/R18)
    #[cfg(target_os = "windows")]
    {
        if !platform::windows::try_single_instance() {
            // 已有实例在运行:先尝试唤醒其面板并静默退出
            if platform::windows::notify_show_panel() {
                return;
            }
            use windows::Win32::UI::WindowsAndMessaging::{
                MessageBoxW, MB_ICONINFORMATION, MB_SETFOREGROUND,
            };
            unsafe {
                MessageBoxW(
                    None,
                    windows::core::w!("TouchBind 已在运行,但无法定位其托盘图标。\n\n\
                        若任务栏右下角没有图标:它可能被 Win11 收进溢出区——点击任务栏上的 ^ 查找,可拖出固定;\n\
                        或在 任务栏设置 → 其他系统托盘图标 中打开 TouchBind。\n\
                        也可结束现有进程后重新启动。"),
                    windows::core::w!("TouchBind"),
                    MB_ICONINFORMATION | MB_SETFOREGROUND,
                );
            }
            return;
        }
        let no_elevate = std::env::var("TOUCHBIND_NO_ELEVATE").as_deref() == Ok("1");
        if !elevated && !no_elevate {
            if platform::windows::relaunch_elevated() {
                return; // 提权重启成功,原进程退出
            }
            logging::warn("自动提权被取消,以普通权限继续(绑定/修复功能将受限)");
        }
    }

    // 3) 共享状态
    let state: state::SharedState = Arc::new(Mutex::new(state::UiState {
        settings: settings.clone(),
        elevated,
        ..Default::default()
    }));

    // 4) 命令通道 + 托盘 + watcher
    let (cmd_tx, cmd_rx) = std::sync::mpsc::channel::<state::Command>();
    let (tray_tx, tray_rx) = std::sync::mpsc::channel::<state::TrayCommand>();
    tray::spawn_tray(state.clone(), cmd_tx.clone(), tray_rx);
    // 非 Windows 上是无操作存根,保持调用点平台无关
    watcher::spawn(cmd_tx.clone());
    // 第二实例唤起面板的信号监听(非 Windows 无单实例,不适用)
    #[cfg(target_os = "windows")]
    platform::windows::spawn_show_panel_listener(cmd_tx.clone());

    // 5) GUI(窗口关闭=隐藏到托盘)
    let icon = tray::egui_icon();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("TouchBind — 触控绑定与屏幕方向")
            .with_inner_size([1080.0, 780.0])
            .with_min_inner_size([900.0, 560.0])
            .with_icon(icon),
        ..Default::default()
    };

    let state_for_app = state.clone();
    let cmd_tx_for_app = cmd_tx.clone();
    let start_hidden = settings.start_hidden;
    let run_result = eframe::run_native(
        "TouchBind",
        options,
        Box::new(move |cc| {
            let platform = Arc::from(platform::create());
            state::spawn_worker(
                state_for_app.clone(),
                platform,
                cc.egui_ctx.clone(),
                tray_tx.clone(),
                cmd_rx,
            );
            Ok(Box::new(app::TouchBindApp::new(
                cc,
                state_for_app.clone(),
                cmd_tx_for_app.clone(),
                start_hidden,
            )))
        }),
    );
    if let Err(e) = run_result {
        logging::error(&format!("GUI 退出异常: {e}"));
    }

    logging::info("TouchBind 已退出");
}
