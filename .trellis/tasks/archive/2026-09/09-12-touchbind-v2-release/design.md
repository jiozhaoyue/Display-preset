# Design — TouchBind v0.2(发布就绪)

在 v0.1 结构(见 archive/2026-09/09-12-touchbind-tray-app/design.md)上做增量。模块不变,新增/调整:

## 新增模块
- `src/platform/common.rs`(纯逻辑,无 FFI,跨平台可测):
  - `normalize_iface_path(&str) -> String`(`\\?\`/`\??\` 统一、小写)
  - `paths_equal(a,b)`(从 state.rs 移入,复用 normalize)
  - `edid_from_monitor_path(&str) -> Option<String>`(`\??\DISPLAY#LTN0001#5&...#{...}` → `LTN0001`)
  - `vidpid_from_hid_path(&str) -> Option<String>`(`...HID#VID_1D50&PID_8572#...` → `VID_1D50&PID_8572`)
  - `digimon_value_name(hid_path) -> String`(`20-` + 规范 `\\?\` 路径)与 `is_digimon_value_name`
  - `effective_landscape(native_landscape: bool, rot: u32) -> bool`(方向几何,供标注复用)
- `src/platform/mock.rs`:`MockPlatform`(内存 displays/touches/绑定表 + 可注入失败),实现 Platform;`#[cfg]` 无关,常驻编译(测试+未来 CLI dry-run 复用)。

## store.rs 重构(去 legacy + 导入导出)
- 删:`probe_legacy`、`import_legacy_file`、legacy 解析与单测。
- `Settings` 增加 `profiles: BTreeMap<String, Profile>`,`Profile { orientation_prefs, touch_prefs }`。
- 保存:`save()` 写 config.json 前,把旧文件轮换为 `config.json.bak`;`load()` 主文件损坏时尝试 .bak。
- 导出:`export_to(path, &Settings)` 写 `touchbind-export-v1.json`(`{"version":1,"app":"touchbind","exported_at":...,"settings":{...}}`)。
- 导入:`import_from(path) -> Result<Settings>`(校验 version==1 与 app 字段),调用方决定 merge/替换(整体替换 + 保留本机 profiles?→ **整体替换**,迁移语义明确)。
- 以上均为纯函数(路径入参),可单测(临时目录)。

## 导入导出的"热生效"
- Command::ExportConfig(Option<PathBuf>) / ImportConfig(PathBuf)。
- worker:导入成功 → 替换 settings → save() → `do_refresh()`(refresh 内的 auto_orientation 恢复 + auto_repair 即完成"应用")→ 日志+notice。

## 场景档案
- Command::SaveProfile(name) / ApplyProfile(name) / DeleteProfile(name)。
- SaveProfile:拷贝当前 settings.orientation_prefs + touch_prefs 进 profiles,save()。
- ApplyProfile:把 profile 内容拷回 settings 顶层字段 → save() → do_refresh()(同上热生效路径,复用)。
- 托盘:子菜单"场景"(每项 ApplyProfile;"保存当前为…"用 GUI);GUI 设置区上方新增场景行(下拉+保存/应用/删除)。

## CLI 增量
- `--export <file>` / `--import <file>` / `--profile <name>`(应用场景)/ `--json`(作用于 --list/--check;serde_json::to_string_pretty 现有结构体)。
- is_cli_mode 增加新参数;usage() 更新。

## GUI 增量
- 设置折叠区:场景管理行 + [导出配置][导入配置] 替换原"导入旧档案"。
- 触控行、显示器卡片不变。

## 打包与 CI(仓库根 = touchbind/)
```
touchbind/
  LICENSE (MIT, jiozhaoyue)
  README.md (重写:英文标题+中文正文、截图、下载徽章、平台矩阵、FAQ)
  build.rs (winresource 嵌 assets/touchbind.ico;任何失败只 log 不阻塞)
  tools/gen_icon.py (同时产出 assets/tray.png 与 assets/touchbind.ico)
  packaging/
    windows/touchbind.iss
    linux/appimage.sh + touchbind.desktop
    macos/make-app.sh
  .github/workflows/ci.yml
  .github/workflows/release.yml
```
- ci.yml:matrix os ∈ [windows-latest, ubuntu-22.04, macos-latest];steps: checkout → rust-toolchain stable + rustfmt/clippy components → Swatinem/rust-cache → (ubuntu: apt install libxkbcommon-dev libxkbcommon-x11-dev libgtk-3-dev libayatana-appindicator3-dev libdbus-1-dev) → fmt --check → clippy --all-targets -D warnings → build → test。
- release.yml:on push tag v*;build 三平台 release;windows: 7z 便携 zip + choco innosetup 编 iscc 出 setup.exe;ubuntu: 跑 appimage.sh 出 AppImage + tar.gz;macos: make-app.sh 出 .app → zip;softprops/action-gh-release 汇总上传。
- 图标:gen_icon.py 先跑一次生成 .ico 并提交二进制(CI 不依赖 Python)。

## 测试清单(≥20,全部纯逻辑)
common: paths_equal(\\?\ vs \??\ 大小写)、edid 解析、vidpid 解析、digimon 值名格式、effective_landscape。store: roundtrip、bak 回退、export/import 回环+版本拒绝、profiles save/apply/delete 语义(经 Settings 操作函数)。state: signature 稳定性、issues 4 场景、menu id 解析、方向标注(竖屏 0/90/180/270、横屏 0/270)。repair(MockPlatform): 换实例重写、正确守卫跳过(记录未调 restart)、错绑重写、离线告警。mock: 状态切换自洽。

## 顺序
1. common.rs+mock.rs 抽取(先改 repair/state 引用)→ 2. store 重构(去 legacy+bak+export/import+profiles)→ 3. CLI → 4. worker/GUI/托盘 → 5. 测试补齐 → 6. fmt/clippy 清零 → 7. build.rs+图标 → 8. packaging+workflows+LICENSE+README → 9. 全量验证。
