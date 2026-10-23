# Error Handling

## 统一错误类型

所有后端返回 `core::error::Result<T>`（`CoreError`）：

| 变体 | 退出码 | 场景 |
|---|---|---|
| `Invalid` | 2 | 参数/模式/JSON 非法 |
| `Unsupported` | 3 | 平台或桌面不支持 |
| `NotFound` | 4 | 显示器/触控/预设不存在 |
| `PermissionDenied` | 5 | 需要管理员/权限 |
| `Platform` | 6 | 外部命令/FFI 失败 |
| `Timeout` | 7 | 命令超时或已回滚 |
| `Rollback` | 6 | 回滚本身失败 |

## 规则

- 平台写失败 → `CoreError::Platform`，附带命令与 stderr。
- 命令不存在 → `Unsupported`，不要伪装成 `Platform`。
- 权限不足 → `PermissionDenied`，文案说明如何提权。
- 不支持的平台 → `Unsupported`，UI 禁用对应控件。
- 禁止 `unwrap()` 处理 FFI/命令输出；测试除外。
- 显示模式/布局变更必须走 `core::plan::execute`，失败或用户 15 秒未确认 → 回滚。
- 自动修复只在 `Mismatch` / `Unbound` 时动作；`BoundOk` 与 `PendingVerify` 不得重放。
