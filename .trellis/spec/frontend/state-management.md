# State Management

## 三层

1. **worker（`src/app.rs`）**：拥有 `Arc<dyn Platform>`、配置、预设、期望触控映射。
   所有系统调用在这里执行。
2. **通道**：`Command`（UI → worker）/ `Event`（worker → UI）。
3. **UI 状态（`src/ui/mod.rs`）**：`Rc<RefCell<UiState>>`，只在 UI 线程访问。

## 事件泵

- `start_event_pump` 每 100ms `try_recv`，把 `Event` 应用到 Slint 模型。
- `Displays` → 重建显示器行 + 触控行（触控下拉依赖显示器）。
- `Capabilities` → 重建能力摘要与控件可用性。
- `Log/Error` → 追加日志，最多 200 条。

## 确认流程

- worker 应用变更后发 `ConfirmRequest { seconds: 15 }`。
- UI 显示覆盖层并倒计时；用户选择或超时 → `AppService::confirm`。
- worker 的 `execute` 在 15 秒内等待；未确认 → 回滚。
- 不要用 UI 本地状态替代 worker 的 snapshot/rollback。

## 禁止

- UI 线程持有 `Box<dyn Platform>`。
- 在多个线程共享 `MainWindow`（用 `Weak`/`invoke_from_event_loop`）。
