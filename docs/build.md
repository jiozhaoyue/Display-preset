# Build & Packaging

## 前置条件

- Rust stable（实测 1.99；Slint 1.18 要求 1.70+）
- Windows 10/11：MSVC toolchain（`rustup default stable-msvc`）
- Linux（Debian/Ubuntu 系）：

```bash
sudo apt-get install -y build-essential pkg-config \
  libxkbcommon-dev libxkbcommon-x11-dev \
  libfontconfig1-dev libfreetype6-dev \
  libgl1-mesa-dev libwayland-dev
```

- macOS：Xcode Command Line Tools（`xcode-select --install`），无额外系统依赖。
  v1.1 为只读引导：可编译、可启动、能力矩阵如实；显示/触控功能见 `docs/known-limitations.md`。

## 构建

```bash
cargo build --release
```

产物：

- Windows：`target/release/display-rig.exe`
- Linux：`target/release/display-rig`
- macOS（aarch64，CI 产物）：`target/release/display-rig`

## 打包

### Windows

```powershell
iscc /DMyAppVersion=0.1.0 packaging\windows\display-rig.iss
```

生成 `dist/DisplayRig-v0.1.0-windows-x86_64-setup.exe`。
便携版可直接压缩 `target/release/display-rig.exe`、`NOTICE`、`LICENSE`、`docs/build.md`。

### Linux

```bash
cargo build --release
bash packaging/linux/package.sh 0.1.0
# 可选 AppImage（需要 curl + linuxdeploy）：
bash packaging/linux/appimage.sh 0.1.0
```

生成 `dist/DisplayRig-v0.1.0-linux-x86_64.tar.gz`（可选 `.AppImage`）。

### macOS

无本地打包脚本。CI `macos-latest`（aarch64）构建后打包**未签名**的便携
`dist/DisplayRig-macos-aarch64.tar.gz` 并上传为 artifact；**不做 dmg、codesign
或公证**（没有开发者账号与签名基础设施，签名应用反而会增加分发门槛）。下载后
首次运行需在系统设置中放行 Gatekeeper（`xattr -d com.apple.quarantine` 或右键打开）。

### CI

`.github/workflows/ci.yml` 在 Windows + Ubuntu + macOS 上执行：

- `cargo fmt --all -- --check`
- `cargo clippy --all-targets -- -D warnings`
- `cargo test --all`
- `cargo build --release`
- 上传 Windows zip / Linux tar.gz / macOS（未签名 aarch64）tar.gz
- macOS job 额外执行只读 CLI 冒烟：`--version`、`--capabilities --json`

## 平台能力矩阵

| 平台 | 显示管理 | 触控绑定 | 备注 |
|---|---|---|---|
| Windows 10/11 | 全量 | 全量（Digimon） | 写绑定需要管理员；会重启 HID 设备 |
| Linux X11 | 全量 | 全量（xinput） | 注销后需重新应用 |
| KDE Wayland | 全量 | 全量（KWin D-Bus） | 注销后 KWin 重置 `outputName` |
| GNOME Wayland | 全量 | 全量（GSettings） | 需要显示器 EDID 三元组 |
| Sway | 全量 | 全量（`map_to_output`） | 主屏只读 |
| Hyprland | 全量 | 全局（`input:touchdevice:output`） | 无 primary 概念；多触控设备受限 |
| 其他 Wayland 桌面 | 只读/不支持 | 不支持 | `--capabilities` 会说明 |
| macOS | v1.1 只读引导：不支持（CoreGraphics 留待后续决策） | 不支持 | 能力矩阵如实；写操作返回退出码 3 |

## 已知限制

- Wayland 各合成器 API 差异大；`--capabilities` 是唯一可信的能力来源。
- GNOME 触控映射按 `vendor:product` 存储；显示器 vendor/product/serial 必须可用。
- KDE 注销后会重置 `outputName`；应用通过拓扑变化监听重新应用。
- Hyprland 的触控 output 是全局设置，多触控设备会互相覆盖。
- Windows 触控绑定/解绑需要管理员权限，且会短暂重启 HID 设备。
- 全局热键：Windows 已实现；X11 / Wayland 尚未实现；macOS 不支持。
- 真实硬件冒烟仍需在对应桌面环境逐项执行；单元测试不替代真机验证。

## 许可证与归属

- 项目：MIT，见 `LICENSE`。
- UI：Slint 1.18，Royalty-Free 2.0；归属显示在应用「设置」页。
- 基线：TouchBind（MIT），原始许可证见 `legacy/touchbind/LICENSE`，整体归属见 `NOTICE`。
