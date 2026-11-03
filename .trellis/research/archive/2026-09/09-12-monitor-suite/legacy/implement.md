# implement.md — TouchBind v0.2 全面多显示器管理

按序执行;每步结束跑 `cargo test`(该步相关测试)+ 保持可编译;全部完成后跑全量验证。
工作目录:`touchbind/`。

## 步骤 1 — 配置模型(store.rs)
- [x] `Settings` 新增 `display_names: BTreeMap<String,String>`、`hotkeys: Vec<HotkeyBinding>`、
      `always_on_top: bool`;`HotkeyAction`/`HotkeyBinding` + `default_hotkeys()`(design §2 默认表)
- [x] `normalize()`:hotkeys 空 → 填默认表
- [x] 单测:旧 config JSON(无新字段)加载兼容;default_hotkeys 含 9 项;序列化往返
- 验证:`cargo test store`

## 步骤 2 — 状态与命令(state.rs)
- [x] `DisplayMode` 结构;`BindStatus` 枚举 + `compute_bind_status`(4 态,database §3)+ 单测
- [x] `UiState::display_name`/`short_label` 改为:自定义名 > EDID > "显示器 N"(N=按 pos 排序)
- [x] 新 Command:SetDisplayName/SetMode/ConfirmMode/RevertMode/ApplyLayout/SetPrimary/SetScale/
      SetAlwaysOnTop/ReloadHotkeys/SetHotkey/CycleProfile;`command_from_menu_id` 增 `top|0/1`
- [x] 单测:display_name 优先级;菜单 id 解析
- 验证:`cargo test state`

## 步骤 3 — 热键线程重构(watcher.rs)
- [x] 静态 hwnd OnceLock;`set_hotkeys(Vec<HotkeyBinding>)` PostMessage 重载;
      wndproc 全量重注册(id=index+1),WM_HOTKEY → `command_for_action` → cmd_tx
- [x] 修饰键/虚拟键码映射纯函数(common 或 watcher 内)+ 单测
- [x] 删除硬编码 Ctrl+Alt+R 注册与 HOTKEY_ACTIVE(由表 enabled 取代)
- 验证:`cargo test watcher`(纯函数部分);实机启动日志确认注册成功数

## 步骤 4 — Platform 扩展(platform/mod.rs + windows.rs + mock/linux/macos)
- [x] trait 新方法 default Err;mock 全实现(内存态,供 UI 测试)
      (List 类 default:list_modes → 空表、list_scale_percent → Ok(None),写操作 default Err)
- [x] windows:`list_modes`(EnumDisplaySettingsExW 循环去重)、`set_mode`(保旋转)、
      `apply_layout`(CDS_NORESET 批量 + NULL 生效;回退 SetDisplayConfig)、`set_primary`
- [x] **缩放 spike**(时间盒 ≤ 半天,design §6):找到可行 API → 实现 list/set;否则 trait 返回 None
      并把结论追加到 design.md §6 与本文件
      (成功:未公开 CCD GET/SET_DPI_SCALE(-3/-4),结论见 design §6.1;
      附带修复 scale_percent 的 DPI-awareness 虚拟化问题)
- 验证:`cargo test platform` + 实机 `--list --json`(新增 modes 只在 GUI 用)
      (已过:52 单测 + 实机 `--list`/`--list --json` + 两个 `#[ignore]` 实机测试)

## 步骤 5 — worker 命令分发(state.rs Worker::dispatch)
- [x] 全部新 Command 落地;SetAlwaysOnTop 切换 state + egui WindowLevel + store 保存;
      SetMode 记录 pending_confirm{previous, until=now+15s} 并在 tick 中超时回退
      (worker 级单测覆盖 pending→确认/超时回退全流程)
- [x] ReloadHotkeys → watcher::set_hotkeys(settings.hotkeys 克隆);SetHotkey 保存后同样
      (步骤 3 已接线,本步无改动)
- [x] SetPrimary/ApplyLayout 成功后 force_refresh
- 验证:`cargo test`;实机 GUI 手测模式切换/还原、布局拖拽、置顶、热键
      (单测已过;GUI 手测需真实交互,留待步骤 6 UI 接线后一并做——当前 UI 尚无构造入口)

## 步骤 6 — UI 重构(app.rs + 新 ui_map.rs + identify.rs + tray.rs)
- [x] ui_map.rs:Painter 布局图(等比矩形/友好名/选中高亮/拖拽吸附/释放 ApplyLayout)
- [x] 显示器卡片:友好名+徽标;方向按钮组;分辨率/刷新率下拉(list_modes 缓存到 UiState);
      缩放下拉或只读;设为主屏按钮;gdi 名降级为小字
- [x] 触控绑定区:BindStatus 徽标(4 态着色)+ 全部绑定操作;显示器卡片移除绑定相关
- [x] 顶栏:置顶按钮(高亮);15s 模式确认横幅(保留/还原/倒计时)
- [x] 设置区:热键表格(动作/录制/启用)+ 显示器命名编辑 + 原有项
- [x] identify.rs 浮层用友好名;tray.rs 菜单:显示器项用友好名 + 置顶开关 + 识别/修复已有
- 验证:实机手测全部 AC1-AC7 交互

## 步骤 7 — CLI(cli.rs)
- [x] `--modes`/`--mode WxH[@Hz]`/`--set-name`/`--set-primary`/`--scale`(如支持);
      `resolve_display_arg`;`--list`/`--json` 用友好名(结构新增 friendly_name,gdi_name 保留)
- [x] 单测:resolve_display_arg;--mode 参数解析
- 验证:`cargo test cli` + 实机 `--list`/`--list --json`/`--modes`/`--set-name`

## 步骤 8 — 文档(README.md + 根 README)
- [x] 新功能段、热键表、CLI 表、PowerToys UIPI FAQ、平台能力矩阵更新(缩放按 spike 结论)
- 验证:人工通读

## 步骤 9 — 全量验证(2.2 最后一轮)
- [x] `cargo fmt --all` → `cargo test` → `cargo clippy --all-targets -- -D warnings`
- [x] 实机:`touchbind --check`、`--list`、`--list --json`;GUI 冒烟(启动/托盘/置顶/旋转/绑定)
- [x] 对照 PRD AC1-AC9 逐条勾选

## 回滚点
每步一个 commit;回滚 = revert 对应 commit。步骤 4(spike)若失败按降级条款继续,不阻塞。
