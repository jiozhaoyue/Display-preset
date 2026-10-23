//! egui 主窗口:全中文深色 UI。
//! 布局:状态栏(置顶开关)/ 模式确认横幅 / 显示器总览(布局图 + 卡片:方向 + 模式/缩放/主屏)
//! / 触控绑定(状态徽标 + 全部绑定操作)/ 场景档案 / 设置(热键表 + 命名 + 开关 + 导入导出)/ 日志。
//! eframe 0.36:App::ui(&mut self, ui: &mut egui::Ui, frame) 为入口。

use std::collections::BTreeMap;
use std::sync::mpsc::Sender;

use egui::RichText;

use crate::identify;
use crate::logging;
use crate::platform::common::hotkeys::label_from_vk;
use crate::state::{compute_bind_status, BindStatus, Command, DisplayInfo, SharedState, UiState};
use crate::store::{HotkeyAction, HotkeyBinding};
use crate::ui_map;

pub struct TouchBindApp {
    state: SharedState,
    cmd_tx: Sender<Command>,
    tv_match_buf: String,
    /// 场景下拉当前选中项
    profile_selected: Option<String>,
    /// "保存当前为…" 输入缓冲
    profile_name_buf: String,
    hidden_logged: bool,
    /// 布局图当前选中的显示器 gdi(高亮描边 + 对应卡片高亮)
    selected: Option<String>,
    /// 布局图点击后需要滚动到的显示器(一次性)
    scroll_to: Option<String>,
    /// 布局图拖拽瞬时状态(跨帧)
    map: ui_map::MapState,
    /// 热键表录制中的行下标(None = 未在录制)
    hk_recording: Option<usize>,
    /// 热键录制期间 Win 键按住状态(egui Modifiers 在 Windows 上不含 Win 键,
    /// command 字段 = Ctrl;Win 修饰只能经 SuperLeft/SuperRight 按键事件跟踪)
    hk_win_held: bool,
    /// 显示器命名编辑缓冲(key = DisplayInfo::name_key)
    name_bufs: BTreeMap<String, String>,
}

impl TouchBindApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        state: SharedState,
        cmd_tx: Sender<Command>,
        start_hidden: bool,
    ) -> Self {
        cc.egui_ctx.set_theme(egui::ThemePreference::Dark);
        cc.egui_ctx
            .all_styles_mut(|style| style.visuals = dark_visuals());
        install_fonts(&cc.egui_ctx);
        if start_hidden {
            cc.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        let tv_match_buf = state.lock().unwrap().settings.tv_match.clone();
        Self {
            state,
            cmd_tx,
            tv_match_buf,
            profile_selected: None,
            profile_name_buf: String::new(),
            hidden_logged: !start_hidden,
            selected: None,
            scroll_to: None,
            map: ui_map::MapState::default(),
            hk_recording: None,
            hk_win_held: false,
            name_bufs: BTreeMap::new(),
        }
    }

    fn send(&self, cmd: Command) {
        let _ = self.cmd_tx.send(cmd);
    }

    /// 热键录制:消费本帧按键事件,完成或取消录制。
    /// 无修饰键的按键被忽略(全局裸键热键会吞掉正常打字),继续等待组合。
    fn poll_hotkey_capture(&mut self, ctx: &egui::Context, st: &UiState) {
        let Some(index) = self.hk_recording else {
            return;
        };
        let events: Vec<egui::Event> = ctx.input(|i| i.events.clone());
        for ev in events {
            let egui::Event::Key {
                key,
                pressed,
                repeat,
                modifiers,
                ..
            } = ev
            else {
                continue;
            };
            // Win 键按住状态跟踪(按下/释放都要处理;两侧任一 Super 键)
            if matches!(key, egui::Key::SuperLeft | egui::Key::SuperRight) {
                self.hk_win_held = pressed;
                continue;
            }
            if !pressed || repeat {
                continue;
            }
            match key {
                // 修饰键单独按下不构成热键:等待实际按键
                egui::Key::ShiftLeft
                | egui::Key::ShiftRight
                | egui::Key::ControlLeft
                | egui::Key::ControlRight
                | egui::Key::AltLeft
                | egui::Key::AltRight => continue,
                egui::Key::Escape => {
                    self.hk_recording = None;
                    self.hk_win_held = false;
                    logging::info("热键录制已取消");
                    return;
                }
                _ => {}
            }
            let Some(vk) = egui_key_to_vk(key) else {
                continue;
            };
            let mods = modifiers_to_strings(
                modifiers.ctrl,
                modifiers.alt,
                modifiers.shift,
                self.hk_win_held,
            );
            if mods.is_empty() {
                continue;
            }
            let Some(hk) = st.settings.hotkeys.get(index) else {
                self.hk_recording = None;
                return;
            };
            let binding = HotkeyBinding {
                action: hk.action,
                modifiers: mods,
                vk,
                enabled: hk.enabled,
            };
            logging::info(&format!(
                "热键已更新:{} → {}",
                action_label(binding.action),
                hotkey_label(&binding)
            ));
            self.send(Command::SetHotkey { index, binding });
            self.hk_recording = None;
            self.hk_win_held = false;
            return;
        }
    }

    /// 模式变更 15 秒确认横幅(PRD R5 黑屏保护):保留 / 还原 / 倒计时。
    fn confirm_banner(&mut self, ui: &mut egui::Ui, st: &UiState) {
        let Some(p) = st.pending_confirm.clone() else {
            return;
        };
        let remaining = p.until.saturating_duration_since(std::time::Instant::now());
        let secs = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
        let name = st.display_name(&p.gdi);
        let mode = st
            .find_display(&p.gdi)
            .map(|d| format!("{}×{}@{}", d.w, d.h, d.refresh))
            .unwrap_or_else(|| "新模式".to_string());
        egui::Frame::new()
            .fill(egui::Color32::from_rgb(46, 34, 14))
            .stroke(egui::Stroke::new(
                1.0,
                egui::Color32::from_rgb(240, 190, 80),
            ))
            .inner_margin(8)
            .corner_radius(6)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("⏱ {name} 已切换到 {mode},保留此设置? {secs}s"))
                            .strong(),
                    );
                    if ui.button("保留").clicked() {
                        self.send(Command::ConfirmMode { gdi: p.gdi.clone() });
                    }
                    if ui.button("还原").clicked() {
                        self.send(Command::RevertMode {
                            gdi: p.gdi.clone(),
                            w: p.previous.w,
                            h: p.previous.h,
                            refresh: p.previous.refresh,
                        });
                    }
                });
            });
        ui.add_space(4.0);
    }
}

/// egui 默认字体不含 CJK 字形:把系统中文字体作为回退字体追加
/// (排在默认字体之后,拉丁字形仍用默认,中文自动回退到 CJK 字体)。
fn install_fonts(ctx: &egui::Context) {
    let candidates: &[&str] = if cfg!(target_os = "windows") {
        &[
            r"C:\Windows\Fonts\msyh.ttc",
            r"C:\Windows\Fonts\msyhbd.ttc",
            r"C:\Windows\Fonts\simhei.ttf",
            r"C:\Windows\Fonts\simsun.ttc",
        ]
    } else if cfg!(target_os = "macos") {
        &[
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/STHeiti Light.ttc",
        ]
    } else {
        &[
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJKsc-Regular.otf",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        ]
    };
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fonts = egui::FontDefinitions::default();
            fonts.font_data.insert(
                "cjk".into(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .push("cjk".into());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("cjk".into());
            ctx.set_fonts(fonts);
            return;
        }
    }
    logging::warn("未找到系统中文字体,中文可能显示为方块");
}

pub fn dark_visuals() -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    v.panel_fill = egui::Color32::from_rgb(17, 20, 27);
    v.window_fill = egui::Color32::from_rgb(21, 25, 33);
    v.extreme_bg_color = egui::Color32::from_rgb(12, 14, 20);
    v.faint_bg_color = egui::Color32::from_rgb(24, 28, 38);
    v.selection.bg_fill = egui::Color32::from_rgb(0, 150, 136);
    v.selection.stroke.color = egui::Color32::from_rgb(0, 229, 208);
    v.widgets.inactive.fg_stroke.color = egui::Color32::from_rgb(220, 228, 235);
    v.override_text_color = Some(egui::Color32::from_rgb(222, 230, 238));
    v
}

impl eframe::App for TouchBindApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // 关闭 = 隐藏到托盘(R15);托盘"退出"(exit_requested)时放行关闭,让进程真正退出
        let exit_requested = self.state.lock().unwrap().exit_requested;
        if exit_requested {
            // 保险:若 Close 命令未生效(如窗口隐藏期间丢失),每帧重发
            if !ctx.input(|i| i.viewport().close_requested()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            // close_requested 时不再取消 → eframe 结束事件循环 → 进程退出
        } else if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            if !self.hidden_logged {
                self.hidden_logged = true;
                logging::info("窗口已隐藏到托盘(从托盘菜单可退出)");
            }
        }
        // 持续轻刷新(identify 倒计时 / 模式确认倒计时 / 通知等)
        ctx.request_repaint_after(std::time::Duration::from_millis(400));

        let st: UiState = self.state.lock().unwrap().clone();

        // 热键录制:优先消费本帧按键事件
        if self.hk_recording.is_some() {
            self.poll_hotkey_capture(&ctx, &st);
        }

        identify::maybe_show(&ctx, &st);

        // 顶部状态栏
        egui::Panel::top("top_bar").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if st.issues.is_empty() {
                    ui.label(
                        RichText::new("✅ 状态正常")
                            .color(egui::Color32::from_rgb(90, 220, 140))
                            .strong(),
                    );
                } else {
                    ui.label(
                        RichText::new(format!("⚠ {} 处异常", st.issues.len()))
                            .color(egui::Color32::from_rgb(240, 190, 80))
                            .strong(),
                    );
                }
                if st.busy {
                    ui.spinner();
                    ui.label(RichText::new("处理中…").weak());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // 主窗口始终置顶开关(R4):激活态高亮,反映 settings.always_on_top
                    let aot = st.settings.always_on_top;
                    let text = if aot {
                        RichText::new("📌 置顶")
                            .strong()
                            .color(egui::Color32::from_rgb(0, 229, 208))
                    } else {
                        RichText::new("📌 置顶")
                    };
                    let btn = egui::Button::new(text)
                        .fill(if aot {
                            egui::Color32::from_rgb(0, 229, 208).gamma_multiply(0.22)
                        } else {
                            egui::Color32::TRANSPARENT
                        })
                        .stroke(if aot {
                            egui::Stroke::new(1.0, egui::Color32::from_rgb(0, 229, 208))
                        } else {
                            egui::Stroke::NONE
                        });
                    if ui.add(btn).clicked() {
                        self.send(Command::ToggleAlwaysOnTop);
                    }
                    if ui
                        .add_enabled(!st.busy, egui::Button::new("刷新"))
                        .clicked()
                    {
                        self.send(Command::Refresh);
                    }
                    if ui.button("识别显示器").clicked() {
                        self.send(Command::Identify);
                    }
                    let mut auto = st.settings.auto_repair;
                    if ui.checkbox(&mut auto, "自动修复").changed() {
                        self.send(Command::SetAutoRepair(auto));
                    }
                });
            });
            ui.add_space(4.0);
            if st.tray_missing {
                ui.label(
                    RichText::new(
                        "⚠ 托盘图标尚未注册(自动重试中)。若任务栏右下角始终看不到图标:\
                        它可能被 Win11 收进溢出区——点击任务栏上的 ^ 找到 TouchBind 拖出;\
                        或在 任务栏设置 → 其他系统托盘图标 中打开 TouchBind。",
                    )
                    .color(egui::Color32::from_rgb(240, 190, 80))
                    .small(),
                );
            }
            if !st.elevated {
                ui.label(
                    RichText::new("ℹ 未以管理员运行:旋转/查看正常,写注册表绑定与修复会失败")
                        .weak()
                        .small(),
                );
            }
            if let Some(issues) = st.issues.first() {
                ui.label(
                    RichText::new(format!("! {issues}"))
                        .color(egui::Color32::from_rgb(240, 190, 80))
                        .small(),
                );
            }
            ui.add_space(2.0);
        });

        // 底部日志
        egui::Panel::bottom("log_panel").show(ui, |ui| {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("日志").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("打开配置目录").clicked() {
                        self.send(Command::OpenConfigDir);
                    }
                });
            });
            egui::ScrollArea::vertical()
                .id_salt("log_scroll")
                .max_height(120.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for line in logging::snapshot() {
                        let color = match line.level {
                            'W' => egui::Color32::from_rgb(240, 190, 80),
                            'E' => egui::Color32::from_rgb(240, 110, 110),
                            _ => egui::Color32::from_rgb(170, 180, 190),
                        };
                        ui.label(
                            RichText::new(line.rendered())
                                .small()
                                .color(color)
                                .monospace(),
                        );
                    }
                });
        });

        // 中央内容
        egui::CentralPanel::default().show(ui, |ui| {
            // 模式变更 15 秒确认横幅(PRD R5 黑屏保护)
            self.confirm_banner(ui, &st);
            if let Some(notice) = &st.notice {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("ℹ {notice}"))
                            .color(egui::Color32::from_rgb(120, 200, 235)),
                    );
                    if ui.small_button("知道了").clicked() {
                        self.state.lock().unwrap().notice = None;
                    }
                });
                ui.separator();
            }
            egui::ScrollArea::vertical()
                .id_salt("main_scroll")
                .show(ui, |ui| {
                    self.display_section(ui, &st);
                    ui.add_space(8.0);
                    self.touch_section(ui, &st);
                    ui.add_space(8.0);
                    self.profile_section(ui, &st);
                    ui.add_space(8.0);
                    self.settings_section(ui, &st);
                });
        });
    }
}

impl TouchBindApp {
    fn display_section(&mut self, ui: &mut egui::Ui, st: &UiState) {
        ui.label(
            RichText::new(format!("显示器({})", st.displays.len()))
                .strong()
                .size(16.0),
        );
        ui.separator();
        // 布局图:点击选中卡片 / 拖拽排列(释放后应用,坐标原样含负值)
        let map_res = ui_map::show(ui, st, self.selected.as_deref(), &mut self.map);
        if let Some(gdi) = map_res.clicked {
            if self.selected.as_deref() != Some(gdi.as_str()) {
                self.scroll_to = Some(gdi.clone());
            }
            self.selected = Some(gdi);
        }
        if let Some(positions) = map_res.apply_layout {
            self.send(Command::ApplyLayout(positions));
        }
        ui.add_space(8.0);
        for d in &st.displays {
            let selected = self.selected.as_deref() == Some(d.gdi_name.as_str());
            let scroll_now = self.scroll_to.as_deref() == Some(d.gdi_name.as_str());
            if scroll_now {
                self.scroll_to = None;
            }
            card(ui, selected, |ui| {
                ui.set_width(ui.available_width());
                if scroll_now {
                    ui.scroll_to_rect(ui.max_rect(), None);
                }
                // 标题行:友好名 + 徽标 + 方向
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(st.display_name(&d.gdi_name))
                            .strong()
                            .size(15.0),
                    );
                    if d.primary {
                        badge(ui, "主屏", egui::Color32::from_rgb(110, 160, 240));
                    }
                    if st.is_tv(d) {
                        badge(ui, "触控屏", egui::Color32::from_rgb(0, 200, 180));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(d.rotation_label()).weak());
                    });
                });
                // 信息行小字:gdi 名降级为次要信息(AC1),附模式/位置/缩放
                ui.label(
                    RichText::new(format!(
                        "{} · 位置 ({},{}) · {}×{} @{}Hz · 缩放 {}%",
                        d.gdi_name, d.pos.0, d.pos.1, d.w, d.h, d.refresh, d.scale_percent
                    ))
                    .weak()
                    .small(),
                );
                ui.add_space(4.0);
                // 控件行 1:方向按钮组(保留现有)
                ui.horizontal(|ui| {
                    for degv in [0u32, 90, 180, 270] {
                        let is_current = d.rotation == degv;
                        let label = if is_current {
                            format!("{}(当前)", d.orientation_label_for(degv))
                        } else {
                            d.orientation_label_for(degv)
                        };
                        if ui
                            .add_enabled(!st.busy && !is_current, egui::Button::new(label))
                            .clicked()
                        {
                            self.send(Command::Rotate {
                                gdi: d.gdi_name.clone(),
                                rotation: degv,
                            });
                        }
                    }
                    ui.separator();
                    if ui
                        .add_enabled(!st.busy, egui::Button::new("⟲ 左转90°"))
                        .clicked()
                    {
                        self.send(Command::RotateStep {
                            gdi: d.gdi_name.clone(),
                            clockwise: false,
                        });
                    }
                    if ui
                        .add_enabled(!st.busy, egui::Button::new("⟳ 右转90°"))
                        .clicked()
                    {
                        self.send(Command::RotateStep {
                            gdi: d.gdi_name.clone(),
                            clockwise: true,
                        });
                    }
                    ui.separator();
                    let remembered = !d.edid_name.is_empty()
                        && st.settings.orientation_prefs.contains_key(&d.edid_name);
                    let mut rem = remembered;
                    if ui.checkbox(&mut rem, "记住此方向").changed() && !d.edid_name.is_empty()
                    {
                        self.send(Command::RememberOrientation {
                            gdi: d.gdi_name.clone(),
                            remember: rem,
                        });
                    }
                });
                ui.add_space(4.0);
                // 控件行 2:模式 / 缩放 / 主屏(R5)
                ui.horizontal(|ui| {
                    self.mode_controls(ui, st, d);
                });
            });
            ui.add_space(6.0);
        }
    }

    /// 卡片控件行 2(R5):分辨率/刷新率下拉(无 modes 数据降级只读)、
    /// 缩放下拉或只读(平台不支持注明「系统限制」)、「设为主屏」(主屏不显示)。
    fn mode_controls(&self, ui: &mut egui::Ui, st: &UiState, d: &DisplayInfo) {
        let modes = st.modes.get(&d.gdi_name).filter(|m| !m.is_empty());
        // 分辨率:(w,h) 去重升序
        let mut resolutions: Vec<(i32, i32)> = modes
            .map(|ms| ms.iter().map(|m| (m.w, m.h)).collect())
            .unwrap_or_default();
        resolutions.sort_unstable();
        resolutions.dedup();
        if !resolutions.is_empty() {
            egui::ComboBox::from_id_salt(format!("res-{}", d.gdi_name))
                .width(110.0)
                .selected_text(format!("{}×{}", d.w, d.h))
                .show_ui(ui, |ui| {
                    for (w, h) in &resolutions {
                        let is_cur = (*w, *h) == (d.w, d.h);
                        let mut label = format!("{w}×{h}");
                        if is_cur {
                            label.push_str(" (当前)");
                        }
                        if ui
                            .add_enabled(
                                !st.busy && !is_cur,
                                egui::Button::selectable(is_cur, label),
                            )
                            .clicked()
                        {
                            // 沿用当前刷新率;新分辨率不支持该刷新率时由平台报错透出
                            self.send(Command::SetMode {
                                gdi: d.gdi_name.clone(),
                                w: *w,
                                h: *h,
                                refresh: d.refresh,
                            });
                        }
                    }
                });
        } else {
            ui.label(
                RichText::new(format!("分辨率 {}×{}", d.w, d.h))
                    .weak()
                    .small(),
            );
        }
        // 刷新率:同 (w,h) 的档位去重升序
        let mut rates: Vec<u32> = modes
            .map(|ms| {
                ms.iter()
                    .filter(|m| m.w == d.w && m.h == d.h)
                    .map(|m| m.refresh)
                    .collect()
            })
            .unwrap_or_default();
        rates.sort_unstable();
        rates.dedup();
        if rates.is_empty() {
            ui.label(
                RichText::new(format!("刷新率 {}Hz", d.refresh))
                    .weak()
                    .small(),
            );
        } else {
            egui::ComboBox::from_id_salt(format!("rate-{}", d.gdi_name))
                .width(80.0)
                .selected_text(format!("{}Hz", d.refresh))
                .show_ui(ui, |ui| {
                    for r in &rates {
                        let is_cur = *r == d.refresh;
                        let mut label = format!("{r}Hz");
                        if is_cur {
                            label.push_str(" (当前)");
                        }
                        if ui
                            .add_enabled(
                                !st.busy && !is_cur,
                                egui::Button::selectable(is_cur, label),
                            )
                            .clicked()
                        {
                            self.send(Command::SetMode {
                                gdi: d.gdi_name.clone(),
                                w: d.w,
                                h: d.h,
                                refresh: *r,
                            });
                        }
                    }
                });
        }
        // 缩放:有档位 → 下拉;无 → 只读注明系统限制
        match st.scale_options.get(&d.gdi_name) {
            Some(opts) if !opts.is_empty() => {
                egui::ComboBox::from_id_salt(format!("scale-{}", d.gdi_name))
                    .width(100.0)
                    .selected_text(format!("缩放 {}%", d.scale_percent))
                    .show_ui(ui, |ui| {
                        for p in opts {
                            let is_cur = *p == d.scale_percent;
                            let mut label = format!("{p}%");
                            if is_cur {
                                label.push_str(" (当前)");
                            }
                            if ui
                                .add_enabled(
                                    !st.busy && !is_cur,
                                    egui::Button::selectable(is_cur, label),
                                )
                                .clicked()
                            {
                                self.send(Command::SetScale {
                                    gdi: d.gdi_name.clone(),
                                    percent: *p,
                                });
                            }
                        }
                    });
            }
            _ => {
                ui.label(
                    RichText::new(format!("缩放 {}%(系统限制)", d.scale_percent))
                        .weak()
                        .small(),
                );
            }
        }
        // 设为主屏(已是主屏则不显示)
        if !d.primary
            && ui
                .add_enabled(!st.busy, egui::Button::new("设为主屏"))
                .clicked()
        {
            self.send(Command::SetPrimary {
                gdi: d.gdi_name.clone(),
            });
        }
    }

    /// 触控绑定区(R6 唯一绑定视图):状态徽标四态着色 + 全部绑定操作。
    fn touch_section(&mut self, ui: &mut egui::Ui, st: &UiState) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("触控设备({})", st.touches.len()))
                    .strong()
                    .size(16.0),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("系统向导…").clicked() {
                    self.send(Command::LaunchWizard);
                }
                if ui.button("校验并修复").clicked() {
                    self.send(Command::Repair);
                }
            });
        });
        ui.separator();
        if st.touches.is_empty() {
            ui.label(RichText::new("未发现触控设备(数字化板/触摸屏)").weak());
            return;
        }
        for t in &st.touches {
            let status = compute_bind_status(t, &st.displays);
            let badge_color = match status {
                BindStatus::BoundOk => egui::Color32::from_rgb(90, 220, 140),
                BindStatus::PendingVerify => egui::Color32::from_rgb(240, 190, 80),
                BindStatus::Mismatch => egui::Color32::from_rgb(245, 150, 60),
                BindStatus::Unbound => egui::Color32::from_rgb(150, 158, 170),
            };
            let badge_text = st.bind_badge_text(t);
            card(ui, false, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let name = if t.product.is_empty() {
                        "触控设备"
                    } else {
                        t.product.as_str()
                    };
                    ui.label(RichText::new(name).strong());
                    badge(ui, &badge_text, badge_color);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !t.vid_pid.is_empty() {
                            ui.label(RichText::new(&t.vid_pid).weak().small());
                        }
                    });
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt(format!("bind-{}", t.vid_pid))
                        .width(220.0)
                        .selected_text("绑定到 ▼")
                        .show_ui(ui, |ui| {
                            for d in &st.displays {
                                let label = display_label(st, d);
                                if ui
                                    .add_enabled(!st.busy, egui::Button::selectable(false, label))
                                    .clicked()
                                {
                                    self.send(Command::Bind {
                                        iface: t.interface_path.clone(),
                                        monitor_iface: d.iface_path.clone(),
                                    });
                                }
                            }
                        });
                    if ui
                        .add_enabled(
                            !st.busy && t.digimon_value.is_some(),
                            egui::Button::new("解绑"),
                        )
                        .clicked()
                    {
                        self.send(Command::Unbind {
                            iface: t.interface_path.clone(),
                        });
                    }
                    if ui.button("删除档案").clicked() {
                        // 仅删除触控档案记忆(不改注册表)
                        let mut s = self.state.lock().unwrap();
                        if s.settings.touch_prefs.remove(&t.vid_pid).is_some() {
                            crate::store::save(&s.settings);
                            logging::info(&format!("已删除 {} 的触控档案", t.vid_pid));
                        }
                    }
                });
            });
            ui.add_space(6.0);
        }
    }

    /// 场景档案行:下拉选择 + 应用/删除 + 保存当前为…
    fn profile_section(&mut self, ui: &mut egui::Ui, st: &UiState) {
        ui.label(
            RichText::new(format!("场景档案({})", st.settings.profiles.len()))
                .strong()
                .size(16.0),
        );
        ui.separator();
        card(ui, false, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let names: Vec<String> = st.settings.profiles.keys().cloned().collect();
                if let Some(sel) = &self.profile_selected {
                    if !names.contains(sel) {
                        self.profile_selected = None;
                    }
                }
                egui::ComboBox::from_id_salt("profile-combo")
                    .width(180.0)
                    .selected_text(self.profile_selected.as_deref().unwrap_or("选择场景…"))
                    .show_ui(ui, |ui| {
                        for n in &names {
                            ui.selectable_value(&mut self.profile_selected, Some(n.clone()), n);
                        }
                    });
                let has_sel = self.profile_selected.is_some();
                if ui
                    .add_enabled(has_sel && !st.busy, egui::Button::new("应用"))
                    .clicked()
                {
                    if let Some(n) = self.profile_selected.clone() {
                        self.send(Command::ApplyProfile(n));
                    }
                }
                if ui.add_enabled(has_sel, egui::Button::new("删除")).clicked() {
                    if let Some(n) = self.profile_selected.clone() {
                        self.send(Command::DeleteProfile(n));
                    }
                }
                ui.separator();
                let name = self.profile_name_buf.trim().to_string();
                if ui
                    .add_enabled(!name.is_empty(), egui::Button::new("保存当前为…"))
                    .clicked()
                {
                    self.send(Command::SaveProfile(name));
                    self.profile_name_buf.clear();
                }
            });
            ui.label(
                RichText::new(
                    "场景 = 当前「方向记忆 + 触控档案」的快照;应用时恢复各显示器记忆方向并触发触控修复。",
                )
                .weak()
                .small(),
            );
        });
    }

    fn settings_section(&mut self, ui: &mut egui::Ui, st: &UiState) {
        egui::CollapsingHeader::new(RichText::new("设置").strong().size(15.0))
            .default_open(false)
            .show(ui, |ui| {
                ui.add_space(4.0);
                // ---------- 全局热键(R3):动作 / 按键 / 启用 / 修改 ----------
                ui.label(RichText::new("全局热键").strong());
                egui::Grid::new("hotkeys_grid")
                    .num_columns(4)
                    .spacing([12.0, 4.0])
                    .show(ui, |ui| {
                        for (i, hk) in st.settings.hotkeys.iter().enumerate() {
                            ui.label(action_label(hk.action));
                            if self.hk_recording == Some(i) {
                                ui.label(
                                    RichText::new("按任意键…(Esc 取消)")
                                        .color(egui::Color32::from_rgb(0, 229, 208)),
                                );
                                if ui.small_button("取消").clicked() {
                                    self.hk_recording = None;
                                    self.hk_win_held = false;
                                }
                            } else {
                                ui.label(RichText::new(hotkey_label(hk)).monospace());
                            }
                            let mut en = hk.enabled;
                            if ui.checkbox(&mut en, "").changed() {
                                let mut binding = hk.clone();
                                binding.enabled = en;
                                self.send(Command::SetHotkey { index: i, binding });
                            }
                            if ui
                                .add_enabled(self.hk_recording.is_none(), egui::Button::new("修改"))
                                .clicked()
                            {
                                self.hk_recording = Some(i);
                            }
                            ui.end_row();
                        }
                    });
                ui.label(
                    RichText::new(
                        "点击「修改」后按下新组合键(Ctrl/Alt/Shift/Win + 按键),即时生效并保存",
                    )
                    .weak()
                    .small(),
                );
                ui.add_space(6.0);
                ui.separator();
                // ---------- 显示器命名(R2)----------
                ui.label(RichText::new("显示器命名").strong());
                egui::Grid::new("display_names_grid")
                    .num_columns(2)
                    .spacing([12.0, 4.0])
                    .show(ui, |ui| {
                        for d in &st.displays {
                            ui.label(st.display_name(&d.gdi_name));
                            let key = d.name_key();
                            let custom = st
                                .settings
                                .display_names
                                .get(&key)
                                .cloned()
                                .unwrap_or_default();
                            let buf = self
                                .name_bufs
                                .entry(key.clone())
                                .or_insert_with(|| custom.clone());
                            let hint = if d.edid_name.is_empty() {
                                d.gdi_name.clone()
                            } else {
                                d.edid_name.clone()
                            };
                            let resp = ui.add(
                                egui::TextEdit::singleline(buf)
                                    .desired_width(220.0)
                                    .hint_text(hint),
                            );
                            if resp.lost_focus() && *buf != custom {
                                // 空字符串 = 清除自定义名(worker 对空白名做删除处理)
                                let name = buf.trim().to_string();
                                self.send(Command::SetDisplayName {
                                    key: key.clone(),
                                    name,
                                });
                            }
                            ui.end_row();
                        }
                    });
                ui.label(
                    RichText::new(
                        "自定义名按显示器 EDID 记忆,换接口/换编号后仍生效;留空 = 清除自定义名",
                    )
                    .weak()
                    .small(),
                );
                ui.add_space(6.0);
                ui.separator();
                // ---------- 原有开关 ----------
                egui::Grid::new("settings_grid")
                    .num_columns(2)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("触控屏名称匹配(EDID 包含)");
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.tv_match_buf)
                                .desired_width(220.0)
                                .hint_text("ltm tv"),
                        );
                        if resp.lost_focus() && self.tv_match_buf != st.settings.tv_match {
                            let v = self.tv_match_buf.clone();
                            self.send(Command::SetTvMatch(v));
                        }
                        ui.end_row();

                        ui.label("开机自启(计划任务,免 UAC)");
                        let mut asr = st.autostart_enabled.unwrap_or(false);
                        if ui.checkbox(&mut asr, "").changed() {
                            self.send(Command::EnableAutostart(asr));
                        }
                        ui.end_row();

                        ui.label("方向记忆恢复");
                        let mut ao = st.settings.auto_orientation;
                        if ui.checkbox(&mut ao, "").changed() {
                            self.send(Command::SetAutoOrientation(ao));
                        }
                        ui.end_row();

                        ui.label("启动时隐藏窗口(仅托盘)");
                        let mut sh = st.settings.start_hidden;
                        if ui.checkbox(&mut sh, "").changed() {
                            self.send(Command::SetStartHidden(sh));
                        }
                        ui.end_row();
                    });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("导出配置…").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("TouchBind 导出 / JSON", &["json"])
                            .set_file_name(crate::store::EXPORT_FILENAME)
                            .save_file()
                        {
                            self.send(Command::ExportConfig(Some(path)));
                        }
                    }
                    if ui.button("导入配置…").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("TouchBind 导出 / JSON", &["json"])
                            .set_title("选择 TouchBind 导出文件")
                            .pick_file()
                        {
                            self.send(Command::ImportConfig(path));
                        }
                    }
                    ui.label(
                        RichText::new("导入会整体替换当前配置并立即生效(方向恢复 + 触控修复)")
                            .weak()
                            .small(),
                    );
                });
                ui.label(
                    RichText::new(format!(
                        "配置目录:{}  |  运行身份:{}",
                        crate::store::config_dir().display(),
                        if st.elevated {
                            "管理员"
                        } else {
                            "普通用户"
                        }
                    ))
                    .weak()
                    .small(),
                );
            });
    }
}

/// 卡片容器;`selected` = 布局图选中对应的高亮描边。
fn card(ui: &mut egui::Ui, selected: bool, add: impl FnOnce(&mut egui::Ui)) {
    let stroke = if selected {
        egui::Stroke::new(1.6, egui::Color32::from_rgb(0, 229, 208))
    } else {
        egui::Stroke::new(1.0, egui::Color32::from_rgb(50, 58, 72))
    };
    egui::Frame::new()
        .fill(egui::Color32::from_rgb(21, 25, 33))
        .stroke(stroke)
        .inner_margin(10)
        .corner_radius(6)
        .show(ui, add);
}

/// 绑定下拉选项:友好名(主标识)+ gdi 名(次要)+ 徽标。
fn display_label(st: &UiState, d: &DisplayInfo) -> String {
    let mut label = format!("{}({})", st.display_name(&d.gdi_name), d.gdi_name);
    if d.primary {
        label.push_str(" [主屏]");
    }
    if st.is_tv(d) {
        label.push_str(" [触控]");
    }
    label
}

fn badge(ui: &mut egui::Ui, text: &str, color: egui::Color32) -> egui::Response {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        egui::Frame::new()
            .fill(color.gamma_multiply(0.25))
            .inner_margin(egui::Margin::symmetric(5, 1))
            .corner_radius(4)
            .show(ui, |ui| {
                ui.label(RichText::new(text).small().color(color));
            });
    })
    .response
}

/// 热键动作中文名(PRD R3)。
fn action_label(action: HotkeyAction) -> &'static str {
    match action {
        HotkeyAction::RotateTouch90 => "触控屏转90°",
        HotkeyAction::RotateTouchLeft => "左转90°",
        HotkeyAction::RotateTouchRight => "右转90°",
        HotkeyAction::RotateTouch0 => "转0°",
        HotkeyAction::RotateTouch180 => "转180°",
        HotkeyAction::ToggleAlwaysOnTop => "窗口置顶开关",
        HotkeyAction::Identify => "识别显示器",
        HotkeyAction::Repair => "校验修复",
        HotkeyAction::CycleProfile => "下一个场景",
    }
}

/// 热键绑定 → 人读按键文本(如 "Ctrl+Alt+←";修饰键顺序 Ctrl/Alt/Shift/Win)。
fn hotkey_label(hk: &HotkeyBinding) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (flag, name) in [
        ("ctrl", "Ctrl"),
        ("alt", "Alt"),
        ("shift", "Shift"),
        ("win", "Win"),
    ] {
        if hk.modifiers.iter().any(|m| m.eq_ignore_ascii_case(flag)) {
            parts.push(name.to_string());
        }
    }
    parts.push(label_from_vk(hk.vk));
    parts.join("+")
}

/// 修饰键状态 → 配置字符串("ctrl"/"alt"/"shift"/"win",顺序与
/// watcher 的 modifier_flags 解析约定一致;win 由 Super 键跟踪单独传入)。
fn modifiers_to_strings(ctrl: bool, alt: bool, shift: bool, win: bool) -> Vec<String> {
    let mut out = Vec::new();
    if ctrl {
        out.push("ctrl".to_string());
    }
    if alt {
        out.push("alt".to_string());
    }
    if shift {
        out.push("shift".to_string());
    }
    if win {
        out.push("win".to_string());
    }
    out
}

/// egui Key → Win32 虚拟键码(热键录制用):方向键 0x25-0x28、字母/数字 = 大写
/// ASCII、F1-F24 = 0x70 起,另有常用命名键;修饰键与未支持的键返回 None。
fn egui_key_to_vk(key: egui::Key) -> Option<u32> {
    use egui::Key;
    Some(match key {
        Key::ArrowLeft => 0x25,
        Key::ArrowUp => 0x26,
        Key::ArrowRight => 0x27,
        Key::ArrowDown => 0x28,
        Key::A => 0x41,
        Key::B => 0x42,
        Key::C => 0x43,
        Key::D => 0x44,
        Key::E => 0x45,
        Key::F => 0x46,
        Key::G => 0x47,
        Key::H => 0x48,
        Key::I => 0x49,
        Key::J => 0x4A,
        Key::K => 0x4B,
        Key::L => 0x4C,
        Key::M => 0x4D,
        Key::N => 0x4E,
        Key::O => 0x4F,
        Key::P => 0x50,
        Key::Q => 0x51,
        Key::R => 0x52,
        Key::S => 0x53,
        Key::T => 0x54,
        Key::U => 0x55,
        Key::V => 0x56,
        Key::W => 0x57,
        Key::X => 0x58,
        Key::Y => 0x59,
        Key::Z => 0x5A,
        Key::Num0 => 0x30,
        Key::Num1 => 0x31,
        Key::Num2 => 0x32,
        Key::Num3 => 0x33,
        Key::Num4 => 0x34,
        Key::Num5 => 0x35,
        Key::Num6 => 0x36,
        Key::Num7 => 0x37,
        Key::Num8 => 0x38,
        Key::Num9 => 0x39,
        Key::F1 => 0x70,
        Key::F2 => 0x71,
        Key::F3 => 0x72,
        Key::F4 => 0x73,
        Key::F5 => 0x74,
        Key::F6 => 0x75,
        Key::F7 => 0x76,
        Key::F8 => 0x77,
        Key::F9 => 0x78,
        Key::F10 => 0x79,
        Key::F11 => 0x7A,
        Key::F12 => 0x7B,
        Key::F13 => 0x7C,
        Key::F14 => 0x7D,
        Key::F15 => 0x7E,
        Key::F16 => 0x7F,
        Key::F17 => 0x80,
        Key::F18 => 0x81,
        Key::F19 => 0x82,
        Key::F20 => 0x83,
        Key::F21 => 0x84,
        Key::F22 => 0x85,
        Key::F23 => 0x86,
        Key::F24 => 0x87,
        Key::Space => 0x20,
        Key::Enter => 0x0D,
        Key::Tab => 0x09,
        Key::Backspace => 0x08,
        Key::Insert => 0x2D,
        Key::Delete => 0x2E,
        Key::Home => 0x24,
        Key::End => 0x23,
        Key::PageUp => 0x21,
        Key::PageDown => 0x22,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn egui_key_to_vk_maps_dispatch_requirements() {
        use egui::Key;
        // 方向键 0x25-0x28
        assert_eq!(egui_key_to_vk(Key::ArrowLeft), Some(0x25));
        assert_eq!(egui_key_to_vk(Key::ArrowUp), Some(0x26));
        assert_eq!(egui_key_to_vk(Key::ArrowRight), Some(0x27));
        assert_eq!(egui_key_to_vk(Key::ArrowDown), Some(0x28));
        // 字母/数字 = 大写 ASCII
        assert_eq!(egui_key_to_vk(Key::R), Some(0x52));
        assert_eq!(egui_key_to_vk(Key::T), Some(0x54));
        assert_eq!(egui_key_to_vk(Key::Num5), Some(0x35));
        // F1-F12 = F1 起 0x70
        assert_eq!(egui_key_to_vk(Key::F1), Some(0x70));
        assert_eq!(egui_key_to_vk(Key::F5), Some(0x74));
        assert_eq!(egui_key_to_vk(Key::F12), Some(0x7B));
        // 常用命名键
        assert_eq!(egui_key_to_vk(Key::Space), Some(0x20));
        assert_eq!(egui_key_to_vk(Key::Delete), Some(0x2E));
        // 修饰键与未支持按键 → None(修饰键不作为热键主体)
        assert_eq!(egui_key_to_vk(Key::ControlLeft), None);
        assert_eq!(egui_key_to_vk(Key::SuperLeft), None);
        assert_eq!(egui_key_to_vk(Key::Escape), None);
    }

    #[test]
    fn modifiers_to_strings_covers_win_key() {
        assert_eq!(
            modifiers_to_strings(true, true, false, false),
            vec!["ctrl", "alt"]
        );
        assert_eq!(modifiers_to_strings(false, false, false, true), vec!["win"]);
        assert!(modifiers_to_strings(false, false, false, false).is_empty());
        assert_eq!(
            modifiers_to_strings(true, false, true, true),
            vec!["ctrl", "shift", "win"]
        );
    }

    #[test]
    fn action_label_covers_all_actions() {
        for action in [
            HotkeyAction::RotateTouch90,
            HotkeyAction::RotateTouchLeft,
            HotkeyAction::RotateTouchRight,
            HotkeyAction::RotateTouch0,
            HotkeyAction::RotateTouch180,
            HotkeyAction::ToggleAlwaysOnTop,
            HotkeyAction::Identify,
            HotkeyAction::Repair,
            HotkeyAction::CycleProfile,
        ] {
            assert!(!action_label(action).is_empty(), "{action:?} 缺中文名");
        }
    }

    #[test]
    fn hotkey_label_renders_modifiers_and_vk() {
        let hk = HotkeyBinding {
            action: HotkeyAction::RotateTouchLeft,
            modifiers: vec!["ctrl".into(), "alt".into()],
            vk: 0x25,
            enabled: true,
        };
        assert_eq!(hotkey_label(&hk), "Ctrl+Alt+←");
        // 修饰键大小写不敏感,输出按 Ctrl/Alt/Shift/Win 固定顺序;Win 修饰
        let hk_win = HotkeyBinding {
            modifiers: vec!["win".into(), "SHIFT".into()],
            vk: 0x54,
            ..hk.clone()
        };
        assert_eq!(hotkey_label(&hk_win), "Shift+Win+T");
        // 未知修饰键忽略;未知 vk 十六进制兜底
        let hk_odd = HotkeyBinding {
            modifiers: vec!["hyper".into()],
            vk: 0xB3,
            ..hk
        };
        assert_eq!(hotkey_label(&hk_odd), "0xB3");
    }
}
