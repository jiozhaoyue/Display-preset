//! 全局热键。
//!
//! Windows: 独立线程 + `RegisterHotKey` + 消息循环，受 `enabled` 原子开关实时门控。
//! Linux/macOS: 暂未实现。

use std::sync::atomic::AtomicBool;
#[cfg(target_os = "windows")]
use std::sync::atomic::Ordering;
use std::sync::Arc;

use crossbeam_channel::Sender;

use crate::app::Command;
#[cfg(target_os = "windows")]
use crate::core::model::Rotation;

#[cfg(target_os = "windows")]
pub fn spawn(commands: Sender<Command>, enabled: Arc<AtomicBool>) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, MOD_ALT, MOD_CONTROL};
    use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};

    std::thread::spawn(move || unsafe {
        const VK_R: u32 = 0x52;
        const VK_LEFT: u32 = 0x25;
        const VK_RIGHT: u32 = 0x27;
        const VK_1: u32 = 0x31;
        const VK_2: u32 = 0x32;
        const VK_F: u32 = 0x46;

        let modifiers = MOD_CONTROL | MOD_ALT;
        let hotkeys = [
            (1, VK_R),
            (2, VK_LEFT),
            (3, VK_RIGHT),
            (4, VK_1),
            (5, VK_2),
            (6, VK_F),
        ];

        for (id, virtual_key) in hotkeys {
            if RegisterHotKey(None, id, modifiers, virtual_key).is_err() {
                log::warn!("全局热键 {id} 注册失败(可能被其他程序占用)");
            }
        }

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            if message.message != WM_HOTKEY || !enabled.load(Ordering::Relaxed) {
                continue;
            }
            let command = match message.wParam.0 as i32 {
                1 => Some(Command::RotatePrimary(Rotation::R90)),
                2 => Some(Command::RotatePrimary(Rotation::R270)),
                3 => Some(Command::RotatePrimary(Rotation::R90)),
                4 => Some(Command::ApplyPreset(0)),
                5 => Some(Command::ApplyPreset(1)),
                6 => Some(Command::Repair),
                _ => None,
            };
            if let Some(command) = command {
                let _ = commands.send(command);
            }
        }
    });
}

#[cfg(not(target_os = "windows"))]
pub fn spawn(_commands: Sender<Command>, _enabled: Arc<AtomicBool>) {}
