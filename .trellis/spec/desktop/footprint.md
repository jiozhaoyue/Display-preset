# Footprint 契约:体积与内存预算(R15)

> 沉淀自 multiplatform-rewrite M12 轻量化里程碑。改动构建配置或依赖前必读;
> 实测数据与内存测量流程见 `docs/footprint.md`。

## 预算(PRD R15,十进制 MB 口径)

| 产物 | 预算 |
|---|---|
| Windows x64 release exe | ≤ 10 MB |
| Linux x86_64 AppImage | ≤ 8 MB |
| 空闲内存(主窗口 + 托盘,Windows 工作集) | ≤ 40 MB |

**规则**:实测未达标必须如实报告,不得静默放宽预算或引入清单外手段(如换 UI 框架)。
基线与实测记录统一记在 `docs/footprint.md`,不在其他文件重复维护数字。

## Release Profile 契约(Cargo.toml)

```toml
[profile.release]
opt-level = "z"     # 体积优先;A/B 实测 z 比 s 小约 0.8 MB
lto = "fat"
codegen-units = 1
panic = "abort"     # 前提:全代码不得依赖 catch_unwind / #[should_panic] 的 unwind 行为
strip = "symbols"
```

- `panic = "abort"` 只作用于 release;dev/test 不受影响。
- **新增代码禁止引入 `catch_unwind`**;review 时作为检查项。
- 回滚方案:单独 revert profile 块,不影响功能提交。

## 依赖特性契约

### Slint(1.18.x,`default-features = false` + 显式清单)

```toml
slint = { version = "1.18", default-features = false, features = [
    "std", "backend-winit", "renderer-femtovg", "accessibility",
    "system-tray", "compat-1-18",
] }
```

| 特性 | 为什么必须显式保留 |
|---|---|
| `backend-winit` | 内部展开为 x11 + wayland 两个后端;裁掉会丢 Linux 会话支持 |
| `renderer-femtovg` | 桌面默认 GPU 渲染路径;**A/B 实测比 `renderer-software` 更小**(两平台均 -90~113 KB),不要凭直觉换软件渲染 |
| `accessibility` | 无障碍能力,**不得裁剪** |
| `system-tray` | `ui/main.slint` 导出 `SystemTrayIcon`,Slint 用该特性门控此元素;缺了编译失败 |
| `compat-1-18` | Slint 1.18 强制前向兼容开关(空特性,不拉依赖);缺了直接编译失败 |

### rfd(文件对话框)

```toml
rfd = { version = "0.17", default-features = false, features = ["xdg-portal"] }
```

> **Warning**:rfd 0.17 的 default **本就不含 GTK3**(gtk3 是可选特性)。
> 此裁剪的实际收益是去掉 rfd 自带的 Wayland 客户端栈,对话框统一走 xdg-desktop-portal。
> 描述收益时不要写成"避开 GTK3"。

## Wrong vs Correct

**Wrong**(按默认特性引入,凭感觉裁剪):

```toml
slint = "1.18"                      # default 会引入 renderer-software 回退与 testing 后端
rfd = "0.17"                        # default 带 rfd 自带 Wayland 客户端栈
```

**Correct**(显式特性 + 与 footprint.md 记录一致):

```toml
slint = { version = "1.18", default-features = false, features = [
    "std", "backend-winit", "renderer-femtovg", "accessibility",
    "system-tray", "compat-1-18",
] }
rfd = { version = "0.17", default-features = false, features = ["xdg-portal"] }
```

## 验证命令(改动构建/依赖后必跑)

```bash
cargo build --release && ls -l target/release/display-rig.exe   # ≤ 10 MB
cargo tree | grep -iE "webview|wry|tauri|electron|webkit|gtk"   # 必须无输出
cargo fmt --all -- --check && cargo clippy --all-targets -- -D warnings && cargo test --all
```

## Common Mistake:凭直觉切换渲染器

**Symptom**:为省体积把 `renderer-femtovg` 换成 `renderer-software`。

**Cause**:假设 CPU 渲染依赖少必然更小。

**Fix**:M12 A/B 实测相反——software 在两平台都更大(Windows +90 KB / Linux +113 KB);
保持 femtovg,体积问题先从 profile 与依赖特性找空间。

**Prevention**:任何渲染器/profile 变更先做同条件 A/B,数字记入 `docs/footprint.md`。
