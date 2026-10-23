# Quality Guidelines

## 必跑

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all
```

Linux 侧在 WSL 跑同一组命令（`CARGO_TARGET_DIR` 放 WSL 文件系统以避免 `/mnt/d` 慢 IO）。

## 测试要求

- 纯解析器必须有 fixture 单测（xrandr、kscreen-doctor、busctl JSON、swaymsg、hyprctl）。
- 显示/触控写操作只用 `MockPlatform`；单测不得改真实硬件。
- 每个平台后端至少一份真机冒烟记录，写入 `docs/acceptance.md`。
- CLI 退出码用集成测试覆盖（`tests/cli_errors.rs`）。

## Review 门

- 写操作是否走 `ApplyPlan`；失败是否回滚。
- 是否有阻塞 UI 线程的系统调用。
- 不支持的平台是否返回 `Unsupported` 而非空表/假成功。
- 是否误把触摸板/虚拟设备当成触控屏。
- 是否在 `core/` 里引入了平台 `cfg`。

## 真机矩阵

Windows 11、Ubuntu GNOME Wayland、Fedora KDE Wayland、Arch Sway、Arch Hyprland。
未覆盖项写入 `docs/known-limitations.md`。
