# Display Rig

Native cross-platform touchscreen-to-display binding, screen rotation, and display preset manager.

Built in Rust + Slint with zero WebView, Electron, Tauri, HTML/CSS, or JavaScript.

## Highlights

- **Ultra-low RAM daemon (`--tray`)**: Background tray service runs without initializing Slint/OpenGL, keeping resident RAM well under **20 MB** (typically < 10 MB on Linux). Opening the UI spawns an on-demand `--gui` window that exits cleanly when closed, returning 100% of graphics memory to the OS.
- **Touchscreen Binding**: Windows Digimon registry, Linux X11 (`xinput`), KDE Plasma 6 Wayland (KWin D-Bus), GNOME 45+ Wayland (GSettings), Sway, and Hyprland.
- **Display Rotation & Presets**: Modes, refresh rates, rotation (`0°`/`90°`/`180°`/`270°`), scaling, layout, primary monitor, and 15-second confirmation with automatic rollback.
- **Auto-Repair & Autostart**: Monitors topology changes and reapplies drifted touch bindings; supports `systemd --user`, XDG autostart, and Windows Task Scheduler (`--tray`).
- **Full CLI**: Every read and write operation is scriptable with stable exit codes and `--json` output.

## Platform Support

| Platform | Display & Rotation | Touch Binding |
|---|---|---|
| Windows 10/11 | Full | Full (Digimon, elevated) |
| Linux X11 | Full | Full (`xinput`) |
| KDE Plasma 6 Wayland | Full (`kscreen-doctor`) | Full (KWin D-Bus) |
| GNOME 45+ Wayland | Full | Full (GSettings) |
| Sway | Full | Full (`map_to_output`) |
| Hyprland | Full | Global (`input:touchdevice:output`) |
| macOS | Read-only bootstrap | Unsupported |

## Usage

```bash
# Start lightweight tray daemon (<20 MB RAM)
display-rig --tray

# Open GUI window (auto-starts --tray daemon on Linux)
display-rig

# CLI queries & actions
display-rig --list --json
display-rig --touch-list --json
display-rig --rotate DP-1 90
display-rig --touch-bind "Touchscreen" HDMI-A-1
display-rig --preset save desk
display-rig --preset apply desk
```

## Packaging & Installation

- **GitHub Releases**: Prebuilt binaries for Windows (`.zip` / Inno Setup `.exe`), Linux (`.tar.gz` / `.AppImage`), and macOS (`.tar.gz`).
- **Arch Linux / CachyOS**: `packaging/arch/PKGBUILD` + `systemd --user` unit (`systemctl --user enable --now display-rig.service`).
- **Windows Scoop**: `packaging/scoop/display-rig.json`.
- **Homebrew**: `packaging/homebrew/display-rig.rb`.

## License

MIT — see [LICENSE](LICENSE) and [NOTICE](NOTICE).
