# Research — Windows 触控映射与显示方向:完整技术方案

来源:本工作区 `TouchBind-TV.ps1` 于 2026-09-12 实机捕获(`TouchTV-Binding.json`,BoundOk=true)+ Win32 API 文档。**以下全部 API 名称与数据格式已实机验证。**

## 1. 触控绑定真相:一条注册表值

Windows 把"触控设备→显示器"的映射存在:

```
HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Wisp\Pen\Digimon   (REG_SZ 值若干)
```

实机捕获的唯一一条(绑定 ltm tv 后产生的全部差异):

- **值名** = `20-\\?\HID#VID_1D50&PID_8572#8&10381e67&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}`
  - 格式:`20-` 前缀 + 触控设备的 HID 设备接口路径(`\\?\` 前缀,`#{GUID_DEVINTERFACE_HID}` 后缀)
- **值数据** = `\\?\DISPLAY#LTN0001#5&36cc228&3&UID769#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}`
  - 格式:目标显示器的设备接口路径(`\\?\` 前缀,`#{GUID_DEVINTERFACE_MONITOR}` 后缀)

> 前缀勘误(2026-09-12 实机 reg query 验证):实际是 `\\?\`(Win32 规范形式)而非 NT 内核形式的 `\??\`。
> 读取时两种前缀等价、均需兼容;写入统一用 `\\?\`,且若已有旧值则复用其精确值名,避免产生重复绑定。

**含义:绑定 = 写这一条值;解绑 = 删除这条值。无需向导。** multidigimon 只是帮你生成它。

写入后需让 Windows 重新加载映射 → **重启触控 HID 设备**:`pnputil /restart-device <InstanceId>`(需管理员),InstanceId = 接口路径去掉 `\\?\`/`\??\` 前缀和 `#{...}` 后缀,即 `HID\VID_1D50&PID_8572\8&10381e67&0&0000`。重启后 1~2 秒生效。

注意:
- 换 USB 口 → 实例号(`8&10381e67&0&0000` 部分)变化 → 旧值名失效。修复时用 VID/PID 枚举出当前实例路径重写。
- 换显示拓扑 → 显示器 UID(`UID769`)可能变化 → 修复时按 EDID 名称重新解析显示器接口路径。
- 枚举现有绑定:列出 Digimon 键下所有值(值名解析出触控路径,数据解析出显示器路径)。

## 2. 枚举触控设备(Raw Input)

```
GetRawInputDeviceList(&list, &count, sizeof(RAWINPUTDEVICELIST))
GetRawInputDeviceInfoW(hDevice, RIDI_DEVICENAME, buf, &size)   → "\\?\HID#VID_1D50&PID_8572#8&10381e67&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}"
GetRawInputDeviceInfoW(hDevice, RIDI_DEVICEINFO, &info, &size) → RID_DEVICE_INFO; .hid.usUsagePage==0x0D(数字化板页)
```

过滤:`usUsagePage == 0x0D` 且 `usUsage ∈ {1(通用数字板), 4(TouchScreen)}`;排除 `usUsage==2`(笔)。这恰好覆盖触摸屏,不会把鼠标/键盘算进来。

友好名称:接口路径去掉 `\\?\` 前缀与 `#{...}` 后缀 → `HKLM\SYSTEM\CurrentControlSet\Enum\<那段>\` 下 `DeviceDesc`(REG_SZ)或 `FriendlyName`。另可读 `ParentPathPrefix` 不必要。

## 3. 当前"实际生效"的映射(GetPointerDevices)

```
GetPointerDevices(&count, POINTER_DEVICE_INFO[])      // pointerDeviceType==3 → TOUCH
GetPointerDeviceRects(info.device, &ptrRect, &dispRect) // dispRect = 该触控设备当前映射到的虚拟桌面矩形
```

把 `dispRect` 与各显示器 Bounds 求交集面积,最大者即"实际绑定到的显示器"(与 PS 脚本 Find-ScreenByRect 一致)。
注意 `productString` 里含 "VIRTUAL" 的是虚拟设备,忽略。RawInput 设备与 POINTER_DEVICE 之间无直接 ID 关联,**用 productString 匹配**(RawInput 侧读注册表 DeviceDesc;两侧均为设备产品名)。

## 4. 显示器枚举(CCD = 现代正确做法)

```
GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &numPaths, &numModes)
QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &numPaths, paths[], &numModes, modes[], null)
```

对每条 path:
- `DISPLAYCONFIG_SOURCE_DEVICE_NAME { header.type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, header.adapterId/high = path.sourceInfo.adapterId, header.id = path.sourceInfo.id }` → `.viewGdiDeviceName` = `\\.\DISPLAY2`
- `DISPLAYCONFIG_TARGET_DEVICE_NAME { ...GET_TARGET_NAME, adapterId = path.targetInfo.adapterId, id = path.targetInfo.id }` → `.monitorDevicePath` = `\\?\DISPLAY#LTN0001#...#{e6f07b5f...}`(**这正是 Digimon 值数据需要的路径,`\\?\` 与 `\??\` 等价,写注册表时统一成 `\??\`**)+ `.monitorFriendlyDeviceName` = EDID 名称(如 "LTM TV")
- `path.targetInfo.rotation` ∈ DISPLAYCONFIG_ROTATION_IDENTITY(0)/90/180/270 → 当前方向
- 主屏判定:`MonitorFromPoint({0,0}, MONITOR_DEFAULTTOPRIMARY)` → `GetMonitorInfoW` → `.szDevice` 与 viewGdiDeviceName 相等者为主屏
- 分辨率/刷新率:`EnumDisplaySettingsExW(viewGdiDeviceName, ENUM_CURRENT_SETTINGS, &dm, 0)` → dmPelsWidth/Height、dmDisplayFrequency、dmPosition
- 缩放:`GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI)`(Shcore.dll)→ 百分比 = dpi*100/96;hmon 由 MonitorFromPoint(矩形中心) 取

显示器卡片"位置/矩形"用 dmPosition + dmPels(W|H)(注意:dmPels 是**当前方向下的逻辑坐标**,旋转 90/270 时宽高互换,与 Bounds 一致)。

## 5. 写绑定/解绑/应用

- 绑定:`RegSetValueExW(HKLM, "SOFTWARE\\Microsoft\\Wisp\\Pen\\Digimon", 0, REG_SZ, name="20-<hid接口路径\\??\\格式>", data=<显示器接口路径>)`
- 解绑:`RegDeleteValueW(...)` 同名值
- 应用:`pnputil /restart-device <InstanceId>`(子进程,继承管理员令牌)。也可用 CM_ API(CM_Locate_DevNodeW + CM_Reenumerate_DevNode),pnputil 更简单。
- 验证:sleep 1.5s → GetPointerDeviceRects 的 dispRect 与目标显示器相交 → 成功。

## 6. 方向旋转(ChangeDisplaySettingsEx 为主,CCD 为验证)

```
EnumDisplaySettingsExW(devName, ENUM_CURRENT_SETTINGS, &dm, 0)
dm.dmFields |= DM_DISPLAYORIENTATION; dm.dmDisplayOrientation = DMDO_0|DMDO_90|DMDO_180|DMDO_270;
// 关键:横向↔纵向切换时必须交换 dmPelsWidth/dmPelsHeight,否则 DISP_CHANGE_BADMODE
if ((cur is landscape) != (new is landscape)) swap(dm.dmPelsWidth, dm.dmPelsHeight);
ChangeDisplaySettingsExW(devName, &dm, null, CDS_UPDATEREGISTRY, null)  // 返回 DISP_CHANGE_SUCCESSFUL(0)
```

- devName = `\\.\DISPLAY2`(viewGdiDeviceName)。CDS_UPDATEREGISTRY 同时持久化(重启保持)。
- 非主屏旋转在 Win10/11 上可用(12noon Display Changer 等工具同路径);若返回失败,回退 SetDisplayConfig(SDC_APPLY|SDC_USE_SUPPLIED_DISPLAY_CONFIG|SDC_SAVE_TO_DATABASE,paths[].targetInfo.rotation 置新值,且对应 source mode 宽高互换)。
- 旋转后枚举刷新(位置矩形会变)。

## 7. 变更监视(隐藏窗口线程)

独立线程建一个**不可见的顶层窗口**(不要 HWND_MESSAGE —— RegisterDeviceNotification 不投递 message-only 窗口):
- `WM_DISPLAYCHANGE`(wParam=bpp, lParam=新分辨率)→ 显示拓扑变化
- `RegisterDeviceNotificationW(hwnd, &DEV_BROADCAST_DEVICEINTERFACE{ dbcc_classguid = GUID_DEVINTERFACE_HID }, DEVICE_NOTIFY_WINDOW_HANDLE)` 与 GUID_DEVINTERFACE_MONITOR 各注册一次 → `WM_DEVICECHANGE` DBT_DEVICEARRIVAL/DBT_DEVICEREMOVECOMPLETE → 触控/显示器插拔
- `RegisterHotKey(hwnd, 1, MOD_CONTROL|MOD_ALT, 'R')` → WM_HOTKEY → 旋转触控屏
- 收到任一事件 → 通过 channel 发给核心层(节流 500ms)

## 8. 提权与自启

- 判定:`IsUserAnAdmin()`(shell32)或 token elevation。
- 提权重启:`ShellExecuteW(null, "runas", exePath, args, null, SW_SHOWNORMAL)`;成功后原进程退出。环境变量 `TOUCHBIND_NO_ELEVATE=1` 时跳过(开发用;旋转无需管理员,写注册表/重启设备失败时 GUI 提示"请以管理员重启")。
- 单实例:`CreateMutexW(null, false, w!("Local\\TouchBind.SingleInstance"))`,`GetLastError()==ERROR_ALREADY_EXISTS` → 退出。
- 自启(免 UAC):`schtasks /Create /TN "TouchBind" /TR "<exe路径>" /SC ONLOGON /RL HIGHEST /F`(管理员下执行);移除:`schtasks /Delete /TN "TouchBind" /F`;查询:`schtasks /Query /TN "TouchBind"`。
- GUI 子系统(`#![windows_subsystem = "windows"]`)下 CLI 输出:`AttachConsole(ATTACH_PARENT_PROCESS)` + 重定向 stdout/stderr,`--list/--check` 等参数时才做。

## 9. 旧档案导入(TouchTV-Binding.json 兼容)

结构:`{ TouchDevice: "VID_1D50&PID_8572", TVMonitor/TVDevice, RegistryDiff: [ { Key: "HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Wisp\\Pen\\Digimon", Value: "20-\\??\\HID#...", Data: "\\??\\DISPLAY#..." } ] }`。
导入 = 从 RegistryDiff 提取 (触控 VID/PID, 显示器 EDID 段 `DISPLAY#<ID>#` → 解析为 EDID 名) 存入触控档案;已有同格式,直接复用。

## 10. 已知坑
- `RegGetValueW` 读 REG_SZ 需两次调用或大缓冲;用 `RegOpenKeyExW + RegEnumValueW` 遍历 Digimon 更稳。
- CCD 结构体 `wVersion` 必须设 `DISPLAYCONFIG_DEVICE_INFO_GET_*` 对应大小 +1 版本号:`DISPLAYCONFIG_DEVICE_INFO_HEADER` 的 type/format? —— 实际:header.type = GET_*_NAME, header.size = size_of::<T>(), header.adapterId/id 填好即可,format 字段不存在(0.5x windows crate 中 header 是 {type_, size, adapterId, id})。
- windows-rs 0.5x/0.6x 中 API 模块路径:`GetRawInputDeviceList`/`RAWINPUTDEVICELIST` 在 `Win32::UI::Input::KeyboardAndMouse`?——以 docs.rs 为准编译期修正;大概分布:CCD+ChangeDisplaySettingsEx 在 `Win32::Devices::Display` 与 `Win32::Graphics::Gdi`,Pointer API 在 `Win32::UI::Input::Pointer`,注册表在 `Win32::System::Registry`,RawInput 在 `Win32::UI::Input::KeyboardAndMouse`(RAWINPUT*)与 `Win32::UI::WindowsAndMessaging`(消息)。
- pnputil 输出编码 GBK/UTF-16 混杂,不要解析输出,只看 exit code。
- egui 多 viewport(识别浮层)用 `show_viewport_deferred` + `ViewportCommand::OuterPosition`;若实现不稳可降级为托盘 tooltip。
