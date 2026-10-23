//! 命令行接口:全部写操作都可脚本化,退出码稳定。
//!
//! 退出码:`0` 成功;`2` 参数错误;`3` 平台不支持;`4` 目标不存在;
//! `5` 权限不足;`6` 平台命令失败;`7` 超时/已回滚。

use std::path::Path;

use serde::Deserialize;

use crate::app;
use crate::core::error::{CoreError, Result};
use crate::core::model::{Display, DisplayId, Mode, Rotation, TouchDevice, TouchDeviceId};
use crate::core::touch::{self, RepairAction};
use crate::platform::{platform, Platform};
use crate::store::Store;

#[derive(Debug, Deserialize)]
struct LayoutEntry {
    connector: String,
    x: i32,
    y: i32,
}

pub fn version_line() -> String {
    format!("display-rig {}", env!("CARGO_PKG_VERSION"))
}

pub fn run(args: &[String]) -> Result<()> {
    let json = args.iter().any(|argument| argument == "--json");
    let filtered: Vec<&str> = args
        .iter()
        .skip(1)
        .map(String::as_str)
        .filter(|argument| *argument != "--json")
        .collect();
    let Some(command) = filtered.first().copied() else {
        return Err(CoreError::Invalid("缺少命令;使用 --help 查看用法".into()));
    };
    let rest = &filtered[1..];

    match command {
        "--version" | "-V" => {
            println!("{}", version_line());
            Ok(())
        }
        "--help" | "-h" => {
            print_help();
            Ok(())
        }
        "--capabilities" => print_capabilities(json),
        "--list" => print_displays(json),
        "--touch-list" => print_touches(json),
        "--modes" => {
            let query = required(rest, 0, "--modes <display>")?;
            print_modes(query, json)
        }
        "--mode" => {
            let query = required(rest, 0, "--mode <display> <WxH@Hz>")?;
            let spec = required(rest, 1, "--mode <display> <WxH@Hz>")?;
            let mode = parse_mode_spec(spec)?;
            let platform = platform();
            let display = find_display(platform.as_ref(), query)?;
            platform.set_mode(&display.id, &mode)?;
            ok(json, "模式已设置");
            Ok(())
        }
        "--rotate" => {
            let query = required(rest, 0, "--rotate <display> <0|90|180|270>")?;
            let degrees = required(rest, 1, "--rotate <display> <0|90|180|270>")?;
            let degrees: u32 = degrees
                .parse()
                .map_err(|_| CoreError::Invalid(format!("非法角度 {degrees}")))?;
            let rotation = Rotation::from_degrees(degrees)
                .ok_or_else(|| CoreError::Invalid("角度必须是 0/90/180/270".to_string()))?;
            let platform = platform();
            let display = find_display(platform.as_ref(), query)?;
            platform.set_rotation(&display.id, rotation)?;
            ok(json, "旋转已设置");
            Ok(())
        }
        "--scale" => {
            let query = required(rest, 0, "--scale <display> <factor>")?;
            let factor = required(rest, 1, "--scale <display> <factor>")?;
            let factor: f32 = factor
                .parse()
                .map_err(|_| CoreError::Invalid(format!("非法缩放倍率 {factor}")))?;
            let platform = platform();
            let display = find_display(platform.as_ref(), query)?;
            platform.set_scale(&display.id, factor)?;
            ok(json, "缩放已设置");
            Ok(())
        }
        "--primary" => {
            let query = required(rest, 0, "--primary <display>")?;
            let platform = platform();
            let display = find_display(platform.as_ref(), query)?;
            platform.set_primary(&display.id)?;
            ok(json, "主屏已设置");
            Ok(())
        }
        "--layout" => {
            let input = required(rest, 0, "--layout '<json>'")?;
            apply_layout(input, json)
        }
        "--touch-bind" => {
            let device_query = required(rest, 0, "--touch-bind <device> <display>")?;
            let display_query = required(rest, 1, "--touch-bind <device> <display>")?;
            let platform = platform();
            let device = find_touch(platform.as_ref(), device_query)?;
            let display = find_display(platform.as_ref(), display_query)?;
            platform.bind_touch(&device.id, &display.id)?;
            ok(json, "触控已绑定");
            Ok(())
        }
        "--touch-unbind" => {
            let query = required(rest, 0, "--touch-unbind <device>")?;
            let platform = platform();
            let device = find_touch(platform.as_ref(), query)?;
            platform.unbind_touch(&device.id)?;
            ok(json, "触控已解绑");
            Ok(())
        }
        "--repair" => repair(json),
        "--preset" => preset(rest, json),
        "--export" => {
            let file = required(rest, 0, "--export <file>")?;
            let store = Store::new();
            let presets = store.load_presets().map_err(CoreError::Invalid)?;
            store
                .export_presets(&presets, Path::new(file))
                .map_err(CoreError::Invalid)?;
            ok(json, "预设已导出");
            Ok(())
        }
        "--import" => {
            let file = required(rest, 0, "--import <file>")?;
            import_presets(file, json)
        }
        other => Err(CoreError::Invalid(format!("未知命令 {other}"))),
    }
}

pub fn report_error(error: &CoreError, json: bool) {
    if json {
        eprintln!(
            "{}",
            serde_json::json!({
                "ok": false,
                "error": error.to_string(),
                "exit_code": error.exit_code(),
            })
        );
    } else {
        eprintln!("{error}");
    }
}

fn print_help() {
    println!(
        "\
Display Rig CLI

  --version
  --capabilities [--json]
  --list [--json]
  --touch-list [--json]
  --modes <display> [--json]
  --mode <display> <WxH@Hz>
  --rotate <display> <0|90|180|270>
  --scale <display> <factor>
  --primary <display>
  --layout '<json>'          e.g. '[{{\"connector\":\"HDMI-1\",\"x\":0,\"y\":0}}]'
  --touch-bind <device> <display>
  --touch-unbind <device>
  --repair                   replay the first preset's touch mappings
  --preset <apply|save> <name>
  --export <file>
  --import <file>

  --json                     machine-readable output"
    );
}

fn required<'a>(rest: &'a [&str], index: usize, usage: &str) -> Result<&'a str> {
    rest.get(index)
        .copied()
        .ok_or_else(|| CoreError::Invalid(format!("用法: {usage}")))
}

fn ok(json: bool, message: &str) {
    if json {
        println!("{{\"ok\":true}}");
    } else {
        println!("{message}");
    }
}

fn print_json<T: serde::Serialize>(value: &T) -> Result<()> {
    println!(
        "{}",
        serde_json::to_string_pretty(value)
            .map_err(|error| CoreError::Invalid(format!("无法序列化: {error}")))?
    );
    Ok(())
}

fn print_capabilities(json: bool) -> Result<()> {
    let capabilities = platform().capabilities();
    if json {
        print_json(&capabilities)
    } else {
        println!("{capabilities:#?}");
        Ok(())
    }
}

fn print_displays(json: bool) -> Result<()> {
    let displays = platform().list_displays()?;
    if json {
        return print_json(&displays);
    }

    for display in displays {
        let mode = display
            .current_mode
            .as_ref()
            .map(|mode| {
                format!(
                    "{}x{}@{}",
                    mode.width,
                    mode.height,
                    mode.refresh_hz.round() as u32
                )
            })
            .unwrap_or_else(|| "—".to_string());
        println!(
            "{} ({})  {}  rot={}°  scale={:.2}{}",
            display.name,
            display.id.connector,
            mode,
            display.rotation.degrees(),
            display.scale,
            if display.primary { "  primary" } else { "" }
        );
    }
    Ok(())
}

fn print_touches(json: bool) -> Result<()> {
    let touches = platform().list_touch()?;
    if json {
        return print_json(&touches);
    }

    for device in touches {
        let bound = device
            .bound_display
            .as_ref()
            .map(|display| display.connector.as_str())
            .unwrap_or("—");
        println!(
            "{}  {}:{}  bound={}{}",
            device.id.name,
            device.id.vendor_id,
            device.id.product_id,
            bound,
            if device.pending_verify {
                "  pending"
            } else {
                ""
            }
        );
    }
    Ok(())
}

fn print_modes(query: &str, json: bool) -> Result<()> {
    let platform = platform();
    let display = find_display(platform.as_ref(), query)?;
    let modes = platform.list_modes(&display.id)?;
    if json {
        return print_json(&modes);
    }
    for mode in modes {
        println!(
            "{}x{}@{}",
            mode.width,
            mode.height,
            mode.refresh_hz.round() as u32
        );
    }
    Ok(())
}

fn find_display(platform: &dyn Platform, query: &str) -> Result<Display> {
    let lower = query.to_ascii_lowercase();
    platform
        .list_displays()?
        .into_iter()
        .find(|display| {
            display.id.connector.eq_ignore_ascii_case(query)
                || display.name.to_ascii_lowercase() == lower
        })
        .ok_or_else(|| CoreError::NotFound(format!("显示器 {query}")))
}

fn find_touch(platform: &dyn Platform, query: &str) -> Result<TouchDevice> {
    let lower = query.to_ascii_lowercase();
    platform
        .list_touch()?
        .into_iter()
        .find(|device| {
            device.id.name.to_ascii_lowercase() == lower
                || format!("{}:{}", device.id.vendor_id, device.id.product_id) == lower
                || device.id.path.as_deref() == Some(query)
        })
        .ok_or_else(|| CoreError::NotFound(format!("触控设备 {query}")))
}

fn parse_mode_spec(spec: &str) -> Result<Mode> {
    let (size, refresh) = match spec.split_once('@') {
        Some((size, refresh)) => (
            size,
            refresh
                .parse::<f32>()
                .map_err(|_| CoreError::Invalid(format!("非法刷新率 {refresh}")))?,
        ),
        None => (spec, 0.0),
    };
    let (width, height) = size
        .split_once('x')
        .ok_or_else(|| CoreError::Invalid(format!("非法模式 {spec}")))?;
    Ok(Mode::new(
        width
            .parse()
            .map_err(|_| CoreError::Invalid(format!("非法宽度 {width}")))?,
        height
            .parse()
            .map_err(|_| CoreError::Invalid(format!("非法高度 {height}")))?,
        refresh,
    ))
}

fn apply_layout(input: &str, json: bool) -> Result<()> {
    let entries: Vec<LayoutEntry> = serde_json::from_str(input)
        .map_err(|error| CoreError::Invalid(format!("非法布局 JSON: {error}")))?;
    let platform = platform();
    let displays = platform.list_displays()?;
    let mut positions = Vec::new();

    for entry in entries {
        let display = displays
            .iter()
            .find(|display| {
                display.id.connector.eq_ignore_ascii_case(&entry.connector)
                    || display.name == entry.connector
            })
            .ok_or_else(|| CoreError::NotFound(entry.connector.clone()))?;
        positions.push((display.id.clone(), (entry.x, entry.y)));
    }

    platform.apply_layout(&positions)?;
    ok(json, "布局已应用");
    Ok(())
}

fn preset(rest: &[&str], json: bool) -> Result<()> {
    let action = required(rest, 0, "--preset <apply|save> <name>")?;
    let name = required(rest, 1, "--preset <apply|save> <name>")?;
    let store = Store::new();
    let mut presets = store.load_presets().map_err(CoreError::Invalid)?;

    match action {
        "save" => {
            let preset = app::capture_preset(platform().as_ref(), name)?;
            if let Some(existing) = presets.iter_mut().find(|candidate| candidate.name == name) {
                *existing = preset;
            } else {
                presets.push(preset);
            }
            store.save_presets(&presets).map_err(CoreError::Invalid)?;
            ok(json, &format!("已保存预设「{name}」"));
            Ok(())
        }
        "apply" => {
            let preset = presets
                .into_iter()
                .find(|candidate| candidate.name == name)
                .ok_or_else(|| CoreError::NotFound(format!("预设 {name}")))?;
            app::apply_preset_on(platform().as_ref(), &preset)?;
            // 记录最近应用的预设,供 GUI 下次启动/登录重放触控绑定。
            let mut config = store.load_config().map_err(CoreError::Invalid)?;
            config.last_preset = Some(preset.name.clone());
            store.save_config(&config).map_err(CoreError::Invalid)?;
            ok(json, &format!("已应用预设「{name}」"));
            Ok(())
        }
        other => Err(CoreError::Invalid(format!(
            "--preset 只支持 apply|save,收到 {other}"
        ))),
    }
}

fn import_presets(file: &str, json: bool) -> Result<()> {
    let store = Store::new();
    let imported = store
        .import_presets(Path::new(file))
        .map_err(CoreError::Invalid)?;
    let mut presets = store.load_presets().map_err(CoreError::Invalid)?;

    for preset in imported {
        if let Some(existing) = presets
            .iter_mut()
            .find(|candidate| candidate.name == preset.name)
        {
            *existing = preset;
        } else {
            presets.push(preset);
        }
    }

    store.save_presets(&presets).map_err(CoreError::Invalid)?;
    ok(json, "预设已导入");
    Ok(())
}

fn repair(json: bool) -> Result<()> {
    let store = Store::new();
    let presets = store.load_presets().map_err(CoreError::Invalid)?;
    let Some(preset) = presets.first() else {
        return Err(CoreError::NotFound("没有预设可作为修复目标".to_string()));
    };

    let expected: Vec<(TouchDeviceId, DisplayId)> = preset
        .touch
        .iter()
        .map(|target| (target.device.clone(), target.display.clone()))
        .collect();
    let platform = platform();
    let touches = platform.list_touch()?;
    let supported = platform.capabilities().touch_binding.can_write();
    let mut repaired = 0usize;

    for action in touch::plan_repairs(&touches, &expected, supported) {
        let RepairAction::Bind { device, display } = action;
        platform.bind_touch(&device, &display)?;
        repaired += 1;
    }

    if json {
        println!("{{\"repaired\":{repaired}}}");
    } else {
        println!("已修复 {repaired} 个触控绑定");
    }
    Ok(())
}
