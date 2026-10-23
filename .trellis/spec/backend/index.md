# Backend Spec Index

> Display Rig 后端（Rust）的团队约定。所有 `trellis-implement` / `trellis-check`
> 子代理在改后端前必须先读本目录。

| 文件 | 内容 |
|---|---|
| [directory-structure.md](directory-structure.md) | 模块边界与文件放置 |
| [error-handling.md](error-handling.md) | `CoreError`、退出码、回滚 |
| [logging-guidelines.md](logging-guidelines.md) | 日志级别与用户可见文案 |
| [database-guidelines.md](database-guidelines.md) | 无数据库；JSON 持久化与 schema |
| [quality-guidelines.md](quality-guidelines.md) | fmt/clippy/test/真机矩阵 |

## 核心原则

1. **平台差异只存在于 `src/platform/`**；`core/` 不得出现 `cfg(target_os)`。
2. **写操作必须可回滚**：显示模式/布局走 `core::plan::execute`。
3. **能力必须如实报告**：不支持的平台返回 `CoreError::Unsupported`，不返回假成功。
4. **命令调用必须有超时**：统一用 `platform::run_command`。
5. **单测不碰真实硬件**：平台解析器用 fixture；写操作只做 mock。
