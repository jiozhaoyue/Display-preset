//! CLI 模式:`--list` / `--check` / `--repair` / `--rotate` / `--export` / `--import`
//! / `--profile` / `--profile-save`,以及显示器管理扩展
//! `--modes` / `--mode` / `--scale` / `--set-primary` / `--set-name`,
//! `--json` 为机器可读输出。
//! GUI 子系统下通过 AttachConsole 输出到父控制台。
//!
//! 注意:CLI 进程不跑 worker,所有平台操作直接调 `Platform` trait。

use std::path::Path;

use serde::Serialize;

use crate::logging;
use crate::platform::Platform;
use crate::repair;
use crate::state::{friendly_display_name, DisplayInfo, DisplayMode, TouchInfo};
use crate::store::{self, Settings};

pub fn is_cli_mode(args: &[String]) -> bool {
    args.iter().any(|a| {
        matches!(
            a.as_str(),
            "--list"
                | "--check"
                | "--repair"
                | "--rotate"
                | "--export"
                | "--import"
                | "--profile"
                | "--profile-save"
                | "--modes"
                | "--mode"
                | "--scale"
                | "--set-primary"
                | "--set-name"
                | "--json"
                | "--help"
                | "-h"
                | "--version"
                | "-V"
        )
    })
}

pub fn usage() -> String {
    "TouchBind — 触控绑定与多显示器管理

用法:
  touchbind --list                        列出显示器与触控设备及其绑定状态
  touchbind --check                       只读校验(exit code: 0=正常, 1=异常)
  touchbind --repair                      按触控档案重放绑定(需要管理员)
  touchbind --rotate \"<屏>\" <角度>        旋转指定显示器(0/90/180/270)
  touchbind --modes \"<屏>\"                列出该显示器可用模式(标注当前模式)
  touchbind --mode \"<屏>\" <WxH>[@Hz]      应用分辨率/刷新率(如 2560x1440@120)
  touchbind --scale \"<屏>\" <%>            设置缩放档位(需为系统支持档位,如 150)
  touchbind --set-primary \"<屏>\"          设为主显示器
  touchbind --set-name \"<屏>\" <名称>      设置自定义名(空名称 = 清除;按 EDID 记忆)
  touchbind --export <file.json>          导出配置(方向记忆+触控档案+场景)
  touchbind --import <file.json>          导入配置并立即应用(新机器一键迁移)
  touchbind --profile-save <名称>          把当前配置存为场景档案
  touchbind --profile <名称>              应用场景档案(方向恢复+触控修复)
  touchbind                               启动 GUI(未提权时自动请求管理员)

显示器指定(\"<屏>\"):依次精确匹配 自定义名 / EDID 名 / \"显示器 N\"(友好名)、
  gdi 名(如 \\\\.\\DISPLAY1,大小写不敏感)、EDID 名。

通用选项:
  --json                                  --list/--check 输出机器可读 JSON

环境变量:
  TOUCHBIND_NO_ELEVATE=1  跳过自动提权(开发用)
"
    .to_string()
}

pub fn run(args: &[String]) -> i32 {
    #[cfg(target_os = "windows")]
    crate::platform::windows::attach_parent_console();

    // 文件日志也开着,便于排障;失败不影响
    logging::init();

    if args.iter().any(|a| matches!(a.as_str(), "--help" | "-h")) {
        println!("{}", usage());
        return 0;
    }
    if args
        .iter()
        .any(|a| matches!(a.as_str(), "--version" | "-V"))
    {
        println!("TouchBind v{}", env!("CARGO_PKG_VERSION"));
        return 0;
    }

    let json = args.iter().any(|a| a == "--json");
    let platform = crate::platform::create();

    if let Some(i) = args.iter().position(|a| a == "--export") {
        return cmd_export(&args[i + 1..]);
    }
    if let Some(i) = args.iter().position(|a| a == "--import") {
        return cmd_import(platform.as_ref(), &args[i + 1..]);
    }
    if let Some(i) = args.iter().position(|a| a == "--profile-save") {
        return cmd_profile_save(&args[i + 1..]);
    }
    if let Some(i) = args.iter().position(|a| a == "--profile") {
        return cmd_profile_apply(platform.as_ref(), &args[i + 1..]);
    }
    if args.iter().any(|a| a == "--list") {
        return cmd_list(platform.as_ref(), json);
    }
    if args.iter().any(|a| a == "--check") {
        return cmd_check(platform.as_ref(), json);
    }
    if args.iter().any(|a| a == "--repair") {
        return cmd_repair(platform.as_ref());
    }
    if let Some(i) = args.iter().position(|a| a == "--rotate") {
        return cmd_rotate(platform.as_ref(), &args[i + 1..]);
    }
    if let Some(i) = args.iter().position(|a| a == "--modes") {
        return cmd_modes(platform.as_ref(), &args[i + 1..]);
    }
    if let Some(i) = args.iter().position(|a| a == "--mode") {
        return cmd_mode(platform.as_ref(), &args[i + 1..]);
    }
    if let Some(i) = args.iter().position(|a| a == "--scale") {
        return cmd_scale(platform.as_ref(), &args[i + 1..]);
    }
    if let Some(i) = args.iter().position(|a| a == "--set-primary") {
        return cmd_set_primary(platform.as_ref(), &args[i + 1..]);
    }
    if let Some(i) = args.iter().position(|a| a == "--set-name") {
        return cmd_set_name(platform.as_ref(), &args[i + 1..]);
    }
    println!("{}", usage());
    0
}

// ---------- 显示器参数解析(纯函数,可单测)----------

/// 显示器参数解析器(CLI 新命令共用):依次精确匹配
/// 1) 友好名 = 自定义名(已设置时)> EDID 名;
/// 2) gdi 名(`\\.\DISPLAYx`,大小写不敏感);
/// 3) EDID 名(自定义名覆盖友好名后,仍允许直接用 EDID 名指代)。
///
/// 返回匹配显示器的 gdi_name;全部匹配均按全字符串比较(ASCII 大小写不敏感)。
pub fn resolve_display_arg(
    spec: &str,
    displays: &[DisplayInfo],
    settings: &Settings,
) -> Option<String> {
    let spec = spec.trim();
    if spec.is_empty() {
        return None;
    }
    // 1) 友好名(自定义名 > EDID 名 > "显示器 N")
    if let Some(d) = displays
        .iter()
        .find(|d| friendly_display_name(displays, settings, &d.gdi_name).eq_ignore_ascii_case(spec))
    {
        return Some(d.gdi_name.clone());
    }
    // 2) gdi 名
    if let Some(d) = displays
        .iter()
        .find(|d| d.gdi_name.eq_ignore_ascii_case(spec))
    {
        return Some(d.gdi_name.clone());
    }
    // 3) EDID 名
    displays
        .iter()
        .filter(|d| !d.edid_name.is_empty())
        .find(|d| d.edid_name.eq_ignore_ascii_case(spec))
        .map(|d| d.gdi_name.clone())
}

/// 解析模式参数 `"WxH"` / `"WxH@Hz"`(如 `2560x1440`、`3840x2160@120`)。
/// 缺 `@Hz` 时 refresh = 0(保持当前刷新率);宽高必须为正整数。
pub fn parse_mode_spec(spec: &str) -> Option<DisplayMode> {
    let (wh, refresh) = match spec.split_once('@') {
        Some((wh, hz)) => {
            let hz = hz.parse::<u32>().ok()?;
            if hz == 0 {
                return None;
            }
            (wh, hz)
        }
        None => (spec, 0),
    };
    let (w, h) = wh.split_once(['x', 'X'])?;
    let w = w.parse::<i32>().ok()?;
    let h = h.parse::<i32>().ok()?;
    if w <= 0 || h <= 0 {
        return None;
    }
    Some(DisplayMode { w, h, refresh })
}

/// 解析 CLI 显示器参数为枚举中的显示器;失败时打印统一错误并返回 None。
fn resolve_or_print(
    displays: &[DisplayInfo],
    settings: &Settings,
    spec: &str,
) -> Option<DisplayInfo> {
    match resolve_display_arg(spec, displays, settings) {
        Some(gdi) => Some(
            displays
                .iter()
                .find(|d| d.gdi_name == gdi)
                .expect("resolve_display_arg 返回的 gdi 必在枚举中")
                .clone(),
        ),
        None => {
            eprintln!(
                "[X] 找不到显示器: {spec}(可用 自定义名/EDID 名/\"显示器 N\"/gdi 名,见 --list)"
            );
            None
        }
    }
}

// ---------- 配置导入导出 / 场景 ----------

fn cmd_export(rest: &[String]) -> i32 {
    let Some(path) = rest.first() else {
        eprintln!("用法: touchbind --export <file.json>");
        return 2;
    };
    let settings = store::load();
    match store::export_to(Path::new(path), &settings) {
        Ok(()) => {
            println!(
                "[OK] 已导出配置到 {path}(方向记忆 {} 条 / 触控档案 {} 条 / 场景 {} 个)",
                settings.orientation_prefs.len(),
                settings.touch_prefs.len(),
                settings.profiles.len()
            );
            0
        }
        Err(e) => {
            eprintln!("[X] 导出失败: {e}");
            1
        }
    }
}

fn cmd_import(platform: &dyn Platform, rest: &[String]) -> i32 {
    let Some(path) = rest.first() else {
        eprintln!("用法: touchbind --import <file.json>");
        return 2;
    };
    let settings = match store::import_from(Path::new(path)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[X] 导入失败: {e}");
            return 1;
        }
    };
    store::save(&settings);
    println!(
        "[OK] 已导入配置:方向记忆 {} 条 / 触控档案 {} 条 / 场景 {} 个",
        settings.orientation_prefs.len(),
        settings.touch_prefs.len(),
        settings.profiles.len()
    );
    for note in apply_settings_now(platform, &settings) {
        println!("  {note}");
    }
    println!("[OK] 导入完成并已应用(方向恢复 + 触控修复)。");
    0
}

fn cmd_profile_save(rest: &[String]) -> i32 {
    let Some(name) = rest.first() else {
        eprintln!("用法: touchbind --profile-save <名称>");
        return 2;
    };
    let mut settings = store::load();
    store::save_profile(&mut settings, name);
    store::save(&settings);
    println!(
        "[OK] 已保存场景「{name}」(方向记忆 {} 条 / 触控档案 {} 条)",
        settings.orientation_prefs.len(),
        settings.touch_prefs.len()
    );
    0
}

fn cmd_profile_apply(platform: &dyn Platform, rest: &[String]) -> i32 {
    let Some(name) = rest.first() else {
        eprintln!("用法: touchbind --profile <名称>");
        return 2;
    };
    let mut settings = store::load();
    if !store::apply_profile(&mut settings, name) {
        eprintln!("[X] 场景「{name}」不存在(可用 GUI 或 --profile-save 创建)");
        return 1;
    }
    store::save(&settings);
    println!("[OK] 已载入场景「{name}」,正在应用…");
    for note in apply_settings_now(platform, &settings) {
        println!("  {note}");
    }
    println!("[OK] 场景「{name}」应用完成。");
    0
}

/// 把 Settings 立即应用到当前系统:方向记忆恢复 + 触控档案修复。
/// 与 GUI worker 的热生效路径共用同一套 repair/方向逻辑。
fn apply_settings_now(platform: &dyn Platform, settings: &Settings) -> Vec<String> {
    let mut notes = Vec::new();
    if settings.auto_orientation {
        let displays = match platform.list_displays() {
            Ok(v) => v,
            Err(e) => {
                notes.push(format!("[!] 枚举显示器失败: {e}"));
                Vec::new()
            }
        };
        for d in &displays {
            let Some(pref) = settings.orientation_prefs.get(&d.edid_name).copied() else {
                continue;
            };
            if pref != d.rotation && (0..=270).contains(&pref) && !d.edid_name.is_empty() {
                match platform.set_rotation(&d.gdi_name, pref) {
                    Ok(()) => notes.push(format!("[OK] 方向恢复: {} → {pref}°", d.edid_name)),
                    Err(e) => notes.push(format!("[!] 方向恢复失败 {}: {e}", d.edid_name)),
                }
            }
        }
    }
    let displays = platform.list_displays().unwrap_or_default();
    let touches = platform.list_touch().unwrap_or_default();
    let report = repair::auto_repair(platform, settings, &displays, &touches);
    for a in &report.actions {
        notes.push(format!("[OK] 修复: {a}"));
    }
    for f in &report.failures {
        notes.push(format!("[!] {f}"));
    }
    notes
}

// ---------- --list / --check(+ --json)----------

/// JSON 输出的单显示器条目:DisplayInfo 原样展开(gdi_name 保留,供脚本使用)
/// + 友好名字段(R2:主标识优先级 自定义名 > EDID 名 > "显示器 N")。
#[derive(Serialize)]
struct DisplayJson<'a> {
    #[serde(flatten)]
    d: &'a DisplayInfo,
    friendly_name: String,
}

fn displays_json<'a>(displays: &'a [DisplayInfo], settings: &Settings) -> Vec<DisplayJson<'a>> {
    displays
        .iter()
        .map(|d| DisplayJson {
            friendly_name: friendly_display_name(displays, settings, &d.gdi_name),
            d,
        })
        .collect()
}

#[derive(Serialize)]
struct ListJson<'a> {
    displays: Vec<DisplayJson<'a>>,
    touches: &'a [TouchInfo],
}

#[derive(Serialize)]
struct CheckJson<'a> {
    ok: bool,
    elevated: bool,
    supports_touch_binding: bool,
    issues: &'a [String],
    displays: Vec<DisplayJson<'a>>,
    touches: &'a [TouchInfo],
}

fn cmd_list(platform: &dyn Platform, json: bool) -> i32 {
    let displays = match platform.list_displays() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[X] 枚举显示器失败: {e}");
            return 1;
        }
    };
    let touches = match platform.list_touch() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[X] 枚举触控设备失败: {e}");
            return 1;
        }
    };
    let settings = store::load();
    if json {
        let out = ListJson {
            displays: displays_json(&displays, &settings),
            touches: &touches,
        };
        match serde_json::to_string_pretty(&out) {
            Ok(text) => {
                println!("{text}");
                return 0;
            }
            Err(e) => {
                eprintln!("[X] JSON 序列化失败: {e}");
                return 1;
            }
        }
    }
    println!("显示器({}):", displays.len());
    for (i, d) in displays.iter().enumerate() {
        // 主标识 = 友好名(自定义名 > EDID 名 > "显示器 N");gdi 名降级为括号内次要信息
        println!(
            "  [{}] {} ({})",
            i + 1,
            friendly_display_name(&displays, &settings, &d.gdi_name),
            d.gdi_name
        );
        println!(
            "      {}x{} @{}Hz  位置({},{})  方向={}  缩放={}%  主屏={}",
            d.w,
            d.h,
            d.refresh,
            d.pos.0,
            d.pos.1,
            d.rotation_label(),
            d.scale_percent,
            d.primary
        );
        println!("      接口: {}", d.iface_path);
    }
    println!();
    if touches.is_empty() {
        println!("触控设备(0):无");
        return 0;
    }
    println!("触控设备({}):", touches.len());
    for (i, t) in touches.iter().enumerate() {
        println!(
            "  [{}] {} ({})",
            i + 1,
            if t.product.is_empty() {
                "(未知产品名)"
            } else {
                &t.product
            },
            t.vid_pid
        );
        println!("      接口: {}", t.interface_path);
        match &t.current_display {
            Some(gdi) => {
                // 友好名为主标识,gdi 名括号内次要信息
                let name = displays
                    .iter()
                    .find(|d| &d.gdi_name == gdi)
                    .map(|d| friendly_display_name(&displays, &settings, &d.gdi_name))
                    .unwrap_or_else(|| gdi.clone());
                println!("      当前映射: {name} ({gdi})");
            }
            None => println!("      当前映射: 未知"),
        }
        match &t.digimon_value {
            Some(v) => println!("      Digimon 注册表: {v}"),
            None => println!("      Digimon 注册表: (无绑定值)"),
        }
    }
    0
}

fn cmd_check(platform: &dyn Platform, json: bool) -> i32 {
    let settings = store::load();
    let displays = match platform.list_displays() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[X] 枚举显示器失败: {e}");
            return 1;
        }
    };
    let touches = match platform.list_touch() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[X] 枚举触控设备失败: {e}");
            return 1;
        }
    };
    let issues = crate::state::compute_issues(&settings, &displays, &touches);
    let tv = displays.iter().find(|d| {
        !d.edid_name.is_empty()
            && d.edid_name
                .to_ascii_lowercase()
                .contains(&settings.tv_match.to_ascii_lowercase())
    });
    let tv_mapped = tv
        .map(|tv| {
            touches
                .iter()
                .any(|t| t.current_display.as_deref() == Some(tv.gdi_name.as_str()))
        })
        .unwrap_or(false);
    if json {
        let out = CheckJson {
            ok: issues.is_empty() && tv_mapped && tv.is_some(),
            elevated: platform.is_elevated(),
            supports_touch_binding: platform.supports_touch_binding(),
            issues: &issues,
            displays: displays_json(&displays, &settings),
            touches: &touches,
        };
        match serde_json::to_string_pretty(&out) {
            Ok(text) => println!("{text}"),
            Err(e) => {
                eprintln!("[X] JSON 序列化失败: {e}");
                return 1;
            }
        }
        return if issues.is_empty() { 0 } else { 1 };
    }
    println!("== TouchBind Check ==");
    println!(
        "运行身份: {}",
        if platform.is_elevated() {
            "管理员"
        } else {
            "普通用户"
        }
    );
    for d in &displays {
        // 主标识 = 友好名;gdi 名括号内次要信息
        println!(
            "  屏幕 {}({})  {}x{} 方向={} 主屏={}",
            friendly_display_name(&displays, &settings, &d.gdi_name),
            d.gdi_name,
            d.w,
            d.h,
            d.rotation_label(),
            d.primary
        );
    }
    for t in &touches {
        let target = t
            .current_display
            .as_deref()
            .map(|gdi| {
                let name = displays
                    .iter()
                    .find(|d| d.gdi_name == gdi)
                    .map(|d| friendly_display_name(&displays, &settings, &d.gdi_name))
                    .unwrap_or_else(|| gdi.to_string());
                format!("{name} ({gdi})")
            })
            .unwrap_or_else(|| "未知".to_string());
        println!(
            "  触控 {}({}) → {}{}",
            if t.product.is_empty() {
                t.vid_pid.as_str()
            } else {
                &t.product
            },
            t.vid_pid,
            target,
            if t.digimon_value.is_some() {
                " [有注册表绑定]"
            } else {
                ""
            }
        );
    }
    // tv 目标校验
    match tv {
        Some(tv) => {
            let tv_name = friendly_display_name(&displays, &settings, &tv.gdi_name);
            // tv_match 是 EDID 包含匹配的关键字;与友好名同名(忽略大小写)时不再重复显示
            let match_note = if settings.tv_match.eq_ignore_ascii_case(&tv_name) {
                String::new()
            } else {
                format!("(匹配 '{}')", settings.tv_match)
            };
            if tv_mapped {
                println!(
                    "[OK] 触控已绑定到 '{}'{}({}),触控方向跟随其显示方向({})。",
                    tv_name,
                    match_note,
                    tv.gdi_name,
                    if tv.is_landscape() {
                        "横向"
                    } else {
                        "纵向"
                    }
                );
            } else {
                println!(
                    "[X] 触控未绑定到 '{}'{}({})。",
                    tv_name, match_note, tv.gdi_name
                );
            }
        }
        None => println!("[X] 未找到匹配 '{}' 的显示器。", settings.tv_match),
    }
    if !platform.supports_touch_binding() {
        println!("[!] 当前平台不支持直接触控绑定(信息仅供参考)。");
    }
    if issues.is_empty() {
        println!("[OK] 触控档案/绑定状态全部正常。");
        0
    } else {
        for issue in &issues {
            println!("[!] {issue}");
        }
        1
    }
}

// ---------- --repair / --rotate ----------

fn cmd_repair(platform: &dyn Platform) -> i32 {
    let settings: Settings = store::load();
    let displays = match platform.list_displays() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[X] 枚举显示器失败: {e}");
            return 1;
        }
    };
    let touches = match platform.list_touch() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[X] 枚举触控设备失败: {e}");
            return 1;
        }
    };
    let report = repair::auto_repair(platform, &settings, &displays, &touches);
    for a in &report.actions {
        println!("修复: {a}");
    }
    for f in &report.failures {
        println!("[!] 失败: {f}");
    }
    if report.is_clean() {
        println!("[OK] 校验完成:绑定与档案一致,无需修复。");
        return 0;
    }
    if report.changed {
        // 修复后重新校验
        let displays2 = platform.list_displays().unwrap_or_default();
        let touches2 = platform.list_touch().unwrap_or_default();
        let issues = crate::state::compute_issues(&settings, &displays2, &touches2);
        if issues.is_empty() {
            println!("[OK] 修复成功,复检通过。");
            0
        } else {
            for issue in &issues {
                println!("[!] 复检仍有问题: {issue}");
            }
            1
        }
    } else {
        1
    }
}

fn cmd_rotate(platform: &dyn Platform, rest: &[String]) -> i32 {
    if rest.len() < 2 {
        eprintln!("用法: touchbind --rotate \"<gdi|edid>\" <0|90|180|270>");
        return 2;
    }
    let target = &rest[0];
    let Ok(deg) = rest[1].parse::<u32>() else {
        eprintln!("[X] 非法角度: {}(应为 0/90/180/270)", rest[1]);
        return 2;
    };
    if !matches!(deg, 0 | 90 | 180 | 270) {
        eprintln!("[X] 非法角度: {deg}(应为 0/90/180/270)");
        return 2;
    }
    let displays = match platform.list_displays() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[X] 枚举显示器失败: {e}");
            return 1;
        }
    };
    match repair::find_target_display(&displays, target) {
        Some(d) => {
            // 输出用友好名;解析仍走 find_target_display,保持既有参数语义不变
            let name = friendly_display_name(&displays, &store::load(), &d.gdi_name);
            print!("旋转 {name}({}) → {deg}° … ", d.gdi_name);
            match platform.set_rotation(&d.gdi_name, deg) {
                Ok(()) => {
                    println!("[OK]");
                    0
                }
                Err(e) => {
                    println!("[X] {e}");
                    1
                }
            }
        }
        None => {
            eprintln!("[X] 找不到显示器: {target}");
            1
        }
    }
}

// ---------- 显示器管理扩展(--modes / --mode / --scale / --set-primary / --set-name)----------

fn cmd_modes(platform: &dyn Platform, rest: &[String]) -> i32 {
    let Some(spec) = rest.first() else {
        eprintln!("用法: touchbind --modes \"<屏>\"");
        return 2;
    };
    let settings = store::load();
    let displays = match platform.list_displays() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[X] 枚举显示器失败: {e}");
            return 1;
        }
    };
    let Some(d) = resolve_or_print(&displays, &settings, spec) else {
        return 1;
    };
    let modes = match platform.list_modes(&d.gdi_name) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[X] 枚举模式失败: {e}");
            return 1;
        }
    };
    if modes.is_empty() {
        eprintln!("[X] 该显示器未报告任何可用模式。");
        return 1;
    }
    println!(
        "{}({}) 可用模式({}):",
        friendly_display_name(&displays, &settings, &d.gdi_name),
        d.gdi_name,
        modes.len()
    );
    for m in &modes {
        let current = (m.w, m.h, m.refresh) == (d.w, d.h, d.refresh);
        println!(
            "  {}x{}@{}{}",
            m.w,
            m.h,
            m.refresh,
            if current { "  ← 当前" } else { "" }
        );
    }
    0
}

fn cmd_mode(platform: &dyn Platform, rest: &[String]) -> i32 {
    if rest.len() < 2 {
        eprintln!("用法: touchbind --mode \"<屏>\" <WxH>[@Hz](如 2560x1440@120)");
        return 2;
    }
    let Some(mode) = parse_mode_spec(&rest[1]) else {
        eprintln!("[X] 非法模式参数: {}(应为 WxH 或 WxH@Hz)", rest[1]);
        return 2;
    };
    let settings = store::load();
    let displays = match platform.list_displays() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[X] 枚举显示器失败: {e}");
            return 1;
        }
    };
    let Some(d) = resolve_or_print(&displays, &settings, &rest[0]) else {
        return 1;
    };
    // 预检:模式必须在 list_modes 列表内(GUI 下拉同样只提供列表内模式),
    // 提前给出可读错误而不是驱动的 DISP_CHANGE_BADMODE。
    let available = platform.list_modes(&d.gdi_name).unwrap_or_default();
    if !available.is_empty()
        && !available.iter().any(|m| {
            m.w == mode.w && m.h == mode.h && (mode.refresh == 0 || m.refresh == mode.refresh)
        })
    {
        eprintln!(
            "[X] 不支持的模式 {}x{}@{}(先运行 touchbind --modes \"{}\" 查看可用模式)",
            mode.w, mode.h, mode.refresh, rest[0]
        );
        return 2;
    }
    let name = friendly_display_name(&displays, &settings, &d.gdi_name);
    let target_desc = if mode.refresh == 0 {
        format!("{}x{} @{}Hz(保持当前刷新率)", mode.w, mode.h, d.refresh)
    } else {
        format!("{}x{} @{}Hz", mode.w, mode.h, mode.refresh)
    };
    print!("应用 {name}({}) 模式 {target_desc} … ", d.gdi_name);
    match platform.set_mode(&d.gdi_name, &mode) {
        Ok(()) => {
            // 成功后打印新模式
            println!("[OK]");
            println!("[OK] {name} 新模式 {target_desc}(方向与位置保持不变)");
            0
        }
        Err(e) => {
            println!("[X] {e}");
            1
        }
    }
}

fn cmd_scale(platform: &dyn Platform, rest: &[String]) -> i32 {
    if rest.len() < 2 {
        eprintln!("用法: touchbind --scale \"<屏>\" <%>(如 150;档位见系统设置,需为支持档位)");
        return 2;
    }
    let Ok(percent) = rest[1].parse::<u32>() else {
        eprintln!("[X] 非法缩放: {}(应为整数百分比,如 150)", rest[1]);
        return 2;
    };
    let settings = store::load();
    let displays = match platform.list_displays() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[X] 枚举显示器失败: {e}");
            return 1;
        }
    };
    let Some(d) = resolve_or_print(&displays, &settings, &rest[0]) else {
        return 1;
    };
    let name = friendly_display_name(&displays, &settings, &d.gdi_name);
    // 先读支持档位:Ok(None) = 平台无法获取/修改 → 明确报"系统限制"
    let tiers = match platform.list_scale_percent(&d.gdi_name) {
        Ok(Some(t)) => t,
        Ok(None) => {
            eprintln!("[X] 系统限制,暂不支持修改缩放({name})。");
            return 1;
        }
        Err(e) => {
            eprintln!("[X] 读取缩放档位失败: {e}");
            return 1;
        }
    };
    if !tiers.contains(&percent) {
        eprintln!(
            "[X] {percent}% 不是支持档位。{name} 可选:{}",
            tiers
                .iter()
                .map(|t| format!("{t}%"))
                .collect::<Vec<_>>()
                .join(" / ")
        );
        return 2;
    }
    print!("设置 {name}({}) 缩放 → {percent}% … ", d.gdi_name);
    match platform.set_scale_percent(&d.gdi_name, percent) {
        Ok(()) => {
            println!("[OK]");
            0
        }
        Err(e) => {
            println!("[X] {e}");
            1
        }
    }
}

fn cmd_set_primary(platform: &dyn Platform, rest: &[String]) -> i32 {
    let Some(spec) = rest.first() else {
        eprintln!("用法: touchbind --set-primary \"<屏>\"");
        return 2;
    };
    let settings = store::load();
    let displays = match platform.list_displays() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[X] 枚举显示器失败: {e}");
            return 1;
        }
    };
    let Some(d) = resolve_or_print(&displays, &settings, spec) else {
        return 1;
    };
    let name = friendly_display_name(&displays, &settings, &d.gdi_name);
    print!("设 {name}({}) 为主显示器 … ", d.gdi_name);
    match platform.set_primary(&d.gdi_name) {
        Ok(()) => {
            println!("[OK]");
            0
        }
        Err(e) => {
            println!("[X] {e}");
            1
        }
    }
}

fn cmd_set_name(platform: &dyn Platform, rest: &[String]) -> i32 {
    if rest.len() < 2 {
        eprintln!("用法: touchbind --set-name \"<屏>\" <名称>(空名称 = 清除)");
        return 2;
    }
    let name = rest[1..].join(" ");
    let name = name.trim();
    let settings = store::load();
    let displays = match platform.list_displays() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[X] 枚举显示器失败: {e}");
            return 1;
        }
    };
    let Some(d) = resolve_or_print(&displays, &settings, &rest[0]) else {
        return 1;
    };
    let friendly = friendly_display_name(&displays, &settings, &d.gdi_name);
    let mut settings = settings;
    let key = d.name_key();
    if name.is_empty() {
        if settings.display_names.remove(&key).is_none() {
            println!("[!] {friendly} 未设置自定义名,无需清除。");
            return 0;
        }
        store::save(&settings);
        println!("[OK] 已清除 {friendly} 的自定义名(恢复显示 EDID 名)。");
    } else {
        settings.display_names.insert(key.clone(), name.to_string());
        store::save(&settings);
        // 记忆键:EDID 名优先,无 EDID 时用接口路径(design §2)
        let memory = if d.edid_name.is_empty() {
            "该显示器无 EDID 名,自定义名按接口路径记忆"
        } else {
            "自定义名按 EDID 名记忆,换线/重启/拓扑变化后仍跟随该显示器"
        };
        println!("[OK] 已设置 {friendly} 的自定义名:{name}");
        println!("    ({memory})");
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    const PC_IFACE: &str =
        r"\?\DISPLAY#GX217UR#5&1111&3&UID432#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
    const TV_IFACE: &str =
        r"\?\DISPLAY#LTN0001#5&36cc228&3&UID769#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";

    fn display(gdi: &str, iface: &str, edid: &str, w: i32, h: i32, pos: (i32, i32)) -> DisplayInfo {
        DisplayInfo {
            gdi_name: gdi.into(),
            iface_path: iface.into(),
            edid_name: edid.into(),
            w,
            h,
            refresh: 60,
            pos,
            ..Default::default()
        }
    }

    fn displays() -> Vec<DisplayInfo> {
        vec![
            display(r"\.\DISPLAY1", PC_IFACE, "GX217UR", 3840, 2160, (0, 0)),
            display(r"\.\DISPLAY2", TV_IFACE, "LTM TV", 2160, 1080, (3840, 0)),
        ]
    }

    fn settings_with_names(names: &[(&str, &str)]) -> Settings {
        Settings {
            display_names: names
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            ..Default::default()
        }
    }

    // ---------- resolve_display_arg ----------

    #[test]
    fn resolve_matches_friendly_gdi_and_edid() {
        let ds = displays();
        let s = Settings::default();
        // 友好名(无自定义名时 = EDID 名),ASCII 大小写不敏感
        assert_eq!(
            resolve_display_arg("GX217UR", &ds, &s).as_deref(),
            Some(r"\.\DISPLAY1")
        );
        assert_eq!(
            resolve_display_arg("ltm tv", &ds, &s).as_deref(),
            Some(r"\.\DISPLAY2")
        );
        // gdi 名大小写不敏感
        assert_eq!(
            resolve_display_arg(r"\.\display2", &ds, &s).as_deref(),
            Some(r"\.\DISPLAY2")
        );
        // 前后空白容忍
        assert_eq!(
            resolve_display_arg("  LTM TV  ", &ds, &s).as_deref(),
            Some(r"\.\DISPLAY2")
        );
        // 未知 / 空
        assert_eq!(resolve_display_arg("GHOST", &ds, &s), None);
        assert_eq!(resolve_display_arg("", &ds, &s), None);
        assert_eq!(resolve_display_arg("   ", &ds, &s), None);
    }

    #[test]
    fn resolve_prefers_custom_name_and_still_allows_edid() {
        // tv 设置自定义名「客厅电视」(key = EDID 名)
        let ds = displays();
        let s = settings_with_names(&[("LTM TV", "客厅电视")]);
        // 自定义名命中
        assert_eq!(
            resolve_display_arg("客厅电视", &ds, &s).as_deref(),
            Some(r"\.\DISPLAY2")
        );
        // 自定义名覆盖友好名后,仍可用 EDID 名指代同一台
        assert_eq!(
            resolve_display_arg("LTM TV", &ds, &s).as_deref(),
            Some(r"\.\DISPLAY2")
        );
        // 无自定义名的主屏不受影响
        assert_eq!(
            resolve_display_arg("GX217UR", &ds, &s).as_deref(),
            Some(r"\.\DISPLAY1")
        );
    }

    #[test]
    fn resolve_friendly_name_wins_over_gdi_and_edid() {
        let ds = displays();
        // 自定义名恰好等于另一台屏的 gdi 名:友好名(第一优先)必须胜出
        let s = settings_with_names(&[("LTM TV", r"\.\DISPLAY1")]);
        assert_eq!(
            resolve_display_arg(r"\.\DISPLAY1", &ds, &s).as_deref(),
            Some(r"\.\DISPLAY2")
        );
    }

    #[test]
    fn resolve_falls_back_to_ordinal_name_for_no_edid() {
        let mut ds = displays();
        ds[1].edid_name.clear();
        let s = Settings::default();
        // 无 EDID → 友好名 = "显示器 N"(按 pos 排序序号)
        assert_eq!(
            resolve_display_arg("显示器 2", &ds, &s).as_deref(),
            Some(r"\.\DISPLAY2")
        );
        // gdi 名仍可指代
        assert_eq!(
            resolve_display_arg(r"\.\DISPLAY2", &ds, &s).as_deref(),
            Some(r"\.\DISPLAY2")
        );
    }

    #[test]
    fn friendly_name_matches_fallback_ordinal() {
        let ds = displays();
        let s = Settings::default();
        assert_eq!(friendly_display_name(&ds, &s, r"\.\DISPLAY1"), "GX217UR");
    }

    // ---------- parse_mode_spec ----------

    #[test]
    fn parse_mode_spec_valid_forms() {
        let m = parse_mode_spec("2560x1440").expect("WxH 应可解析");
        assert_eq!((m.w, m.h, m.refresh), (2560, 1440, 0));
        let m = parse_mode_spec("3840x2160@120").expect("WxH@Hz 应可解析");
        assert_eq!((m.w, m.h, m.refresh), (3840, 2160, 120));
        // 大写 X
        let m = parse_mode_spec("1920X1080").expect("大写 X 应可解析");
        assert_eq!((m.w, m.h, m.refresh), (1920, 1080, 0));
    }

    #[test]
    fn parse_mode_spec_rejects_invalid() {
        for bad in [
            "abc",
            "2560",
            "2560x",
            "x1440",
            "0x1080",
            "2560x0",
            "-2560x1440",
            "2560x1440@",
            "2560x1440@0",
            "2560x1440@abc",
            "2560x1440@120.5",
            "@120",
            "",
        ] {
            assert!(parse_mode_spec(bad).is_none(), "应拒绝: {bad:?}");
        }
    }

    // ---------- JSON friendly_name 字段 ----------

    #[test]
    fn displays_json_keeps_gdi_and_adds_friendly_name() {
        let ds = displays();
        let s = settings_with_names(&[("LTM TV", "客厅电视")]);
        let value = serde_json::to_value(displays_json(&ds, &s)).unwrap();
        assert_eq!(value[0]["gdi_name"], r"\.\DISPLAY1");
        assert_eq!(value[0]["friendly_name"], "GX217UR");
        assert_eq!(value[0]["edid_name"], "GX217UR");
        assert_eq!(value[1]["gdi_name"], r"\.\DISPLAY2");
        assert_eq!(value[1]["friendly_name"], "客厅电视");
    }

    // ---------- is_cli_mode 新参数不落 GUI ----------

    #[test]
    fn new_display_flags_are_cli_mode() {
        for flag in [
            "--modes",
            "--mode",
            "--scale",
            "--set-primary",
            "--set-name",
        ] {
            assert!(
                is_cli_mode(&[flag.to_string()]),
                "{flag} 必须识别为 CLI 模式(否则会启动 GUI 弹 UAC)"
            );
        }
    }
}
