//! Linux 单实例锁与守护进程 IPC（基于标准库 Unix Domain Socket，零外部依赖）。

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

static LISTENER: Mutex<Option<UnixListener>> = Mutex::new(None);

pub fn socket_path() -> PathBuf {
    if let Ok(runtime) = std::env::var("XDG_RUNTIME_DIR") {
        if !runtime.is_empty() {
            return PathBuf::from(runtime).join("display-rig.sock");
        }
    }
    PathBuf::from("/tmp/display-rig.sock")
}

/// 尝试占用单实例套接字。已有存活实例则返回 false。
pub fn try_single_instance() -> bool {
    let path = socket_path();
    if path.exists() {
        if let Ok(mut stream) = UnixStream::connect(&path) {
            let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
            let _ = stream.write_all(b"PING");
            return false;
        }
        let _ = std::fs::remove_file(&path);
    }
    match UnixListener::bind(&path) {
        Ok(listener) => {
            if let Ok(mut guard) = LISTENER.lock() {
                *guard = Some(listener);
            }
            true
        }
        Err(_) => false,
    }
}

/// 向已运行的守护进程发送指令（如 "SHOW" / "RELOAD" / "QUIT"）。
pub fn send_signal(signal: &str) -> bool {
    let path = socket_path();
    let Ok(mut stream) = UnixStream::connect(&path) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    stream.write_all(signal.as_bytes()).is_ok()
}

pub fn notify_show() -> bool {
    send_signal("SHOW")
}

pub fn is_daemon_running() -> bool {
    if let Ok(mut stream) = UnixStream::connect(socket_path()) {
        let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
        let _ = stream.write_all(b"PING");
        return true;
    }
    false
}

/// 在后台线程监听 IPC 指令。
pub fn spawn_listener(on_signal: impl Fn(&str) + Send + 'static) {
    let listener = LISTENER.lock().ok().and_then(|mut guard| guard.take());
    let Some(listener) = listener else {
        return;
    };
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
            let mut buf = [0u8; 64];
            let n = stream.read(&mut buf).unwrap_or(0);
            let msg = String::from_utf8_lossy(&buf[..n]).trim().to_string();
            if msg.is_empty() || msg == "PING" {
                continue;
            }
            on_signal(&msg);
        }
    });
}

pub fn cleanup_socket() {
    let _ = std::fs::remove_file(socket_path());
}
