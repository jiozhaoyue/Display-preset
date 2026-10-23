# Frontend Spec Index

> Display Rig 的 UI 是 **Slint**（声明式，原生渲染），不是 Web 前端。
> 没有 React/Vue、没有 HTML/CSS/JS、没有 WebView。

| 文件 | 内容 |
|---|---|
| [directory-structure.md](directory-structure.md) | `.slint` 与 Rust 桥接的位置 |
| [component-guidelines.md](component-guidelines.md) | 标准控件优先、内联组件、布局画布 |
| [hook-guidelines.md](hook-guidelines.md) | Slint 回调 + `UiState` 的等价约定 |
| [state-management.md](state-management.md) | `UiState`、`Command`/`Event`、事件泵 |
| [type-safety.md](type-safety.md) | Slint struct ↔ Rust 生成类型 |
| [quality-guidelines.md](quality-guidelines.md) | UI 冒烟、能力降级、IME |

## 核心原则

1. **薄壳**：UI 只做展示与参数打包；系统调用全部在 worker。
2. **标准控件**：按钮/下拉/复选/输入/滚动/页签用 `std-widgets`；只允许布局画布自绘。
3. **能力驱动**：`Access` 决定控件可用性，不支持的项禁用并说明。
4. **不阻塞 UI 线程**：文件对话框除外（用户主动操作）。
