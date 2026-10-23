# UI Directory Structure

```
ui/main.slint     主窗口、页签、显示器/触控/预设/设置/日志、确认覆盖层、
                  LayoutCanvas、SystemTrayIcon
src/ui/mod.rs     slint::include_modules!()、UiState、行模型构建、
                  事件应用、回调接线、事件泵、倒计时
```

## 规则

- 为保持「少代码」，UI 组件集中在 `ui/main.slint`，不拆成大量小文件。
- 新增页签 → 在 `main.slint` 的 `TabWidget` 内加 `Tab { title: ... }`。
- 新增跨线程状态 → `src/ui/mod.rs` 的 `UiState` + `Event`，不要直接读平台。
- 托盘组件 `Tray` 与主窗口在同一 `.slint` 文件；两者不共享 global，回调在 Rust 接线。
