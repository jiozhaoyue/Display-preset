<!-- TRELLIS:START -->
# mini-trellis

This project uses mini-trellis as a memory layer. Working knowledge lives under `.trellis/`:

- `.trellis/spec/` — durable contracts (short markdown; read `index.md` first)
- `.trellis/research/` — topic inbox (`<topic>.md`; `README.md` is not a topic)
- `.trellis/workspace/` — per-developer journals

Record a session with `/mini-trellis:remember` (Claude/OpenCode), `/mini-trellis-remember` (Pi), or `$mini-trellis-remember` (Codex). When earlier decisions or relevant project rules are needed, use `mini-trellis mem recall "<topic or path>"`; expand evidence with `mini-trellis mem read "<ref>"`. No search is required for unrelated work. Promote lasting boundaries into spec with `mini-trellis-update-spec`.

Record only confirmed decisions, reusable research findings, or the session/compact handoff. Skip ordinary turns and unconfirmed guesses. New installs write notes without an automatic git commit; use `mini-trellis doctor` to check host wiring and `mini-trellis refresh --dry-run` before refreshing assets.

Keep confirmed rules short and faithful. Unconfirmed scope, exceptions, and implementation choices stay open or are labeled as inference, not added to the contract.

For a confirmed update, follow this short order: read the existing topic; edit that file; read it back and check the new rule, limits, and negations; run `python3 ./.trellis/scripts/add_session.py --title "..." --summary "..." --topic <actual-topic-path>`; read the journal and check its topic link. Journal-only success is not topic success; report partial writes accurately. New notes follow the requested or discussion language; updates preserve the document language.

When recall excerpts already answer the question with source and qualifiers, cite them and stop. Expand only missing context; do not repeat a lookup or fall back to dialogue-only `search` merely to reconfirm sufficient evidence.

mini-trellis does not create or drive tasks.

Managed by mini-trellis. Edits outside this block are preserved.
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
