//! 日志:内存环形缓冲(GUI 显示)+ 文件日志。

use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use chrono::Local;

pub const MAX_GUI_LINES: usize = 400;
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone)]
pub struct LogLine {
    pub time: String,
    pub level: char, // I/W/E
    pub text: String,
}

impl LogLine {
    pub fn rendered(&self) -> String {
        format!("{} [{}] {}", self.time, self.level, self.text)
    }
}

struct LogState {
    ring: VecDeque<LogLine>,
    file: Option<File>,
    path: PathBuf,
    written: u64,
}

static LOG: OnceLock<Mutex<LogState>> = OnceLock::new();

fn state_path() -> PathBuf {
    crate::store::config_dir().join("touchbind.log")
}

/// 初始化文件日志,返回日志文件路径。
pub fn init() -> PathBuf {
    let path = state_path();
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .ok();
    let written = file
        .as_ref()
        .and_then(|f| f.metadata().ok())
        .map(|m| m.len())
        .unwrap_or(0);
    let st = LogState {
        ring: VecDeque::new(),
        file,
        path: path.clone(),
        written,
    };
    let _ = LOG.set(Mutex::new(st));
    log('I', &format!("日志文件: {}", path.display()));
    path
}

pub fn log(level: char, text: &str) {
    let line = LogLine {
        time: Local::now().format("%H:%M:%S%.3f").to_string(),
        level,
        text: text.to_string(),
    };
    if let Some(mutex) = LOG.get() {
        if let Ok(mut st) = mutex.lock() {
            if st.ring.len() >= MAX_GUI_LINES {
                st.ring.pop_front();
            }
            st.ring.push_back(line.clone());
            if let Some(_f) = st.file.as_mut() {
                if st.written > MAX_FILE_BYTES {
                    // 超限后截断重写
                    st.file = OpenOptions::new()
                        .create(true)
                        .write(true)
                        .truncate(true)
                        .open(&st.path)
                        .ok();
                    st.written = 0;
                }
                if let Some(f) = st.file.as_mut() {
                    let _ = writeln!(f, "{} [{}] {}", line.time, line.level, line.text);
                    st.written += line.text.len() as u64 + 20;
                }
            }
        }
    }
}

pub fn info(text: &str) {
    log('I', text);
}
pub fn warn(text: &str) {
    log('W', text);
}
pub fn error(text: &str) {
    log('E', text);
}

/// 取出环形缓冲快照(供 GUI 显示)。
pub fn snapshot() -> Vec<LogLine> {
    if let Some(mutex) = LOG.get() {
        if let Ok(st) = mutex.lock() {
            return st.ring.iter().cloned().collect();
        }
    }
    Vec::new()
}
