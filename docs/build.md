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

## 构建

```bash
cargo build --release
```

产物：

- Windows：`target/release/display-rig.exe`
- Linux：`target/release/display-rig`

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

### CI

`.github/workflows/ci.yml` 在 Windows + Ubuntu 上执行：

- `cargo fmt --all -- --check`
- `cargo clippy --all-targets -- -D warnings`
- `cargo test --all`
- `cargo build --release`
- 上传 Windows zip / Linux tar.gz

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
| macOS | 不在 v1 | 不支持 | 无公开的触控→显示器绑定 API |

## 已知限制

- Wayland 各合成器 API 差异大；`--capabilities` 是唯一可信的能力来源。
- GNOME 触控映射按 `vendor:product` 存储；显示器 vendor/product/serial 必须可用。
- KDE 注销后会重置 `outputName`；应用通过拓扑变化监听重新应用。
- Hyprland 的触控 output 是全局设置，多触控设备会互相覆盖。
- Windows 触控绑定/解绑需要管理员权限，且会短暂重启 HID 设备。
- 全局热键：Windows 已实现；X11 / Wayland 尚未实现。
- 真实硬件冒烟仍需在对应桌面环境逐项执行；单元测试不替代真机验证。

## 许可证与归属

- 项目：MIT，见 `LICENSE`。
- UI：Slint 1.18，Royalty-Free 2.0；归属显示在应用「设置」页。
- 基线：TouchBind（MIT），原始许可证见 `legacy/touchbind/LICENSE`，整体归属见 `NOTICE`。
