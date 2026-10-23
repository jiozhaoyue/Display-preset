<!-- TRELLIS:START -->
# Trellis Instructions

These instructions are for AI assistants working in this project.

This project is managed by Trellis. The working knowledge you need lives under `.trellis/`:

- `.trellis/workflow.md` — development phases, when to create tasks, skill routing
- `.trellis/spec/` — package- and layer-scoped coding guidelines (read before writing code in a given layer)
- `.trellis/workspace/` — per-developer journals and session traces
- `.trellis/tasks/` — active and archived tasks (PRDs, research, jsonl context)

If a Trellis command is available on your platform (e.g. `/trellis:finish-work`, `/trellis:continue`), prefer it over manual steps. Not every platform exposes every command.

If you're using Codex or another agent-capable tool, additional project-scoped helpers may live in:
- `.agents/skills/` — reusable Trellis skills
- `.codex/agents/` — optional custom subagents

Managed by Trellis. Edits outside this block are preserved; edits inside may be overwritten by a future `trellis update`.

<!-- TRELLIS:END -->

# Itm tv 工作区(给 AI 助手的工程说明)

## 结构

- **`touchbind/`** — 主项目,独立 git 仓库(remote: `github.com/jiozhaoyue/touchbind`,分支 `main`)。
  Rust 原生托盘应用(eframe/egui 0.36 + muda 托盘,无 Web 技术),Windows 为主、Linux/macOS 尽力。
  **工作区根目录不是 git 仓库**,只有 `touchbind/` 内可以提交。
- `TouchBind-TV.ps1` / `TouchTV-Binding.json` — 历史原型,已废弃,不要引用。
- `.trellis/spec/desktop/` — **改代码前必读**:`display-apis.md`(Windows 显示 FFI 契约)、
  `app-contracts.md`(配置兼容/命令闭环/热键线程契约)。

## 构建与验证(touchbind/ 内执行)

```bash
cargo build --release          # 产物 target/release/touchbind.exe
cargo test                     # 全量单测(含 #[ignore] 实机测试:cargo test -- --ignored)
cargo clippy --all-targets -- -D warnings
cargo fmt --all -- --check
```

实机只读冒烟(不弹 UAC,安全):`target/debug/touchbind.exe --list`、`--list --json`、`--check`、`--modes <屏>`。

## 硬性禁忌与坑

- **禁止无参数运行 `touchbind.exe`/GUI**:会自动弹 UAC 提权重启。代理只允许 CLI 模式。
  CLI 新 flag 必须同时登记进 `cli.rs` 的 `is_cli_mode()`,否则会误落 GUI 分支。
- Windows FFI 只进 `src/platform/windows.rs`;平台差异走 `Platform` trait(default = 不支持),
  纯逻辑下沉 `platform/common.rs`,测试用 `platform/mock.rs`。
- `set_mode` 不得丢旋转/位置:在 `current_devmode()` 上只改 DM_PELS*/DM_DISPLAYFREQUENCY。
- 缩放走未公开 CCD 调用(GET_DPI_SCALE=-3 / SET_DPI_SCALE=-4,手写 repr(C) 包),勿用公开的
  DISPLAYCONFIG_SCALING(那是 GPU 缩放);DPI 读取勿直接用 GetDpiForMonitor(非 DPI-aware 进程被虚拟化成 96)。
- 全部 UI/日志/CLI 人读输出的显示器主标识 = **友好名**(自定义名 > EDID 名 > "显示器 N"),
  `\\.\DISPLAYx` 只作次要信息;`--json` 保留 `gdi_name` 并含 `friendly_name`。
- 新增 `Settings` 字段:`#[serde(default)]` + `normalize()` 兜底,保证旧 config.json 零迁移;导出版本保持 1。
- 新增 `Command` 变体必须四处闭环:枚举 + `worker.dispatch` + 至少一个入口(app/tray/cli/watcher) +
  托盘菜单 id 编码(`tray.rs` ↔ `command_from_menu_id`)同步。
- 代码风格:中文文档注释,注释密度对齐现有文件;不加不必要依赖。

