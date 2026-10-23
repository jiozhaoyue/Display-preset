//! 显示器布局图(egui::Painter):把各显示器的虚拟桌面位置等比画成圆角矩形,
//! 标注友好名(短标签)与主屏/触控徽标色点;支持点击选中与拖拽排列
//! (吸附其他屏边缘/中线,释放后由 app 发 Command::ApplyLayout 应用,
//! 坐标原样含负值;应用成功后 worker 刷新枚举,图中位置自然与系统一致)。
//! 几何换算为纯函数,可全平台单测。

use crate::state::UiState;

/// 布局图最大高度(屏幕像素)
pub const MAX_HEIGHT: f32 = 180.0;
/// 图内容与图区边缘的留白(屏幕像素)
const MARGIN: f32 = 10.0;
/// 拖拽吸附阈值(屏幕像素):位移后的边/中线与其他屏对齐距离不超过该值时吸附
const SNAP_THRESHOLD: f32 = 12.0;
/// 最大缩放比:包围盒很小时(如单块小屏)避免画得过大
const MAX_SCALE: f32 = 0.3;

/// 拖拽瞬时状态(app 持有,跨帧保存)
#[derive(Default)]
pub struct MapState {
    /// 正在拖拽:(显示器 gdi, 累计位移(屏幕像素,吸附前))
    pub drag: Option<(String, egui::Vec2)>,
}

/// 一帧的交互结果(由 app 转成 Command)
#[derive(Default)]
pub struct MapResult {
    /// 点击/开始拖拽选中的显示器 gdi
    pub clicked: Option<String>,
    /// 拖拽释放且位置有实际变化:全部屏的新位置(gdi → (x,y),坐标原样含负值)
    pub apply_layout: Option<Vec<(String, (i32, i32))>>,
}

/// 虚拟桌面矩形(显示器原始像素,f32 便于几何运算)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VRect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl VRect {
    pub fn from_pos_wh(pos: (i32, i32), w: i32, h: i32) -> Self {
        VRect {
            x0: pos.0 as f32,
            y0: pos.1 as f32,
            x1: pos.0 as f32 + w.max(0) as f32,
            y1: pos.1 as f32 + h.max(0) as f32,
        }
    }
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x0 && x <= self.x1 && y >= self.y0 && y <= self.y1
    }
}

/// 等比缩放结果:scale(屏幕像素 / 虚拟像素)、包围盒虚拟原点、
/// 各屏图上矩形(相对图内容原点,未含边距)与内容屏幕尺寸。
pub struct MapGeom {
    pub scale: f32,
    pub min_x: f32,
    pub min_y: f32,
    /// 各屏图上矩形(与输入同序;相对图内容原点)
    pub rects: Vec<egui::Rect>,
    /// 图内容的屏幕尺寸(未含边距)
    pub content: egui::Vec2,
}

/// 纯几何:把各屏虚拟矩形等比缩放进可用空间,内容在可用空间内居中。
/// 返回 None = 无显示器、可用空间非法或包围盒退化(宽/高 ≤ 0)。
pub fn fit_map(rects: &[VRect], avail_w: f32, avail_h: f32) -> Option<MapGeom> {
    if rects.is_empty() || avail_w <= 0.0 || avail_h <= 0.0 {
        return None;
    }
    let min_x = rects.iter().map(|r| r.x0).fold(f32::INFINITY, f32::min);
    let min_y = rects.iter().map(|r| r.y0).fold(f32::INFINITY, f32::min);
    let max_x = rects.iter().map(|r| r.x1).fold(f32::NEG_INFINITY, f32::max);
    let max_y = rects.iter().map(|r| r.y1).fold(f32::NEG_INFINITY, f32::max);
    let bw = max_x - min_x;
    let bh = max_y - min_y;
    if bw <= 0.0 || bh <= 0.0 {
        return None;
    }
    let scale = (avail_w / bw).min(avail_h / bh).min(MAX_SCALE);
    let content = egui::vec2(bw * scale, bh * scale);
    let off = egui::vec2((avail_w - content.x) / 2.0, (avail_h - content.y) / 2.0);
    let mapped = rects
        .iter()
        .map(|r| {
            egui::Rect::from_min_size(
                egui::pos2(
                    off.x + (r.x0 - min_x) * scale,
                    off.y + (r.y0 - min_y) * scale,
                ),
                egui::vec2((r.x1 - r.x0) * scale, (r.y1 - r.y0) * scale),
            )
        })
        .collect();
    Some(MapGeom {
        scale,
        min_x,
        min_y,
        content,
        rects: mapped,
    })
}

/// 纯几何:拖拽吸附。`dragged` = 被拖屏位移后的图上矩形,`others` = 其余屏的
/// 图上矩形;对 x/y 各自在被拖屏的 左/中/右(上/中/下)线与其他屏的边/中线之间
/// 找阈值内最近对齐并整体修正位移。返回吸附后的位移(屏幕像素)。
pub fn snap_delta(dragged: egui::Rect, others: &[egui::Rect], delta: egui::Vec2) -> egui::Vec2 {
    let mut out = delta;
    let dx_lines = [dragged.left(), dragged.center().x, dragged.right()];
    let dy_lines = [dragged.top(), dragged.center().y, dragged.bottom()];
    let mut best_x: Option<f32> = None;
    let mut best_y: Option<f32> = None;
    for r in others {
        for &l in &dx_lines {
            for &o in &[r.left(), r.center().x, r.right()] {
                let adj = o - l;
                if adj.abs() <= SNAP_THRESHOLD && best_x.is_none_or(|b| adj.abs() < b.abs()) {
                    best_x = Some(adj);
                }
            }
        }
        for &l in &dy_lines {
            for &o in &[r.top(), r.center().y, r.bottom()] {
                let adj = o - l;
                if adj.abs() <= SNAP_THRESHOLD && best_y.is_none_or(|b| adj.abs() < b.abs()) {
                    best_y = Some(adj);
                }
            }
        }
    }
    if let Some(adj) = best_x {
        out.x += adj;
    }
    if let Some(adj) = best_y {
        out.y += adj;
    }
    out
}

/// 绘制布局图并处理交互。`selected` = 当前选中 gdi(高亮描边);
/// 拖拽瞬时状态保存在 `map`(跨帧),交互结果经 [`MapResult`] 返回。
pub fn show(
    ui: &mut egui::Ui,
    st: &UiState,
    selected: Option<&str>,
    map: &mut MapState,
) -> MapResult {
    let mut result = MapResult::default();
    let avail_w = ui.available_width();
    if st.displays.is_empty() || avail_w <= 2.0 * MARGIN {
        return result;
    }
    let vrects: Vec<VRect> = st
        .displays
        .iter()
        .map(|d| VRect::from_pos_wh(d.pos, d.w, d.h))
        .collect();
    let Some(geom) = fit_map(&vrects, avail_w - 2.0 * MARGIN, MAX_HEIGHT - 2.0 * MARGIN) else {
        return result;
    };
    let size = egui::vec2(avail_w, (geom.content.y + 2.0 * MARGIN).min(MAX_HEIGHT));
    let (area, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    let inner_origin = area.min + egui::vec2(MARGIN, MARGIN);
    let painter = ui.painter_at(area);
    painter.rect_filled(area, 6, egui::Color32::from_rgb(12, 14, 20));

    // 命中测试:指针 → 虚拟坐标 → 显示器下标
    let hit = response.interact_pointer_pos().and_then(|p| {
        let vx = (p.x - inner_origin.x) / geom.scale + geom.min_x;
        let vy = (p.y - inner_origin.y) / geom.scale + geom.min_y;
        vrects.iter().position(|r| r.contains(vx, vy))
    });

    if response.clicked() {
        if let Some(i) = hit {
            result.clicked = Some(st.displays[i].gdi_name.clone());
        }
    }
    if response.drag_started() {
        if let Some(i) = hit {
            result.clicked = Some(st.displays[i].gdi_name.clone());
            map.drag = Some((st.displays[i].gdi_name.clone(), egui::Vec2::ZERO));
        }
    }
    if response.dragged() {
        if let Some((_, delta)) = &mut map.drag {
            *delta += response.drag_delta();
        }
    }

    // 本帧拖拽显示用位移(吸附后;drag_stopped 时也用它换算最终位置)
    let drag_disp: Option<(usize, egui::Vec2)> = match &map.drag {
        Some((gdi, delta)) => st
            .displays
            .iter()
            .position(|d| d.gdi_name == *gdi)
            .map(|i| {
                let others: Vec<egui::Rect> = geom
                    .rects
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != i)
                    .map(|(_, r)| *r)
                    .collect();
                let moved = geom.rects[i].translate(*delta);
                (i, snap_delta(moved, &others, *delta))
            }),
        None => None,
    };

    if response.drag_stopped() {
        if let Some((i, snapped)) = drag_disp {
            let d = &st.displays[i];
            let new_x = (d.pos.0 as f32 + snapped.x / geom.scale).round() as i32;
            let new_y = (d.pos.1 as f32 + snapped.y / geom.scale).round() as i32;
            if (new_x, new_y) != d.pos {
                result.apply_layout = Some(
                    st.displays
                        .iter()
                        .map(|dd| {
                            if dd.gdi_name == d.gdi_name {
                                (dd.gdi_name.clone(), (new_x, new_y))
                            } else {
                                (dd.gdi_name.clone(), dd.pos)
                            }
                        })
                        .collect(),
                );
            }
        }
        map.drag = None;
    }

    // 绘制各屏
    for (i, d) in st.displays.iter().enumerate() {
        let mut rect = geom.rects[i];
        if let Some((di, delta)) = &drag_disp {
            if *di == i {
                rect = rect.translate(*delta);
            }
        }
        let rect = rect.translate(inner_origin.to_vec2());
        let dragging_this = drag_disp.is_some_and(|(di, _)| di == i);
        let is_sel = selected == Some(d.gdi_name.as_str()) || dragging_this;
        let (fill, stroke_color, stroke_w, text_color) = if is_sel {
            (
                egui::Color32::from_rgb(22, 42, 44),
                egui::Color32::from_rgb(0, 229, 208),
                1.6,
                egui::Color32::from_rgb(0, 229, 208),
            )
        } else {
            (
                egui::Color32::from_rgb(24, 28, 38),
                egui::Color32::from_rgb(50, 58, 72),
                1.0,
                egui::Color32::from_rgb(200, 210, 220),
            )
        };
        painter.rect_filled(rect, 5, fill);
        painter.rect_stroke(
            rect,
            5,
            egui::Stroke::new(stroke_w, stroke_color),
            egui::StrokeKind::Inside,
        );
        // 徽标色点:主屏蓝 / 触控青(矩形左上角)
        if d.primary {
            painter.circle_filled(
                rect.left_top() + egui::vec2(6.0, 6.0),
                3.0,
                egui::Color32::from_rgb(110, 160, 240),
            );
        }
        if st.is_tv(d) {
            painter.circle_filled(
                rect.left_top() + egui::vec2(15.0, 6.0),
                3.0,
                egui::Color32::from_rgb(0, 200, 180),
            );
        }
        // 友好名(短标签):矩形足够宽时居中显示
        if rect.width() > 24.0 {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                st.short_label(&d.gdi_name),
                egui::FontId::proportional(11.0),
                text_color,
            );
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x0: f32, y0: f32, x1: f32, y1: f32) -> VRect {
        VRect { x0, y0, x1, y1 }
    }

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> egui::Rect {
        egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1))
    }

    #[test]
    fn fit_map_scales_to_width_and_centers() {
        // 两块 1920x1080 并排:bbox 3840x1080,宽度是约束
        let rects = [r(0.0, 0.0, 1920.0, 1080.0), r(1920.0, 0.0, 3840.0, 1080.0)];
        let avail_w = 380.0;
        let avail_h = MAX_HEIGHT - 2.0 * MARGIN;
        let g = fit_map(&rects, avail_w, avail_h).unwrap();
        assert!((g.scale - avail_w / 3840.0).abs() < 1e-4);
        assert!((g.content.x - avail_w).abs() < 1e-4);
        assert!((g.content.y - 1080.0 * g.scale).abs() < 1e-4);
        // 两屏在图上紧贴
        assert!((g.rects[1].left() - g.rects[0].right()).abs() < 1e-4);
        // 垂直居中:上下留白相等
        assert!((g.rects[0].top() - (avail_h - g.content.y) / 2.0).abs() < 1e-4);
    }

    #[test]
    fn fit_map_height_constrained_and_max_scale_capped() {
        // 竖屏长条(1080x3840):高度是约束
        let g = fit_map(&[r(0.0, 0.0, 1080.0, 3840.0)], 380.0, 160.0).unwrap();
        assert!((g.scale - 160.0 / 3840.0).abs() < 1e-4);
        // 小屏:MAX_SCALE 封顶,避免画得过大
        let g = fit_map(&[r(0.0, 0.0, 400.0, 300.0)], 380.0, 160.0).unwrap();
        assert!((g.scale - MAX_SCALE).abs() < 1e-6);
    }

    #[test]
    fn fit_map_keeps_negative_positions_aligned() {
        // 副屏在主屏左侧(负坐标):相对位置与虚拟原点保持
        let rects = [r(-1920.0, 0.0, 0.0, 1080.0), r(0.0, 0.0, 1920.0, 1080.0)];
        let g = fit_map(&rects, 380.0, 160.0).unwrap();
        assert!((g.rects[1].left() - g.rects[0].right()).abs() < 1e-4);
        assert!((g.min_x - (-1920.0)).abs() < 1e-6);
    }

    #[test]
    fn fit_map_rejects_empty_and_degenerate() {
        assert!(fit_map(&[], 380.0, 160.0).is_none());
        assert!(fit_map(&[r(0.0, 0.0, 0.0, 0.0)], 380.0, 160.0).is_none());
        assert!(fit_map(&[r(0.0, 0.0, 100.0, 100.0)], 0.0, 160.0).is_none());
    }

    #[test]
    fn snap_delta_aligns_edges_within_threshold() {
        let target = rect(0.0, 0.0, 100.0, 60.0);
        let other = rect(190.0, 0.0, 290.0, 60.0);
        // 位移 88:被拖屏右缘 188 与对方左缘 190 差 2 ≤ 12 → 吸附到相接
        let delta = egui::vec2(88.0, 0.0);
        let snapped = snap_delta(target.translate(delta), &[other], delta);
        assert!((snapped.x - 90.0).abs() < 1e-4, "实际 {snapped:?}");
        assert!((snapped.y - 0.0).abs() < 1e-6);
    }

    #[test]
    fn snap_delta_ignores_beyond_threshold() {
        let target = rect(0.0, 0.0, 100.0, 60.0);
        let other = rect(190.0, 0.0, 290.0, 60.0);
        // 位移 70:最近对齐差 20 > 12 → 不吸附
        let delta = egui::vec2(70.0, 0.0);
        let snapped = snap_delta(target.translate(delta), &[other], delta);
        assert!((snapped.x - 70.0).abs() < 1e-6, "实际 {snapped:?}");
        assert!((snapped.y - 0.0).abs() < 1e-6);
    }

    #[test]
    fn snap_delta_aligns_midlines_independently() {
        let target = rect(0.0, 0.0, 100.0, 60.0);
        // y 位移 25:被拖屏中线 55 与对方中线 60 差 5 → y 吸附;x 无候选保持
        let delta = egui::vec2(0.0, 25.0);
        let other = rect(300.0, 30.0, 400.0, 90.0);
        let snapped = snap_delta(target.translate(delta), &[other], delta);
        assert!((snapped.y - 30.0).abs() < 1e-4, "实际 {snapped:?}");
        assert!((snapped.x - 0.0).abs() < 1e-6);
    }

    #[test]
    fn snap_delta_picks_nearest_candidate() {
        let target = rect(0.0, 0.0, 100.0, 60.0);
        // 两个候选:差 3 与差 8 → 取最近的 3
        let delta = egui::vec2(89.0, 0.0);
        let others = [
            rect(190.0, 0.0, 290.0, 60.0),
            rect(195.0, 200.0, 295.0, 260.0),
        ];
        let snapped = snap_delta(target.translate(delta), &others, delta);
        assert!((snapped.x - 90.0).abs() < 1e-4, "实际 {snapped:?}");
    }

    #[test]
    fn vrect_contains_and_from_pos_wh() {
        let vr = VRect::from_pos_wh((-1920, -100), 1920, 1080);
        assert_eq!(vr, r(-1920.0, -100.0, 0.0, 980.0));
        assert!(vr.contains(-1.0, 0.0));
        assert!(vr.contains(-1920.0, -100.0));
        assert!(!vr.contains(0.1, 0.0));
        // 非法宽高钳为 0
        assert_eq!(VRect::from_pos_wh((0, 0), -5, 10), r(0.0, 0.0, 0.0, 10.0));
    }
}
