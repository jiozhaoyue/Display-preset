# Research — 现有软件/原生功能调研(为什么自建)

## Windows 自带
| 方案 | 能力 | 缺陷 |
|---|---|---|
| `multidigimon.exe -touch`(System32) | 官方触控→显示器绑定向导 | 向导式、每次手点、无托盘、无自动修复、无方向联动 UI |
| 控制面板→平板电脑设置(`control /name Microsoft.TabletPCSettings`) | 同上(背后就是 multidigimon) | 同上 |
| 设置→显示 | 改方向 | 每次进设置手点,不能绑定到某台显示器记忆 |
| `display_switch.exe` | Win+P 投影模式 | 与触控/旋转无关 |

结论:**自带能力没有"托盘常驻 + 一键 + 档案自动恢复"**。multidigimon 可作为我们的向导回退继续利用。

## 商业/第三方
- **UPDD(Touch-Base)**:跨平台(Windows/macOS/Linux/Android)商业触控驱动,支持多显示器绑定识别、手势(UPDD Commander)。收费、驱动级安装,对这个需求过重。→ 不采用,但证明了"跨平台触控绑定"是真实存在的需求场景。
- **Twinkle Tray**(开源):托盘亮度控制,无触控映射、无旋转。→ 风格参考(好用的托盘工具形态)。
- **DisplayFusion**(收费):显示器管理/旋转/托盘,无触控绑定。
- **Monitor Profile Switcher**(免费):分辨率/方向档案切换,无触控、年久失修。
- **Multi-Touch Vista**:废弃。
- GitHub 上无维护良好的 multidigimon 开源替代(仅有 Stack Overflow 讨论:API 级复刻 multidigimon 可行性)。

## Linux / macOS
- **Linux X11**:`xrandr --output <name> --rotate <normal|left|right|inverted>` + `xinput map-to-output <device> <output>`,命令行即可完成全部核心功能 → 我们的 Linux 后端直接封装这两条命令。
- **Linux Wayland**:GNOME 触控自动跟随显示器;KDE 用 `kscreen-doctor output.<name>.rotation.left`;触控绑定内置于合成器/设置 → 检测到 Wayland 时 GUI 显示提示并尽量调 kscreen-doctor。
- **macOS**:外接触控屏无原生 HID 映射(需 UPDD);旋转可用私有 API `CoreDisplay_Display_SetUserPreferredRotation`(displayplacer 同款)。→ 尽力而为,触控标注不支持。

## 结论
无现成免费软件满足需求 → **自建 TouchBind**(Rust 原生托盘应用),并把系统原生能力(multidigimon 向导、xrandr/xinput)作为平台后端复用。
