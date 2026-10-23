# Display APIs — Windows 显示能力 FFI 契约(touchbind)

> 来源:09-12-monitor-suite 任务(分辨率/缩放/排列落地 + 缩放 spike)。
> 所有 FFI 只进 `touchbind/src/platform/windows.rs`;跨平台语义经 `Platform` trait(default 实现 = 不支持)。

## Scenario: 每显示器模式 / 排列 / 主屏 / 缩放

### 1. Scope / Trigger
- Trigger:Platform trait 新增 6 个签名(list_modes/set_mode/apply_layout/set_primary/list_scale_percent/set_scale_percent),其中缩放依赖**未公开 CCD 调用**,属跨层契约,必须沉淀。

### 2. Signatures
```rust
// Platform trait(platform/mod.rs),default 全部 = Err("当前平台不支持…")/空表/None
fn list_modes(&self, gdi: &str) -> Result<Vec<DisplayMode>>;      // (w,h,refresh) 去重升序
fn set_mode(&self, gdi: &str, mode: &DisplayMode) -> Result<()>;  // 只改分辨率/刷新率
fn apply_layout(&self, positions: &[(String, (i32, i32))]) -> Result<()>; // 绝对坐标,含负值
fn set_primary(&self, gdi: &str) -> Result<()>;                   // 目标→(0,0),其余同位移平移
fn list_scale_percent(&self, gdi: &str) -> Result<Option<Vec<u32>>>; // None = 平台只读(UI 降级)
fn set_scale_percent(&self, gdi: &str, percent: u32) -> Result<()>;
```

### 3. Contracts
- `set_mode` 必须在 `current_devmode()` 基础上只置 `DM_PELSWIDTH|DM_PELSHEIGHT|DM_DISPLAYFREQUENCY`
  (refresh=0 表示不动刷新率);**`dmDisplayOrientation` 与 `dmPosition` 原样保留**,否则丢旋转/丢布局。
- `apply_layout` 主路径 = 逐屏改 `DM_POSITION` + `CDS_UPDATEREGISTRY|CDS_NORESET` 入队,最后
  `ChangeDisplaySettingsExW(NULL, None, flags=0)` 一次触发整体生效;失败回退
  `SetDisplayConfig(SDC_USE_SUPPLIED_DISPLAY_CONFIG|SDC_APPLY|SDC_SAVE_TO_DATABASE)` 改 sourceMode.position。
- 缩放 = 未公开 `DisplayConfigSetDeviceInfo`,类型 `GET_DPI_SCALE = -3`、`SET_DPI_SCALE = -4`
  (windows-rs 无绑定,手写 `#[repr(C)]` 包;GET 包 0x20 字节 = header 20B + 3×i32,SET 包 0x18 = header + 1×i32,
  均有 `debug_assert_eq` 断言;栈上值传递,无堆/无释放责任)。档位是**相对档位索引**,不是百分比;
  百分比 ↔ 档位换算经由 GET 返回的档位表(current/recommended/maximum)。
- DPI 读取必须走 GET_DPI_SCALE 当前档位,回退才用 `GetDpiForMonitor`。

### 4. Validation & Error Matrix
- set_mode 请求模式不在 `list_modes` → 预检报"不支持的模式"(CLI/GUI 均先预检,避免裸 DISP_CHANGE_BADMODE)。
- set_scale 百分比不在档位表 → Err 并列出可选档位;`list_scale_percent` = Ok(None) → 上层报"系统限制"。
- apply_layout 部分 CDS_NORESET 失败 → 回退 CCD 全量重设(终态收敛;注册表残留风险见 design.md §10,已知可不修)。
- 旋转路径回归红线:set_mode/apply_layout 不得触碰 `dmDisplayOrientation`(有既有单测/实机约束)。

### 5. Good/Base/Bad Cases
- Good:4K 屏 3840x2160@100 → 3840x2160@60,旋转 0° 不变,15s 内 GUI 确认。
- Base:原生竖屏 tv(1080x2160)旋转 270° 下 set_mode,宽高按物理面板换算后应用。
- Bad:直接构造全新 DEVMODE 只填 PELS → 位置丢失、其他屏错位;用公开 DISPLAYCONFIG_SCALING 当 DPI → 那是 GPU 缩放,不是 DPI。

### 6. Tests Required
- mock 层:6 方法内存态语义(已 5 个单测)。
- 实机 `#[ignore]` 测试 `cargo test -- --ignored`:GET 档位 → SET 相邻档 → GET 读回 → 还原 → GET 读回(两屏)。
- CLI 只读冒烟:`--list --json` 含 `friendly_name` 且 scale_percent 非 96 虚拟化值。

### 7. Wrong vs Correct
**Wrong**:`GetDpiForMonitor` 直接读缩放 —— CLI/非 DPI-aware 进程被虚拟化成 96 DPI,所有屏恒显示 100%(v0.1 实测 bug)。
**Correct**:GET_DPI_SCALE 档位优先,GetDpiForMonitor 仅回退;进程需要 DPI awareness 时另行走 manifest/SetProcessDpiAwareness。

## Scenario: Digimon 触控绑定/解绑(Display Rig Windows)

### 1. Contracts
- 绑定值名 = `20-<触控接口路径>`,数据 = `\?\DISPLAY#...`;读写前都先 normalize(`\??\` ↔ `\?\`,大小写不敏感)。
- 解绑**不得**先用固定小缓冲区 `RegQueryValueExW` 判断存在性:绑定值是长 REG_SZ,缓冲不足返回
  `ERROR_MORE_DATA`,会被误判为「不存在」而静默跳过删除(2026-10-23 真机复现)。
- 正确做法:直接 `RegDeleteValueW`,按 `ERROR_SUCCESS` / `ERROR_FILE_NOT_FOUND` 区分;
  其他错误必须返回结构化 `CoreError::Platform`,不得吞掉。
- 删除成功后 `pnputil /restart-device` 并等待 ≥1.2s,再重新枚举验证。

### 2. Validation
- 实机解绑后:`--touch-list` 的 `bound_display` 为空、`pending_verify=false`,注册表对应值消失。
- 重绑后:恢复到目标显示器,状态允许为 `pending`(注册表已写、Pointer 映射未即时可读)。
