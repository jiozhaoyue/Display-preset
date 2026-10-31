# 资源占用（体积与内存）

> R15 资源预算的实测记录（M12 轻量化里程碑）。优化前基线为 2026-10-23 产物，
> 优化后为 2026-10-31 产物。测量环境：Windows 11 x64（cargo 1.98.0，MSVC）；
> Linux x86_64 ELF 在 WSL（Ubuntu，cargo 1.99.1）构建；AppImage 于 2026-10-31 在同一 WSL
> 环境本机重打包实测（CI 用同一脚本重打包归档，待推送后复核）。

## 预算与结论

| 产物 | 预算 | 优化前 | 优化后 | 结论 |
|---|---|---|---|---|
| Windows x64 release exe | ≤ 10 MB | 17,099,776 B（17.1 MB） | **9,237,504 B（9.24 MB）** | 达标（余量约 0.76 MB） |
| Linux x86_64 AppImage | ≤ 8 MB | 11,364,856 B（11.4 MB） | **7,395,832 B（7.40 MB）** | 达标（余量约 0.60 MB），2026-10-31 WSL 本机实测 |
| 空闲内存（主窗口 + 托盘，Windows 工作集） | ≤ 40 MB | 未实测 | 待用户实测（流程见下） | 待实测 |

Linux ELF 原始体积：优化前 25,848,824 B（与 `dist/` 归档产物一致）→ 优化后 **13,402,224 B**（-48.2%）；
AppImage（squashfs/zstd）2026-10-31 在 WSL 本机（Ubuntu，cargo 1.99.1）用
`packaging/linux/appimage.sh` 对当前源码重打包实测：**7,395,832 B（7.40 MB）**，
较优化前 -34.9%，预算 ≤ 8 MB 达标（余量约 0.60 MB）；同产物 `--version` 冒烟通过（exit 0）。
CI 用同一脚本重打包归档待推送后复核（复测表中的 ELF 13,409,264 B 与本次重打包产物一致）。

## macOS 引导回归复测（2026-10-31，子任务 macos-bootstrap）

门控改动（共享 `platform/unsupported.rs`、build.rs 双层门控、设置页能力门控）之后的复测：

| 产物 | M12 定稿 | 本次复测 | 变化 |
|---|---|---|---|
| Windows x64 release exe | 9,237,504 B | **9,242,112 B（9.24 MB）** | +4,608 B（+0.05%），预算 ≤ 10 MB 仍达标 |
| Linux x86_64 ELF（WSL） | 13,402,224 B | **13,409,264 B** | +7,040 B（+0.05%），AppImage 预算口径不受影响 |

- 依赖图复核：`cargo tree` 0 命中 `webview / wry / tauri / electron / webkit / gtk`；
  Cargo.toml 无新增依赖，macOS 无 target 专属依赖（Windows 专属 `windows` / `winresource` 维持 target 门控）。
- 交叉编译冒烟：Windows 宿主 `cargo check --target aarch64-apple-darwin` 通过，无需 macOS SDK；
  build.rs 改为「宿主 cfg + CARGO_CFG_TARGET_OS」双层门控后，交叉检查时 winresource 的 windres 误告警消除。
- macOS 产物暂无 R15 预算口径（R5 只约束 Windows/Linux 不退化）；未签名 macOS tar.gz 体积由 CI 首跑记录。

## 优化前 / 优化后对比表

| 产物 | 优化前（B） | 优化后（B） | 变化 |
|---|---|---|---|
| Windows x64 release exe | 17,099,776 | 9,237,504 | -46.0% |
| Linux x86_64 ELF（WSL 构建） | 25,848,824 | 13,402,224 | -48.2% |
| 依赖图规模（Windows `cargo tree` 行数） | 679 | 658 | -21 |
| 依赖图规模（Linux `cargo tree` 行数） | 1050 | 1011 | -39 |

> `cargo tree` 行数为依赖节点出现次数（含重复出现），Windows 去重后实际 355 包；仅用于相对比较。

## 优化手段

1. **`[profile.release]` 调优**（无行为风险）：`opt-level = "z"`、`lto = "fat"`、
   `codegen-units = 1`、`panic = "abort"`、`strip = "symbols"`。
   已核实代码不依赖 `catch_unwind`；`panic = "abort"` 后崩溃直接退出，无 unwind 清理，
   对 CLI 与常驻 UI 均可接受。回滚方案：单独 revert 该配置块。
2. **Slint 特性裁剪**：`default-features = false` + 显式
   `["std", "backend-winit", "renderer-femtovg", "accessibility", "system-tray", "compat-1-18"]`。
   - `backend-winit` 在 Slint 1.18 内部展开为 `backend-winit-x11` + `backend-winit-wayland`，
     X11 与 Wayland 窗口能力未被裁掉（WSL 构建与 Linux `cargo tree` 已确认 x11rb / wayland-client 在图中）。
   - `system-tray` 必须保留：`ui/main.slint` 导出了 `SystemTrayIcon` 托盘组件，
     Slint 用该特性门控此元素。
   - `compat-1-18` 是 Slint 1.18 的强制前向兼容开关（空特性，不拉依赖），缺了直接编译失败。
   - `accessibility` 保留，未裁剪。
   - Slint default 还隐含 `renderer-software`（CPU 渲染回退），显式列表后不再引入，见下 A/B。
3. **`rfd` 后端**：`default-features = false, features = ["xdg-portal"]`。
   rfd 0.17 的 default 本就不含 GTK3；此改动的实际收益是去掉 rfd 自带的 Wayland 客户端栈，
   文件对话框统一走 xdg-desktop-portal；Windows 的 rfd 为原生实现，不受影响。rfd 子依赖图仅剩
   `libc / log / percent-encoding / pollster / raw-window-handle`。

## 渲染器 A/B 实测（femtovg vs software）

同条件对比（其余配置完全相同，仅切换 Slint 渲染器特性 / opt-level）：

| 变体 | Windows exe（B） | Linux ELF（B） |
|---|---|---|
| `opt-level="s"` + `renderer-femtovg` | 10,038,784 | 14,424,048 |
| `opt-level="s"` + `renderer-software` | 10,128,896 | 14,537,064 |
| `opt-level="z"` + `renderer-femtovg`（**定稿**） | **9,237,504** | **13,402,224** |
| `opt-level="z"` + `renderer-software` | 9,329,664 | 13,524,328 |

结论：**保留 femtovg（GPU 渲染），不切换**。两个平台上 femtovg 均比 software 渲染更小
（Windows 约 -90 KB、Linux 约 -113 KB），且 femtovg 是 Slint 桌面默认渲染路径、
布局画布拖拽走 GPU，无需为体积引入软件渲染的外观/流畅度回归风险。
software 渲染数据仅留作记录；若未来需要无 GPU 环境（linuxkms 等）可再评估。

## 依赖图复核

- `cargo tree`（Windows 658 行 / Linux 1011 行）中 0 命中
  `webview / wry / tauri / electron / webkit / gtk`：无 Web 运行时依赖，依赖图中无 GTK3。
- X11（x11rb）与 Wayland（wayland-client，经 winit）能力在 Linux 图中确认存在。
- `panic = "abort"` 生效于 release 产物；dev/test profile 不受影响。

## 内存实测流程（待用户执行）

代理禁止启动 GUI，空闲内存由用户按下述流程实测（目标：空闲工作集 ≤ 40 MB）：

1. 启动 `display-rig.exe`（正常双击或 `target\release\display-rig.exe`），打开主窗口，
   确认托盘图标已出现。
2. 等待约 30 秒（过渡动画与首次渲染完成后），打开任务管理器 → 详细信息 →
   找到 `display-rig.exe` → 记录「工作集(内存)」与「提交大小」。
3. 关闭主窗口（= 隐藏到托盘），再等 10 秒，重复记录一次（托盘常驻态）。
4. Linux 侧（可选）：启动后执行 `ps -o rss=,vsz= -C display-rig`，记录 RSS（KB）。

实测数字请回填到上文「预算与结论」表。

## 待真机 / CI 复核项

- [ ] **AppImage CI 归档复核**：本机已于 2026-10-31 重打包实测（7,395,832 B ≤ 8 MB，`--version` 冒烟 exit 0，
  见上文）；CI 用同一脚本对新产物重打包归档，待推送后核对体积与冒烟结果。
- [ ] **rfd xdg-portal 文件对话框**：在 Linux 真机（X11 与 Wayland 各一次）验证预设「导入/导出」
  对话框能正常打开、选择文件并返回（portal 路径替代了 rfd 默认的 Wayland 客户端实现，需确认桌面端 portal 服务表现）。
- [ ] **空闲内存实测**：按上文流程由用户执行并回填表格。
- [ ] **GUI 视觉冒烟**：`opt-level="z"` 下启动主窗口确认外观与交互正常（页签、画布拖拽、15 秒确认弹窗、托盘）。
- [ ] 中文 IME 人工验证（M8 遗留，与本里程碑无关，一并列出防遗漏）。
