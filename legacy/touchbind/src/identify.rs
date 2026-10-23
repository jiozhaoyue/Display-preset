//! 识别显示器:在每块屏幕上显示大编号浮层(egui 多 viewport,短暂显示后自动关闭)。
//! 编号与「显示器 N」命名一致(按位置行优先序),名称用短标签(自定义名 > EDID > 序号)。

use crate::state::UiState;

pub fn maybe_show(ctx: &egui::Context, st: &UiState) {
    let active = st
        .identify_until
        .map(|t| std::time::Instant::now() < t)
        .unwrap_or(false);
    if !active {
        return;
    }
    for d in st.displays.iter() {
        let id = egui::ViewportId(egui::Id::new(("touchbind-identify", d.gdi_name.clone())));
        let builder = egui::ViewportBuilder::default()
            .with_decorations(false)
            .with_resizable(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_active(false)
            .with_transparent(true)
            .with_position([
                d.pos.0 as f32 + d.w as f32 / 2.0 - 200.0,
                d.pos.1 as f32 + d.h as f32 / 2.0 - 200.0,
            ])
            .with_inner_size([400.0, 400.0]);
        // 大编号与「显示器 N」命名同源(按位置行优先序,而非枚举顺序)
        let number = st.ordinal_of(&d.gdi_name);
        let label = format!("{number}");
        // 短标签:自定义名 > EDID 名 > 序号;无名屏与编号重复时不再重复显示
        let name = st.short_label(&d.gdi_name);
        let show_name = name != label;
        ctx.show_viewport_deferred(id, builder, move |ui, _class| {
            egui::Frame::new()
                .fill(egui::Color32::from_rgba_unmultiplied(10, 12, 18, 210))
                .show(ui, |ui| {
                    ui.centered_and_justified(|ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(if show_name { 40.0 } else { 90.0 });
                            ui.label(
                                egui::RichText::new(label.clone())
                                    .size(220.0)
                                    .strong()
                                    .color(egui::Color32::from_rgb(0, 229, 208)),
                            );
                            if show_name {
                                ui.label(
                                    egui::RichText::new(name.clone())
                                        .size(22.0)
                                        .color(egui::Color32::from_rgb(200, 210, 220)),
                                );
                            }
                        });
                    });
                });
        });
    }
}
