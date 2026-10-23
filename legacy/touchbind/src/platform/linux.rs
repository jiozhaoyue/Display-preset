//! Linux 平台:X11 用 xrandr(旋转)+ xinput(触控映射);Wayland 尽力 kscreen-doctor。
//! 通过子进程封装,不依赖任何 Web 技术。

use std::process::Command;

use super::{Platform, PlatformError, Result};
use crate::state::{DisplayInfo, DisplayMode, TouchInfo};

pub struct LinuxPlatform {
    wayland: bool,
}

fn run(cmd: &str, args: &[&str]) -> Result<String> {
    let out = Command::new(cmd)
        .args(args)
        .output()
        .map_err(|e| PlatformError(format!("{cmd} 不可用: {e}")))?;
    if !out.status.success() {
        return Err(PlatformError(format!(
            "{cmd} {:?} 失败: {}",
            args,
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn have(cmd: &str) -> bool {
    Command::new("which")
        .arg(cmd)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

impl LinuxPlatform {
    pub fn new() -> Self {
        let wayland = std::env::var("WAYLAND_DISPLAY")
            .map(|v| !v.is_empty())
            .unwrap_or(false)
            || std::env::var("XDG_SESSION_TYPE")
                .map(|v| v.eq_ignore_ascii_case("wayland"))
                .unwrap_or(false);
        LinuxPlatform { wayland }
    }

    fn ensure_x11(&self, what: &str) -> Result<()> {
        if self.wayland {
            return Err(PlatformError(format!(
                "当前是 Wayland 会话,{what} 需要 X11。建议:使用桌面自带显示设置(GNOME 触控自动跟随显示器;KDE 可用 kscreen-doctor)。"
            )));
        }
        Ok(())
    }
}

impl Default for LinuxPlatform {
    fn default() -> Self {
        Self::new()
    }
}

/// xrandr 输出解析:`HDMI-1 connected 1920x1080+0+0 ...` / `eDP-1 connected primary 3840x2160+2160+0`
fn parse_xrandr(text: &str) -> Vec<DisplayInfo> {
    let mut out = Vec::new();
    for line in text.lines() {
        let Some(idx) = line.find(" connected") else {
            continue;
        };
        let name = line[..idx].to_string();
        let primary = line[idx..].contains("primary");
        // 形如 1920x1080+0+0 (normal left inverted right) 或 1920x1080+i+
        let mut w = 0;
        let mut h = 0;
        let mut px = 0;
        let mut py = 0;
        let mut rotation = 0u32;
        for token in line.split_whitespace() {
            if let Some(xpos) = token.find('+') {
                if token[..xpos].contains('x') {
                    let (wh, pos) = token.split_at(xpos);
                    if let Some((wv, hv)) = wh.split_once('x') {
                        if let (Ok(wv), Ok(hv)) = (wv.parse::<i32>(), hv.parse::<i32>()) {
                            w = wv;
                            h = hv;
                            let mut it = pos.split('+');
                            it.next(); // 空
                            px = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                            py = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                        }
                    }
                }
            }
            if token == "left" {
                rotation = 90;
            } else if token == "inverted" {
                rotation = 180;
            } else if token == "right" {
                rotation = 270;
            }
        }
        if w > 0 {
            out.push(DisplayInfo {
                gdi_name: name,
                iface_path: String::new(),
                edid_name: String::new(), // xrandr --verbose 才有 EDID 名;此处用输出名
                w,
                h,
                refresh: 0,
                pos: (px, py),
                rotation,
                primary,
                scale_percent: 100,
            });
        }
    }
    out
}

fn xrandr_rotation(rotation: u32) -> &'static str {
    match rotation {
        90 => "left",
        180 => "inverted",
        270 => "right",
        _ => "normal",
    }
}

/// 从 `xrandr --query` 输出提取指定输出名下的可用模式(分辨率 + 刷新率),
/// 按 (w,h,refresh) 去重升序。尽力解析两种常见格式:
/// - 旧版:  `  1920x1080     60.00*+  59.94    50.00`
/// - 新版:  `  1920x1080 (0x1f) 148.500MHz -HSync +VSync *current +preferred`
/// 刷新率取整数值(59.94 → 60),带宽 token(以 MHz 结尾)不参与。
fn parse_modes_for_output(text: &str, output: &str) -> Vec<DisplayMode> {
    let mut out = Vec::new();
    // 定位目标输出的段:输出头行("X connected ...")之间即该输出的模式区
    let mut in_section = false;
    for line in text.lines() {
        let is_header = line
            .find(" connected")
            .or_else(|| line.find(" disconnected"))
            .is_some();
        if is_header {
            in_section = line.starts_with(output)
                && line[output.len()..].starts_with(|c: char| c.is_whitespace());
            continue;
        }
        if !in_section {
            continue;
        }
        // 模式行以空白 + `WxH` 开头
        let trimmed = line.trim_start();
        if !trimmed.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let Some(space) = trimmed.find(|c: char| c.is_whitespace()) else {
            continue;
        };
        let Some((w, h)) = trimmed[..space].split_once('x') else {
            continue;
        };
        let (Ok(w), Ok(h)) = (w.parse::<i32>(), h.parse::<i32>()) else {
            continue;
        };
        // 收集该行剩余 token 中的刷新率
        for token in trimmed[space..].split_whitespace() {
            if token.ends_with("MHz") {
                continue; // 像素时钟(带宽),不是刷新率
            }
            // 取 token 的数值前缀(容忍 "60.00*+" / "60.00i" 等后缀)
            let num: String = token
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if let Ok(hz) = num.parse::<f64>() {
                if (10.0..=500.0).contains(&hz) {
                    out.push(DisplayMode {
                        w,
                        h,
                        refresh: hz.round() as u32,
                    });
                }
            }
        }
    }
    out.sort_by_key(|m| (m.w, m.h, m.refresh));
    out.dedup();
    out
}

impl Platform for LinuxPlatform {
    fn list_displays(&self) -> Result<Vec<DisplayInfo>> {
        let text = run("xrandr", &["--query"])?;
        Ok(parse_xrandr(&text))
    }

    fn set_rotation(&self, gdi: &str, rotation: u32) -> Result<()> {
        self.ensure_x11("旋转")?;
        if let Some(doctor) = self.kscreen_rotate(gdi, rotation)? {
            if doctor {
                return Ok(());
            }
        }
        run(
            "xrandr",
            &["--output", gdi, "--rotate", xrandr_rotation(rotation)],
        )?;
        Ok(())
    }

    // ---------- 显示器管理扩展(v0.2):xrandr 尽力实现 ----------
    // 缩放:X11 无公开的每输出 DPI 档位接口 → 用 trait 默认 Ok(None)(UI 只读降级)。

    fn list_modes(&self, gdi: &str) -> Result<Vec<DisplayMode>> {
        let text = run("xrandr", &["--query"])?;
        let modes = parse_modes_for_output(&text, gdi);
        if modes.is_empty() {
            return Err(PlatformError(format!(
                "xrandr 输出中未找到 {gdi} 的可用模式(输出不在线或名称不符)"
            )));
        }
        Ok(modes)
    }

    fn set_mode(&self, gdi: &str, mode: &DisplayMode) -> Result<()> {
        self.ensure_x11("设置分辨率")?;
        let mode_name = format!("{}x{}", mode.w, mode.h);
        if mode.refresh > 0 {
            let rate = mode.refresh.to_string();
            run(
                "xrandr",
                &["--output", gdi, "--mode", &mode_name, "--rate", &rate],
            )?;
        } else {
            run("xrandr", &["--output", gdi, "--mode", &mode_name])?;
        }
        Ok(())
    }

    fn apply_layout(&self, positions: &[(String, (i32, i32))]) -> Result<()> {
        self.ensure_x11("调整排列")?;
        if positions.is_empty() {
            return Ok(());
        }
        // 一次 xrandr 调用携带全部 --output/--pos,保证原子应用
        let mut args: Vec<&str> = Vec::new();
        let owned: Vec<(String, String)> = positions
            .iter()
            .map(|(gdi, (x, y))| (gdi.clone(), format!("{x}x{y}")))
            .collect();
        for (gdi, pos) in &owned {
            args.extend(["--output", gdi.as_str(), "--pos", pos.as_str()]);
        }
        run("xrandr", &args)?;
        Ok(())
    }

    fn set_primary(&self, gdi: &str) -> Result<()> {
        self.ensure_x11("设置主屏")?;
        // X11 主屏 = 位于 (0,0) 的输出;--primary 打标志,--pos 0x0 移动原点
        run("xrandr", &["--output", gdi, "--primary", "--pos", "0x0"])?;
        Ok(())
    }

    fn list_touch(&self) -> Result<Vec<TouchInfo>> {
        let text = run("xinput", &["list", "--name-only"])?;
        let mut out = Vec::new();
        for line in text.lines() {
            let name = line.trim();
            if name.is_empty() {
                continue;
            }
            if !name.to_ascii_lowercase().contains("touch") {
                continue;
            }
            let id = xinput_id_by_name(name);
            let current = id
                .as_deref()
                .and_then(|id| xinput_mapped_output(id).ok())
                .flatten();
            out.push(TouchInfo {
                interface_path: String::new(),
                vid_pid: String::new(),
                product: name.to_string(),
                current_display: current,
                digimon_value: None,
            });
        }
        Ok(out)
    }

    fn bind_touch(&self, iface: &str, monitor_iface: &str) -> Result<()> {
        self.ensure_x11("触控绑定")?;
        // iface 在 Linux 侧承载 xinput 设备名或 id
        let target = monitor_iface;
        run("xinput", &["map-to-output", iface, target])?;
        Ok(())
    }

    fn unbind_touch(&self, _iface: &str) -> Result<()> {
        Err(PlatformError(
            "X11 下无法直接解绑(可用 map-to-output 绑到别的屏)".to_string(),
        ))
    }

    fn launch_wizard(&self) -> Result<()> {
        Err(PlatformError("Linux 无系统绑定向导".to_string()))
    }

    fn is_elevated(&self) -> bool {
        std::env::var("EUID").map(|v| v == "0").unwrap_or(false) || nix_like_geteuid() == 0
    }

    fn supports_touch_binding(&self) -> bool {
        have("xinput") && !self.wayland
    }
}

impl LinuxPlatform {
    /// KDE Wayland:kscreen-doctor output.<name>.rotation.<left|right|inverted|none>
    fn kscreen_rotate(&self, gdi: &str, rotation: u32) -> Result<Option<bool>> {
        if !self.wayland || !have("kscreen-doctor") {
            return Ok(None);
        }
        let r = match rotation {
            90 => "left",
            180 => "inverted",
            270 => "right",
            _ => "none",
        };
        let arg = format!("output.{gdi}.rotation.{r}");
        run("kscreen-doctor", &[&arg])?;
        Ok(Some(true))
    }
}

fn nix_like_geteuid() -> u32 {
    // 无外部 crate 的折中:通过 id -u 查询
    Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok())
        .unwrap_or(1000)
}

fn xinput_id_by_name(name: &str) -> Option<String> {
    let text = Command::new("xinput")
        .arg("list")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())?;
    for line in text.lines() {
        if line.contains(name) {
            if let Some(pos) = line.find("id=") {
                let rest = &line[pos + 3..];
                let id: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                if !id.is_empty() {
                    return Some(id);
                }
            }
        }
    }
    None
}

fn xinput_mapped_output(id: &str) -> Result<Option<String>> {
    // xinput list-props "Coordinate Transformation Matrix" 默认 1 0 0 0 1 0 0 0 1(整桌)
    let out = run("xinput", &["list-props", id])?;
    for line in out.lines() {
        if line.contains("Coordinate Transformation Matrix") {
            let m: Vec<&str> = line
                .split(':')
                .nth(1)
                .map(|s| s.split(',').map(str::trim).collect())
                .unwrap_or_default();
            let identity = ["1.000000", "0.000000", "0.000000", "0.000000", "1.000000"];
            let _ = (m, identity);
            return Ok(None); // 无法可靠还原映射目标;保守返回 None
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 混合新旧两种 xrandr 模式行格式;另一个输出(DP-1)的模式不得串入。
    const QUERY: &str = "\
Screen 0: minimum 320 x 200, current 5760 x 2160, maximum 16384 x 16384
HDMI-1 connected primary 3840x2160+0+0 (normal left inverted right) 600mm x 340mm
   3840x2160 (0x1f) 533.000MHz -HSync +VSync *current +preferred
   3840x2160 (0x1e) 594.000MHz +HSync -VSync  60.00
   2560x1440     59.95*+  143.99
   1920x1080     60.00*+  59.94    50.00    60.05i
DP-1 connected 1920x1080+3840+0 (normal left inverted right) 480mm x 270mm
   1920x1080     60.00*+
";

    #[test]
    fn parse_modes_for_output_extracts_sorted_unique() {
        let modes = parse_modes_for_output(QUERY, "HDMI-1");
        // 旧格式 "60.00*+" → 60;小数刷新率取整(59.95 → 60,143.99 → 144);
        // 隔行 60.05i 取整为 60(与 60.00 去重合并);MHz 带宽不当作刷新率;
        // 新格式行仅携带一个刷新率 token(3840x2160 → 60)
        assert_eq!(
            modes,
            vec![
                DisplayMode {
                    w: 1920,
                    h: 1080,
                    refresh: 50
                },
                DisplayMode {
                    w: 1920,
                    h: 1080,
                    refresh: 60
                },
                DisplayMode {
                    w: 2560,
                    h: 1440,
                    refresh: 60
                },
                DisplayMode {
                    w: 2560,
                    h: 1440,
                    refresh: 144
                },
                DisplayMode {
                    w: 3840,
                    h: 2160,
                    refresh: 60
                },
            ]
        );
    }

    #[test]
    fn parse_modes_for_output_isolates_other_outputs() {
        // DP-1 段只有自己的模式
        let modes = parse_modes_for_output(QUERY, "DP-1");
        assert_eq!(
            modes,
            vec![DisplayMode {
                w: 1920,
                h: 1080,
                refresh: 60
            }]
        );
        // 输出名不得前缀误匹配(DP-1 与假想的 DP-1-1)
        let text = "DP-1 connected 1920x1080+0+0\n   1920x1080     60.00\nDP-1-2 connected 1280x720+1920+0\n   1280x720     60.00\n";
        assert_eq!(
            parse_modes_for_output(text, "DP-1"),
            vec![DisplayMode {
                w: 1920,
                h: 1080,
                refresh: 60
            }]
        );
        // 不存在的输出 → 空
        assert!(parse_modes_for_output(QUERY, "eDP-1").is_empty());
    }
}
