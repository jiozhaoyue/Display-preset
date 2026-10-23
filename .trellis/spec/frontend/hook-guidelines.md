# Callbacks & Hooks

Slint 没有 React hooks；等价物是 **UI 回调 + Rust 侧状态助手**。

## 约定

- `.slint` 里的 `callback` 只负责把参数打包给 Rust，不写业务逻辑。
- Rust 的 `on_<callback>` 处理器做三件事：
  1. 从 `UiState` 查目标对象；
  2. `service.send(Command::...)`；
  3. 立即返回，不等待系统调用。
- 复杂逻辑放 `app.rs` worker；UI 侧不出现平台调用。
- 需要本地 UI 状态的（如预设名称输入）用 `in-out property`，不要复制到 Rust。
- 定时器：
  - 事件泵：100ms repeated。
  - 确认倒计时：1s repeated，仅在 `confirm-visible` 时递减。

## 禁止

- 在 UI 回调里 `std::process::Command` / `std::thread::sleep`。
- 在 `.slint` 里做文件 IO 或平台判断。
- 用全局可变单例传递 UI 状态。
