# App Contracts — 配置 / 命令 / 热键 契约(touchbind)

> 来源:09-12-monitor-suite 任务。适用层:store.rs / state.rs / watcher.rs / cli.rs。

## Scenario 1:Settings 向后兼容(serde)

### 1. Scope / Trigger
- Trigger:每次给 `Settings` 加字段都属配置契约变更。

### 2. Signatures / Contracts
```rust
// store.rs — 所有新字段必须 #[serde(default)](struct 级已标注),枚举 serde rename_all = "snake_case"
pub display_names: BTreeMap<String, String>, // key = DisplayInfo::name_key():edid_name 非空用 EDID,否则完整接口路径
pub hotkeys: Vec<HotkeyBinding>,             // HotkeyAction snake_case("rotate_touch90"/"toggle_always_on_top"…)
pub always_on_top: bool,
```
- 兼容规则:旧 config.json / 旧导出文件(touchbind-export-v1)**零迁移**可读;`normalize()` 负责
  hotkeys 空表 → `default_hotkeys()`;**导出 version 保持 1**,新字段靠 serde default 被旧版忽略。
- 已声明废弃的字段(如 `hotkey_enabled`)保留在 struct 里不再读取,删除会造成旧配置反序列化失败吗?
  ——不会(serde default),但为导出/导入往返保真仍保留。

### 3. Tests Required
- `legacy_config_without_new_fields_loads`(旧 JSON 无新字段)
- `default_hotkeys_match_prd_table`(逐项 VK/修饰键)
- serde 往返 + 未知动作名拒绝。

## Scenario 2:全局热键(watcher)

### 1. Scope / Trigger
- Trigger:多热键动态注册 = 跨线程消息契约。

### 2. Signatures / Contracts
```rust
pub fn set_hotkeys(Vec<HotkeyBinding>); // 任意线程调用:暂存表 + PostMessageW(hwnd, WM_APP+1)
// wndproc 收 reload:UnregisterHotKey(id 1..=32) 全清 → 按表重注册,id = index+1;
// 单条 RegisterHotKey 失败 → logging::warn 后继续;WM_HOTKEY → action_for_id(当前表) → Command
```
- 线程安全:表存 `Mutex<Vec<_>>`,hwnd 存 `OnceLock<isize>`;窗口未建时表先暂存,建窗后无条件
  `reload_hotkeys()` 兜底启动竞态。
- VK 约定:字母/数字 = 大写 ASCII;方向键 0x25-0x28;F1=0x70 起;修饰键 ctrl/alt/shift/win → MOD_*。
- 已知边界(验收记录,不修):换表与重注册间到达的 WM_HOTKEY 按新表解释旧 id,毫秒级窗口。
- 默认表不得占用 Win+Ctrl+T 等 PowerToys 默认组合(TouchBind 提权后 PowerToys 反正无法操作其窗口,UIPI)。

### 3. Tests Required
- `modifier_flags`/`vk_from_label`/`label_from_vk` 纯函数往返;`command_for_action` 全动作映射。

## Scenario 3:命令通道与 UI 状态

### 1. Scope / Trigger
- Trigger:GUI/托盘/CLI/热键四个入口共用 Command 枚举,新增命令必须三处闭环。

### 2. Signatures / Contracts
- 新 Command 三处闭环:state.rs 枚举 + worker.dispatch 落地 + 至少一个入口构造(app/tray/cli/watcher);
  托盘菜单项走 `command_from_menu_id` 字符串编码(`top|1` 等),新增 id 必须同步两处并加解析测试。
- 黑屏保护:`SetMode` → `UiState.pending_confirm{gdi, previous, until: Instant + 15s}`,
  worker 循环 `check_pending_confirm()` 超时自动 RevertMode(时钟源必须 `Instant` 单调);
  `ConfirmMode` 清除,`RevertMode` 回退后清除。
- 显示器标识:**任何新输出/GUI 主标识必须用友好名**(custom > EDID > "显示器 N",`friendly_display_name`);
  `\\.\DISPLAYx` 只作次要信息;`--json` 保留 `gdi_name` 并新增 `friendly_name`(serde flatten 包装)。

### 3. Wrong vs Correct
**Wrong**:CLI 新 flag 忘记加入 `is_cli_mode()` → 落 GUI 分支,无参/解析失败时弹 UAC。
**Correct**:每个新 flag 同时登记进 `is_cli_mode`(有专门测试钉住)。

## Scenario 4:能力矩阵与自动修复门控(Display Rig)

### 1. Scope / Trigger
- Trigger:落地平台运行时功能(热键、自启、触控修复)后,或新增/替换平台后端。

### 2. Signatures / Contracts
- `Platform::capabilities()` 必须与真实可执行能力一致:功能落地当次就更新能力位,
  不得保留"等后续里程碑再开"的占位 `Unsupported`。UI 能力摘要与 `--capabilities --json` 共用此矩阵。
- 自动修复有两个入口:`Command::Repair`(手动:热键/CLI)不受配置门控;
  `Command::RepairAuto`(watcher 的拓扑/触控变化触发)必须检查 `config.auto_repair`,
  关闭时不得发生任何绑定写操作。
- 两条入口最终都走 `touch::plan_repairs`;`PendingVerify` 与已正确绑定的状态不得触发设备重启。

### 3. Tests Required
- 平台能力位断言(如 `capabilities_match_implemented_runtime_features`);
- `plan_repairs` 的修复/跳过分支;关闭自动修复时 watcher 事件不产生写操作。
