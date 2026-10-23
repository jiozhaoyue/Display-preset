# design.md — TouchBind v0.2 全面多显示器管理

架构不变:Platform trait(`src/platform/`) + worker 命令通道(`state.rs`) + egui GUI(`app.rs`) +
muda 托盘(`tray.rs`) + watcher 热键/设备监视线程(`watcher.rs`) + 配置(`store.rs`)。
所有新能力按此分层扩展,FFI 只进平台文件。

## 1. Platform trait 扩展(platform/mod.rs)

新增方法(全部带 default 实现 → `Err("当前平台不支持")`,Windows 覆盖,不破坏 mock/linux/macos):

```rust
/// 可用显示模式(分辨率+刷新率),按 (w,h,refresh) 去重升序
fn list_modes(&self, gdi: &str) -> Result<Vec<DisplayMode>>;
/// 设置分辨率/刷新率(rotation/位置不变)
fn set_mode(&self, gdi: &str, mode: &DisplayMode) -> Result<()>;
/// 应用显示器布局(相对坐标);空 Vec = 不动。返回实际应用结果
fn apply_layout(&self, positions: &[(String /*gdi*/, (i32, i32))]) -> Result<()>;
/// 设置主屏
fn set_primary(&self, gdi: &str) -> Result<()>;
/// 缩放:列出支持档位;None = 平台无法获取/修改(spike 结果)
fn list_scale_percent(&self, gdi: &str) -> Result<Option<Vec<u32>>>;
fn set_scale_percent(&self, gdi: &str, percent: u32) -> Result<()>;
```

`DisplayMode { w: i32, h: i32, refresh: u32 }` 放 `state.rs`(与 DisplayInfo 并列,Serialize)。

### Windows 实现要点(platform/windows.rs)
- `list_modes`:`EnumDisplaySettingsExW` 从 0 递增枚举直到 false,过滤 `(w,h,refresh)` 去重排序。
- `set_mode`:`current_devmode` 基础上置 `DM_PELSWIDTH|DM_PELSHEIGHT|DM_DISPLAYFREQUENCY`,
  `ChangeDisplaySettingsExW(CDS_UPDATEREGISTRY)`。注意保持现有 `dmDisplayOrientation`(旋转不丢)。
- `apply_layout`:批量 `ChangeDisplaySettingsExW`:每个显示器 devmode 改 `dmPosition` +
  `CDS_UPDATEREGISTRY | CDS_NORESET`,最后对 `NULL` 设备调一次(无 devmode)触发整体生效;
  失败回退 `SetDisplayConfig(SDC_USE_SUPPLIED_DISPLAY_CONFIG|SDC_APPLY|SDC_SAVE_TO_DATABASE)`
  改 sourceMode.position(参考 set_rotation_ccd 的路径遍历写法)。
- `set_primary`:主屏 = 位于 (0,0) 的显示器。策略:把目标屏移到 (0,0),其余显示器按原相对偏移
  平移(保持相对布局),复用 apply_layout;若系统拒绝,回退 CCD path 重排(SDC_ALLOW_PATH_ORDER_CHANGES)。
- 缩放 spike(见 §6):`list_scale_percent` 返回 `Some(vec)` 表示可写,`None` 表示只读。

### Linux(尽力)
- xrandr:`list_modes` 解析 `xrandr --output X` 的 mode 列表;`set_mode` = `--mode`/`--rate`;
  `apply_layout` = `--pos`;`set_primary` = `--primary`;缩放返回 None。

## 2. 配置模型(store.rs)

`Settings` 新增字段(serde default → 旧 config.json 无损兼容;导出格式 version 保持 1,
旧版 TouchBind 导入时忽略未知字段):

```rust
/// 显示器自定义名:key = edid_name(空则 iface_path 片段)
pub display_names: BTreeMap<String, String>,
/// 全局热键表
pub hotkeys: Vec<HotkeyBinding>,
/// 主窗口始终置顶
pub always_on_top: bool,
```

```rust
pub struct HotkeyBinding {
    pub action: HotkeyAction,   // serde 小写
    pub modifiers: Vec<String>, // "ctrl"|"alt"|"shift"|"win"
    pub vk: u32,                // Win32 虚拟键码(方向键/VK 字母)
    pub enabled: bool,
}
pub enum HotkeyAction { RotateTouch90, RotateTouchLeft, RotateTouchRight,
    RotateTouch0, RotateTouch180, ToggleAlwaysOnTop, Identify, Repair, CycleProfile }
```

- `default_hotkeys()` 常量表实现 PRD R3 默认组合(含现有 Ctrl+Alt+R)。
- `normalize()`:hotkeys 为空时填默认表(兼容 v0.1 配置)。
- 场景档案结构不变(仍快照 orientation_prefs + touch_prefs)。

## 3. 状态与命令(state.rs)

- `DisplayInfo` 增加 `friendly_name(st) -> String` 逻辑放在 `UiState::display_name`:
  自定义名 > edid_name > "显示器 N"(N = 按 pos 排序序号);新增 `UiState::short_label(d)`
  供托盘/浮层用。`\\.\DISPLAYx` 只作为 `gdi_name` 字段保留。
- 绑定状态统一模型:
```rust
pub enum BindStatus { BoundOk, PendingVerify, Mismatch, Unbound }
pub fn compute_bind_status(t: &TouchInfo, settings: &Settings) -> BindStatus;
// BoundOk: digimon_value 存在 且 current_display == digimon 解析目标
// PendingVerify: digimon_value 存在 但 current_display == None
// Mismatch: digimon_value 目标 ≠ current_display(含档案比对后的差异展示)
// Unbound: digimon_value == None
```
  与 archive 比对(档案目标 ≠ 实际)仍走现有 `compute_issues` 聚合提示,徽标以注册表/实际映射为准。
- 新 `Command`:`SetDisplayName{ key, name }`、`SetMode{ gdi, w, h, refresh }`、
  `ConfirmMode{ gdi }`/`RevertMode`、`ApplyLayout(Vec<(String,(i32,i32))>)`、`SetPrimary{ gdi }`、
  `SetScale{ gdi, percent }`、`SetAlwaysOnTop(bool)`、`ReloadHotkeys`、`SetHotkey{ index, binding }`、
  `CycleProfile`。
- `command_from_menu_id` 扩展 `top|1/0`(托盘置顶开关)。

## 4. 热键系统重构(watcher.rs)

- 现状:线程内隐藏窗口硬编码注册 1 个 Ctrl+Alt+R。重构:
  - 静态 `HWND` OnceLock + `set_hotkeys(Vec<HotkeyBinding>)`:worker 在启动与配置变更时调用,
    内部 `PostMessageW(hwnd, WM_APP_RELOAD_HOTKEYS, 0, 0)`(跨线程安全)。
  - wndproc 收到 reload → 全部 `UnregisterHotKey` 后按表重注册(id = index+1),失败记日志继续;
    `WM_HOTKEY` 按 id 查表映射为 Command(纯函数 `command_for_action(action, ctx) -> Option<Command>`
    放 watcher 内,可单测)。`hotkey_enabled` 总开关语义由表内 enabled 取代(字段保留兼容)。
  - 方向键 VK:VK_LEFT 0x25 / VK_UP 0x26 / VK_RIGHT 0x27 / VK_DOWN 0x28;修饰键映射
    MOD_ALT/MOD_CONTROL/MOD_SHIFT/MOD_WIN。
  - `ToggleAlwaysOnTop` 热键 → `Command::SetAlwaysOnTop(!当前值)`:worker 读当前 state 切换。
- GUI 修改热键:录制控件(点击"修改"进入捕获,egui `ctx.input` 读取 `key+modifiers` 转换为 vk)
  → `Command::SetHotkey` → 保存 + `watcher::set_hotkeys` 即时生效。
- Linux/macOS:热键表保存到 config 但不注册(现有行为一致,无热键来源)。

## 5. UI(app.rs + 新 ui_map.rs)

- 顶栏:状态正常/异常 + busy + 刷新 + 识别 + 自动修复 + **置顶开关按钮**(📌 高亮态)。
- 显示器区:
  - `ui_map.rs`:egui Painter 绘制布局图。数据 = displays(pos/w/h),等比缩放到可用宽度;
    拖拽:`response.dragged()` 计算位移,吸附到其他屏边缘(阈值 12px),释放 `drag_stopped()`
    且位置变化 → `Command::ApplyLayout`;点击选中 → 高亮卡片(滚动)。卡片内"设为主屏"按钮。
  - 卡片:标题行 = 友好名 + 徽标(主屏/触控);信息行小字保留 gdi 名/位置;控件行 = 方向按钮组 +
    分辨率/刷新率下拉 + 缩放下拉(list_scale_percent 为 None 时只读文本)。
  - 模式应用(worker):记录 previous mode → 应用 → `state.pending_confirm{gdi, previous, until}`
    → 顶栏 15s 倒计时横幅「保留/还原」;超时 worker 自动回退(set_mode previous)。
- 触控绑定区(R6 唯一视图):每设备卡片 = 状态徽标(BindStatus 着色)+ 产品名/VID·PID +
  目标显示器友好名 + 绑定下拉/解绑/系统向导/校验修复/删除档案。原有分散文案移除。
- 设置区:热键表格(动作中文名 / 按键录制 / 启用 checkbox)+ 显示器命名列表(友好名编辑框,
  lost_focus 提交)+ 现有开关/导入导出保留;布局区"主屏"操作在卡片。
- 置顶实现:`egui::ViewportCommand::WindowLevel(AlwaysOnTop/Normal)`(egui 0.36 支持);
  启动时按 settings.always_on_top 应用一次;热键切换由 worker 发 `ViewportCommand`。
- 识别浮层(identify.rs):编号 + 友好名(现已有 name,改用 short_label)。

## 6. 缩放 spike(时间盒 ≤ 半天)

候选路径按序验证(实机 Win11):
1. `DisplayConfigGetDeviceInfo(DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_DPI_SCALE)`(公开头文件无此常量,
   windows-rs 无绑定 → 需手写 FFI,值 = 6?待考证)。
2. 注册表 `HKCU\Control Panel\Desktop\PerDisplaySettings\<MonitorID>` `DpiValue`(相对档位 -N..N)+
   广播刷新(参考 DisplayMagician / CCDWrapper 的 C# 实现,github 可查源码确认调用序列)。
3. 均不可行 → trait 返回 None,UI 只读展示当前缩放并注明"系统限制"。
spike 结论写入本文件追加一节(实现时更新),PRD R5 已定义降级不算失败。

### 6.1 spike 结论(2026-09-12,成功:未公开 CCD DPI API 可读写)

**结论:缩放可实现**,采用候选 1 的修正版——系统私有段存在未文档化的 CCD 调用
`GET_DPI_SCALE(-3)` / `SET_DPI_SCALE(-4)`(注意是负值,不是公开枚举的 6;
值 6 实为公开的 GET_TARGET_BASE_TYPE),走 `DisplayConfigGetDeviceInfo` /
`DisplayConfigSetDeviceInfo`,立即生效、无需注册表、无需额外刷新调用。

- 结构体(逆向,实机断言大小:GET 包 0x20 字节、SET 包 0x18 字节):
  `header(DISPLAYCONFIG_DEVICE_INFO_HEADER) + minScaleRel/currentScaleRel/maxScaleRel(i32 × 3)`
  / SET 包为 `header + scaleRel(i32)`。相对步数以"推荐档位"为原点;
  绝对档位表 = [100,125,150,175,200,225,250,300,350,400,450,500](≤250 步进 25%,之后 50%)。
- 来源证据:
  - lihas/windows-DPI-scaling-sample 的 DpiHelper.h/.cpp(规范实现,含换算与夹取逻辑):
    https://github.com/lihas/windows-DPI-scaling-sample
  - DisplayMagician `DisplayMagicianShared/Windows/CCD.cs` 同源结构体定义(引用上述项目):
    https://github.com/terrymacdonald/DisplayMagician
- windows-rs 0.62 确认无任何 per-display DPI 绑定(公开 DISPLAYCONFIG_DEVICE_INFO_TYPE 仅 1-13),
  需在 platform/windows.rs 手写 repr(C) 包(首字段复用公开的 DISPLAYCONFIG_DEVICE_INFO_HEADER)。
- 缩放是 source 属性:adapterId/id 直接取自既有 `query_ccd_paths` 的 `path.sourceInfo`,
  候选 2 的 MonitorID 换算完全不需要;候选 2(注册表 DpiValue)亦不再考虑
  (本机该键不存在 = 只存非推荐覆盖项,读写均不如 CCD 路径可靠)。

**实机验证**(Win11 26200,4K 主屏 GX217UR + 原生竖屏便携 tv,均为本任务 ignored 测试):
- `GET_DPI_SCALE` 返回主屏档位 [100..350]、当前 175%、推荐 150%,与
  `HKCU\Control Panel\Desktop\WindowMetrics\AppliedDPI=168`(96×1.75)一致;
- `SET_DPI_SCALE` 换到相邻档位后 GET 读回即新档位,再还原读回原档位(一次调用即生效);
- **附带发现**:`GetDpiForMonitor` 对非 DPI-aware 进程(CLI 模式、测试进程)返回虚拟化 96 DPI,
  此前 `dpi_percent` 使 CLI `--list` 全部显示 100%。已改为 `DisplayInfo.scale_percent`
  优先取 GET_DPI_SCALE 当前档位(GET 不可用时回退 GetDpiForMonitor),实机确认
  主屏 175% / tv 100% 显示正确。
- 实现位置:`platform/windows.rs`(DPI_VALS 表、DisplayConfigSourceDpiScaleGet/Set 包、
  dpi_scale_get/set_scale_percent);实机验证测试为该文件 `#[ignore]` 的
  `real_list_modes_contains_current_mode` 与 `real_scale_set_and_revert_cycle`
  (`cargo test -- --ignored` 手动运行)。

## 7. CLI(cli.rs)

- `--modes <gdi|edid>`:列出该屏可用模式;`--mode <gdi|edid> <WxH>[@Hz]`:应用模式。
- `--set-name <gdi|edid> <名称>` / `--set-primary <gdi|edid>` / `--scale <gdi|edid> <%>`(如支持)。
- `--list` 人读输出使用友好名;`--json` 增加 modes?否——`--list --json` 保持结构+新增
  `friendly_name` 字段,gdi_name 保留。
- 名称解析器 `resolve_display_arg(spec) -> gdi`:先精确匹配友好名/自定义名,再 EDID 前缀,再 gdi。

## 8. 兼容与回滚

- 旧 config.json(v0.1)零迁移可用(serde default);导入旧导出文件行为不变。
- 新字段仅追加,导出文件 version 保持 1。
- 回滚点:每个 implement.md 步骤独立可编译提交,回滚 = revert 对应 commit。

## 9. 风险

| 风险 | 缓解 |
|---|---|
| 缩放 API 不可公开写 | spike 时间盒;UI 降级只读 |
| apply_layout 系统拒绝跨屏负坐标组合 | 失败回退 SetDisplayConfig 路径;错误透出 UI |
| 热键被占用 | 注册失败仅告警,其余热键不受影响 |
| 模式切换黑屏 | 15s 确认/自动回退机制 |
| egui WindowLevel 跨平台差异 | 仅 Windows 承诺;其他平台开关存在但效果由 winit 决定 |

## 10. 实现后回写(2026-09-13,验收后)

- §7 解析器:实现为**全字符串精确匹配**(大小写不敏感,依次 友好名 > gdi > EDID),非"EDID 前缀"匹配;
  `--rotate` 仍走 repair.rs `find_target_display` 的包含匹配以保持既有语义。验收通过,按实现为准。
- §3 `compute_bind_status` 签名定为 `(t, &[DisplayInfo])`:解析注册表目标需显示器枚举参与(Settings 版签名不成立)。
- §6 缩放 spike 结论已实现落地:未公开 CCD `GET_DPI_SCALE(-3)/SET_DPI_SCALE(-4)`(DisplayConfigSetDeviceInfo),
  手写 `#[repr(C)]` 包,实机 `#[ignore]` 测试验证读写往返;顺带修复 DPI 虚拟化导致的 scale_percent 恒 100%。
- 验收遗留观察项(不修,记录):watcher 换表瞬间 WM_HOTKEY id 歧义窗口(毫秒级);
  apply_layout_gdi 部分失败时注册表残留位置(有 CCD 回退收敛)。
