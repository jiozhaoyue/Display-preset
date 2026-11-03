# research-display-api.md — 调研记录(2026-09-12)

## 1. 是否已有跨平台多显示器管理软件?(用户预设:有则删重合功能)

**结论:没有**统一覆盖 Windows/macOS/Linux 的「分辨率 / 缩放 / 方向 / 排列」开源 GUI 应用。
各平台 API 差异大,现有工具全部单平台;唯一跨平台的是 DDC/CI 亮度/输入源类工具(不涉及几何管理)。

| 平台 | 工具 | 性质 | 与 TouchBind 重叠 |
|---|---|---|---|
| Windows | DisplayFusion(付费闭源)、DisplayProfileManager、Monitor Profile Switcher、DisplayMagician、MultiMonitorTool(NirSoft) | 档案/分辨率/布局 | 分辨率、方向、排列有重叠,但**均无触控绑定** |
| Windows | Twinkle Tray | DDC 亮度 | 无 |
| macOS | BetterDisplay(免费闭源)、MonitorControl、Lunar | 缩放/方向/亮度 | 方向有重叠,无触控绑定 |
| Linux | autorandr、wdisplays、kscreen-doctor | xrandr 封装 | 档案/方向重叠,无触控绑定 |
| 跨平台 | ddc-ci-control-bridge、ddcui | 仅 DDC/CI | 无 |

**决策**:不删除任何现有功能;补齐分辨率/缩放/排列做成"全面多显示器管理"。
TouchBind 独有:触控绑定(Digimon 注册表)、触控档案自动修复、触控→显示器映射校验。

来源:
- https://github.com/zac15987/DisplayProfileManager
- https://sourceforge.net/projects/monitorswitcher/
- https://github.com/xanderfrangos/twinkle-tray
- https://github.com/MonitorControl/MonitorControl
- https://github.com/waydabber/BetterDisplay
- https://www.nirsoft.net/utils/multi_monitor_tool.html
- https://github.com/defozo/ddc-ci-control-bridge

## 2. PowerToys「窗口始终置顶」失效根因(用户报障)

TouchBind 启动自动 UAC 提权 → 窗口为**提权窗口**;PowerToys 默认普通权限。
Windows UIPI(User Interface Privilege Isolation)禁止低权限进程调用 SetWindowPos 等改动提权窗口,
因此 Win+Ctrl+T 对 TouchBind 无效。微软官方文档确认该限制
(https://learn.microsoft.com/en-us/windows/powertoys/administrator)。

**修复决策**:TouchBind 内置「始终置顶」开关 + Ctrl+Alt+T 热键(自己提权自己置顶);
README FAQ 说明原因与 PowerToys 提权为管理员后的替代方案。

## 3. Windows 每显示器缩放(DPI)编程设置 — spike 背景知识

- CCD 公开 API 的 DISPLAYCONFIG_SCALING 是 GPU 缩放(fill/aspect),不是 DPI 百分比,不能直接用。
- 已知实践:HKCU\Control Panel\Desktop\PerDisplaySettings\<MonitorID> 的 `DpiValue`(相对档位),
  配合应用刷新;DisplayMagician(C#)实现了 DPI 恢复,实现时可参考其源码确认调用序列。
- spike 时间盒与降级策略见 design.md §6。
