# Implement — TouchBind v0.2 执行计划

必读:`prd.md`、`design.md`(本任务),以及上一阶段沉淀 `../archive/2026-09/09-12-touchbind-tray-app/research/windows-touch-mapping.md`(FFI 依据,含 \\?\ 勘误)。

环境:仓库根 `<workspace>/touchbind/`(git 已由 cargo init 建立);Windows + gnu 工具链 + windres 可用;gh 已登录 jiozhaoyue;真机只读/可逆旋转纪律不变(禁删改注册表、禁向导)。

## 步骤(每步 `cargo build` 绿再继续)
1. `platform/common.rs` + `platform/mock.rs` 抽取;repair.rs/state.rs/platform/windows.rs 改用 common 纯函数;删 state.rs 里的旧 paths_equal(改为 re-export 兼容)。
2. store.rs 重构:删 legacy(probe_legacy/import_legacy_file/旧单测);Settings+profiles;save 轮换 .bak;export_to/import_from;纯函数化(load(path)/save(path) 注入)。
3. cli.rs:`--export/--import/--profile/--json`;usage 更新。
4. state.rs worker:ExportConfig/ImportConfig/SaveProfile/ApplyProfile/DeleteProfile 命令与热生效路径;tray.rs 场景子菜单;app.rs 设置区改造成(场景行+导入导出按钮)。
5. 测试补齐(≥20,见 design 清单);`cargo test` 全绿。
6. `cargo fmt` + `cargo clippy --all-targets -- -D warnings` 清零(源码层面;CI 侧另跑)。
7. build.rs(winresource 嵌 ico,容忍失败)+ tools/gen_icon.py 增加 .ico 输出 + 生成 assets/touchbind.ico;确认 `cargo build --release` 仍绿且 exe 有图标(可选验证)。
8. LICENSE(MIT/jiozhaoyue)、README.md 面向公众重写(含 docs/screenshot.png 引用、下载/构建/CLI/平台矩阵/FAQ)、packaging/(touchbind.iss、appimage.sh+desktop、make-app.sh)、.github/workflows/{ci,release}.yml。
9. 全量:`cargo build --release && cargo test --release && clippy && fmt --check`;`--list`/`--check` 实机;`--export /tmp/x.json && 删config && --import` 回环(注意:导出前后用同一路径;导入后 `--check` 正常);可逆旋转;GUI 短启动+taskkill。
10. 报告:改动文件、测试数量、验证输出节选。

## 注意
- 不要动 `.zcode/`(会话基础设施,后续清理,勿写入 .gitignore 之外的地方——.gitignore 里要加 `.zcode/`)。
- Cargo.toml 版本保持 0.1.0(首公开发)。
- workflows 语法要自检(本地无 actionlint,靠仔细 + 首跑迭代)。
