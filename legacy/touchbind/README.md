# TouchBind

**Touch → display binding and full multi-monitor manager for Windows** (orientation, resolution, refresh rate, scaling, layout, naming — with best-effort Linux/macOS support). Rust-native tray application — no Electron / Tauri / WebView, a single small executable.

触控设备 → 显示器绑定与**全面多显示器管理**工具(方向 / 分辨率 / 刷新率 / 缩放 / 排列 / 命名)。深色中文界面,常驻系统托盘,纯 Rust 原生实现。

## 它解决什么问题

Windows 把"触控落在哪块屏"存在 `HKLM\SOFTWARE\Microsoft\Wisp\Pen\Digimon` 注册表里。换 USB 口、换显示拓扑后绑定会悄悄失效,触控就"落"到了主屏上;外接触控屏(如便携 tv 屏)每次开机还要去设置里手动调方向;而改个分辨率/缩放/主屏又得去系统设置页逐屏点选。TouchBind 把这些全部自动化:

- 触控绑定坏了 → **自动按 VID/PID 重新解析当前设备路径并重放绑定**(托盘通知,无需重跑向导)
- 屏幕方向乱了 → **按显示器 EDID 记忆方向,插拔/重启/登录后自动恢复**
- 多屏方向/分辨率/缩放/排列调整 → GUI 布局图拖拽 / 托盘菜单 / CLI / 全局热键一站式完成

![主界面](docs/screenshot.png)

## 功能

### 触控绑定(独有能力)

- **触控绑定/解绑**:枚举 HID 触控设备(Raw Input 数字化板页)及其实际映射显示器,直写注册表 + 重启触控设备生效并自动验证;失败可回退系统向导(`multidigimon -touch`)
- **触控档案 + 自动修复**:VID/PID → 显示器映射记忆;显示/设备变化事件触发校验,失效自动修复(绑定正确时绝不重启设备,避免周期性断连)
- **绑定状态一目了然**:GUI「触控绑定」区集中展示每台设备状态(✅ 已绑定 / ⏳ 待生效 / ⚠ 与注册表不一致 / ⛔ 未绑定)并提供全部绑定操作

### 全面多显示器管理

- **分辨率 / 刷新率**:每屏可用模式(W×H@Hz)下拉选择并应用;**15 秒黑屏保护**——变更后倒计时确认,超时或点「还原」自动回退上一模式
- **缩放**:每屏 DPI 缩放档位(100%/125%/150%…)即时切换;系统未开放档位的平台显示为只读
- **排列 / 主屏**:布局图按各屏实际位置等比绘制(标注友好名),**拖拽**调整相对位置、点击选中;一键「设为主屏」
- **显示器命名**:主标识优先级 **自定义名 > EDID 名 > "显示器 N"**;`\\.\DISPLAYx` 降级为次要信息。自定义名按 EDID 名(无 EDID 时按接口路径)持久化——换线、重启、显示拓扑变化后仍跟随同一块物理显示器。GUI 设置区或 CLI `--set-name` 均可设置
- **一键旋转**:0°/90°/180°/270° + 左转/右转步进(GUI 按钮、托盘菜单、CLI、热键均可)
- **识别显示器**:每块屏幕短暂显示大编号浮层 + 友好名

### 全局热键(Windows)

| 默认热键 | 动作 |
|---|---|
| `Ctrl+Alt+R` | 触控屏转 90° |
| `Ctrl+Alt+←` / `Ctrl+Alt+→` | 触控屏左转 / 右转 90° |
| `Ctrl+Alt+↑` / `Ctrl+Alt+↓` | 触控屏转 0° / 180° |
| `Ctrl+Alt+T` | 主窗口置顶开关 |
| `Ctrl+Alt+I` | 识别显示器 |
| `Ctrl+Alt+F` | 一键校验修复 |
| `Ctrl+Alt+P` | 循环应用场景档案 |

全部热键可在 GUI 设置区**修改按键或禁用**(修改即时生效并持久化);组合键被其他程序占用时仅该条注册失败并告警,不影响其他热键。

### 窗口置顶

主窗口「始终置顶」在**三处**均可开关:顶栏按钮 / 托盘菜单 / `Ctrl+Alt+T` 热键;状态持久化,重启后保持,非前台时热键切换依然生效。(TouchBind 以管理员运行,PowerToys 的"始终置顶"对它无效——原因与替代方案见 FAQ。)

### 方向记忆与场景

- **方向记忆**:按显示器 EDID 记住偏好方向,自动恢复(按面板物理朝向推算,原生竖屏也不会标错)
- **场景档案(Profiles)**:把"方向记忆 + 触控档案"存成命名场景(如"竖屏观影"/"横屏游戏"),一键应用,热生效

### 配置与系统集成

- **配置导入/导出**:版本化 `touchbind-export-v1.json`;新机器**一条命令或一次点击**完成迁移,导入后立即应用(方向恢复 + 触控修复)
- **配置安全**:config.json 写入前自动轮换 `.bak` 备份,损坏时自动回退
- **开机自启**:计划任务 `schtasks /RL HIGHEST`(免 UAC 提权自启),GUI/托盘可开关
- **单实例**:点关闭 = 隐藏到托盘;托盘右键菜单含全部操作
- **CLI**:`--list` / `--check` / `--repair` / `--rotate` / `--modes` / `--mode` / `--scale` / `--set-primary` / `--set-name` / `--export` / `--import` / `--profile`(供脚本与测试调用)
- **日志**:GUI 内滚动日志 + 文件日志

## 下载

前往 [Releases](https://github.com/jiozhaoyue/touchbind/releases) 下载:

| 文件 | 说明 |
|---|---|
| `TouchBind-v*-windows-x86_64.zip` | Windows 便携版,解压即用 |
| `TouchBind-v*-windows-x86_64-setup.exe` | Windows 安装版(Inno Setup,含桌面/开始菜单快捷方式) |
| `TouchBind-v*-linux-x86_64.AppImage` | Linux AppImage |
| `TouchBind-v*-linux-x86_64.tar.gz` | Linux 便携 tar.gz |
| `TouchBind-v*-macos-aarch64.zip` | macOS .app(未签名,见 FAQ Gatekeeper 条目) |

## 构建

需要 Rust stable(本机验证 cargo 1.98):

```bash
cargo build --release
# 产物:target/release/touchbind.exe(绿色单文件,无需安装)
```

- Windows:GNU/MSVC 工具链均可;安装版用 [Inno Setup](https://jrsoftware.org/isinfo.php) 编译 `packaging/windows/touchbind.iss`。
- Linux:需 `libxkbcommon-dev libxkbcommon-x11-dev libgtk-3-dev libayatana-appindicator3-dev libdbus-1-dev`;AppImage 用 `packaging/linux/appimage.sh`。
- macOS:`packaging/macos/make-app.sh` 打 `.app` 包。

托盘图标预生成在 `assets/tray.png`(编译期 `include_bytes!` 嵌入),Windows exe 图标在 `assets/touchbind.ico`(build.rs 经 winresource 嵌入,失败只降级不阻塞构建)。改图标:`python tools/gen_icon.py`(需 Pillow)后重新构建。

## 使用

直接运行 `touchbind.exe`:

- 未提权时自动弹 UAC 以管理员重启(见 FAQ);`TOUCHBIND_NO_ELEVATE=1` 可跳过
- 窗口关闭 = 隐藏到托盘;托盘左键单击打开面板,右键菜单含:显示器旋转、窗口置顶、触控绑定/解绑、一键修复、场景、自启/自动修复开关、识别显示器、退出

## CLI

```
touchbind --list                        列出显示器与触控设备及其绑定状态
touchbind --check                       只读校验(exit code: 0=正常, 1=异常)
touchbind --repair                      按触控档案重放绑定(需要管理员)
touchbind --rotate "<gdi|edid>" <角度>  旋转指定显示器(0/90/180/270)
touchbind --modes "<屏>"                列出该显示器可用模式(WxH@Hz,标注当前模式)
touchbind --mode "<屏>" <WxH>[@Hz]      应用分辨率/刷新率(如 2560x1440@120)
touchbind --scale "<屏>" <%>            设置缩放档位(需为系统支持档位,如 150)
touchbind --set-primary "<屏>"          设为主显示器
touchbind --set-name "<屏>" <名称>      设置自定义名(空名称 = 清除;按 EDID 记忆)
touchbind --export <file.json>          导出配置(方向记忆+触控档案+场景)
touchbind --import <file.json>          导入配置并立即应用(新机器一键迁移)
touchbind --profile-save <名称>          把当前配置存为场景档案
touchbind --profile <名称>              应用场景档案(方向恢复+触控修复)
touchbind [--list|--check] --json       机器可读 JSON 输出(测试/脚本友好)
touchbind                               启动 GUI(未提权时自动请求管理员)
```

`"<屏>"` 按顺序精确匹配:**自定义名 / EDID 名 / "显示器 N"(友好名)→ gdi 名(`\\.\DISPLAY1`,大小写不敏感)→ EDID 名**。

示例:

```
> touchbind --check
== TouchBind Check ==
运行身份: 普通用户
  屏幕 GX217UR(\\.\DISPLAY1)  3840x2160 方向=横向 0° 主屏=true
  屏幕 ltm tv(\\.\DISPLAY2)  2160x1080 方向=横向 270° 主屏=false
  触控 HID-compliant touch screen(VID_1D50&PID_8572) → ltm tv (\\.\DISPLAY2) [有注册表绑定]
[OK] 触控已绑定到 'ltm tv'(\\.\DISPLAY2),触控方向跟随其显示方向(横向)。
[OK] 触控档案/绑定状态全部正常。

> touchbind --modes GX217UR        # 也可用 EDID 名 / 自定义名 / "显示器 N" 指定
GX217UR(\\.\DISPLAY1) 可用模式(189):
  640x480@29
  ...
  3840x2160@100  ← 当前

> touchbind --mode GX217UR 2560x1440@120
应用 GX217UR(\\.\DISPLAY1) 模式 2560x1440 @120Hz … [OK]
```

新机器一键迁移:

```
旧机器: touchbind --export backup.json
新机器: touchbind --import backup.json
```

## 配置文件

`%APPDATA%\touchbind\config.json`(Linux `~/.config/touchbind/`,macOS `~/Library/Application Support/touchbind/`):tv 名称匹配关键字、自动修复、方向记忆、启动隐藏、方向档案(edid→方向)、触控档案(vid/pid→显示器)、场景档案、显示器自定义名(按 EDID 记忆)、全局热键表(逐项可改/禁用)、窗口置顶。写入前自动轮换 `config.json.bak`。

## 平台能力矩阵

| 功能 | Windows 10/11 | Linux (X11) | Linux (Wayland) | macOS |
|---|---|---|---|---|
| 显示器列表 | CCD API | xrandr | xrandr/kscreen-doctor | CoreGraphics FFI |
| 方向旋转 | ChangeDisplaySettingsEx(+CCD 回退) | xrandr | kscreen-doctor(KDE) | displayplacer(需自装) |
| 分辨率/刷新率 | 支持 | xrandr(尽力) | kscreen-doctor(KDE,尽力) | 不支持 |
| 排列/主屏 | 支持 | xrandr(尽力) | 不支持 | 不支持 |
| 缩放(DPI 档位) | 支持(CCD GET/SET_DPI_SCALE) | 不支持 | 不支持 | 不支持 |
| 触控设备列表 | Raw Input + Pointer API | xinput | 提示用桌面设置 | 不支持 |
| 触控绑定/解绑 | Digimon 注册表 + pnputil | xinput map-to-output | 内置于合成器,不适用 | 不支持(需 UPDD) |
| 档案自动修复 | 支持 | 部分 | 不适用 | 不支持 |
| 托盘/热键/自启 | 原生托盘 + RegisterHotKey + schtasks | tray-icon(libappindicator)+ .desktop | 同左 | NSStatusItem + LaunchAgent |

Linux/macOS 后端为 `#[cfg]` 隔离的尽力实现,未经真机充分验证。

### Win11 任务栏看不到托盘图标?

Windows 11 默认把新应用的托盘图标收进**溢出区**(任务栏右下角的 `^`):

- 点任务栏右下角的 `^`,把 **TouchBind** 图标拖到任务栏上固定;
- 或打开 **设置 → 个性化 → 任务栏 → 其他系统托盘图标**,把 TouchBind 打开。

TouchBind 会自动探测并重试托盘注册(即使启动早于任务栏、或 explorer 重启);若仍未注册成功,主窗口顶部会显示提示横幅。双击已运行的 TouchBind 会直接唤起它的主窗口。

## FAQ

**为什么需要管理员权限?**
触控绑定 = 写 `HKLM\SOFTWARE\Microsoft\Wisp\Pen\Digimon` + `pnputil /restart-device` 重启触控 HID 设备,两者都需要管理员。TouchBind 启动时弹一次 UAC 以管理员重启自己;不开自启提权的话,每次开机自启也以最高权限运行(计划任务 `/RL HIGHEST`),**不会反复弹窗**。若取消 UAC,程序仍以普通权限运行:旋转/查看全部正常,只有绑定/修复会失败并提示。

**为什么 PowerToys 的"始终置顶"(Win+Ctrl+T)对 TouchBind 无效?**
TouchBind 以管理员身份运行,而 PowerToys 默认以普通权限运行。Windows 的 UIPI(User Interface Privilege Isolation)机制禁止低权限进程操作提权窗口(包括改变其置顶/位置),所以 PowerToys 的置顶热键对 TouchBind 窗口不生效——这是系统安全机制,不是 TouchBind 的 bug(参见[微软官方说明](https://learn.microsoft.com/en-us/windows/powertoys/administrator))。两个解决办法:用 TouchBind **内置的置顶开关**(顶栏按钮 / 托盘菜单 / `Ctrl+Alt+T`,自己提权自己置顶);或把 PowerToys 也以管理员身份运行。

**竖屏(原生纵向)面板的方向标注为什么不一样?**
TouchBind 按**面板物理朝向**推算标注,不假设 0°=横向。例如 1080x2160 的原生竖屏屏,在 270° 时显示为 2160x1080,标注是"横向 270°";同一块屏 0° 才是"纵向 0°"。方向记忆恢复时同样按物理朝向换算宽高,避免 DISP_CHANGE_BADMODE。

**触控方向为什么会自动跟随?**
Windows 的触控映射以显示器的当前几何为准:绑定正确时,旋转屏幕后触控坐标自动跟着走,TouchBind 无需干预。TouchBind 保证的是"绑定本身"始终正确(设备/拓扑变化后自动重放),映射矩形随方向由系统维护。

**改了分辨率/换过显示器后,自定义的名字还在吗?**
在。自定义名按 EDID 名(无 EDID 时按接口路径)持久化:换线、重启、显示器编号变化(`\\.\DISPLAY1` ↔ `\\.\DISPLAY2`)后仍跟随同一块物理显示器。设置入口:GUI 设置区或 `touchbind --set-name "<屏>" <名称>`。

**macOS 提示"无法验证开发者"/Gatekeeper 拦截?**
Release 产物未经 Apple 公证(成本原因)。首次打开:右键点击 `TouchBind.app` → 打开 → 再点"打开";或到 系统设置 → 隐私与安全性 → 仍要打开。介意的话可自行从源码构建。

**换 USB 口后绑定失效?**
换口会改变触控设备的实例路径(注册表值名里的 `8&xxxx` 部分)。若开启自动修复,TouchBind 检测到设备后按 VID/PID 重新解析当前路径并重写绑定,通常插回即恢复。

## 开发

```bash
cargo test          # 80+ 个纯逻辑单测(路径解析/配置/状态机/修复 Mock/CLI 解析)
cargo clippy --all-targets -- -D warnings
cargo fmt --all -- --check
```

架构:平台操作全部经 `Platform` trait(`src/platform/`);纯逻辑(路径/EDID/几何)下沉 `src/platform/common.rs`,内存实现 `src/platform/mock.rs` 供测试复用;FFI 只在 `platform/windows.rs` 薄封装。技术细节(接口路径前缀、Digimon 值格式)见 `src/platform/` 源码注释。

## License

[MIT](LICENSE) © 2026 jiozhaoyue
