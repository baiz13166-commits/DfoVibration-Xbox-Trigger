use crate::config::{TriggerMotorConfig, TriggerRumbleMode};

use super::theme::{SP_M, SP_XS, Theme};
use super::{SorahkGui, egui, widgets};

impl SorahkGui {
    pub(super) fn render_trigger_rumble_page(&mut self, ui: &mut egui::Ui) {
        let th = self.theme();
        let mut config = self.backend.with_config(|c| c.trigger_rumble);

        let left_changed = motor_card(ui, &th, "左扳机 LT", &mut config.left);
        ui.add_space(SP_M);
        let right_changed = motor_card(ui, &th, "右扳机 RT", &mut config.right);
        if left_changed || right_changed {
            self.backend.update_trigger_rumble(config);
        }

        if [config.left, config.right].iter().any(|side| side.strength_range().1 > 0) {
            ui.add_space(SP_XS);
            let status = if self.backend.trigger_rumble_waiting_game() {
                "等待白名单游戏进入前台"
            } else if self.backend.trigger_rumble_connected() {
                "已检测到 Xbox 手柄，可以按 LT 或 RT 试震"
            } else {
                "等待 Xbox 手柄连接"
            };
            ui.label(th.hint_text(status));
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        }
    }
}

fn motor_card(ui: &mut egui::Ui, th: &Theme, title: &str, config: &mut TriggerMotorConfig) -> bool {
    let mut edited = false;
    ui.push_id(title, |ui| {
        th.card(ui, None, |ui| {
            ui.horizontal(|ui| {
                ui.label(th.h2(title));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    edited |= widgets::switch(ui, th, &mut config.enabled)
                        .on_hover_text(title)
                        .changed();
                    ui.add_space(SP_XS);
                    ui.label(th.hint_text(if config.enabled { "已开启" } else { "已关闭" }));
                });
            });
            ui.add_space(SP_XS);
            edited |= range_slider(ui, th, "扳机行程", &mut config.travel_start, &mut config.travel_end);
            edited |= range_slider(ui, th, "震动力度", &mut config.min_strength, &mut config.max_strength);

            ui.add_space(SP_XS);
            ui.horizontal(|ui| {
                edited |= ui.selectable_value(&mut config.mode, TriggerRumbleMode::Hold, "按住持续震").changed();
                edited |= ui.selectable_value(&mut config.mode, TriggerRumbleMode::Pulse, "单次震动").changed();
            });
            let (tail, hint) = match config.mode {
                TriggerRumbleMode::Hold => (
                    &mut config.release_ms,
                    "超过行程上限时保持最大力度，松手时沿曲线回落。",
                ),
                TriggerRumbleMode::Pulse => (
                    &mut config.pulse_ms,
                    "扣到行程上限后开始计时停止，完全松开后可再触发。",
                ),
            };
            edited |= ui
                .add(egui::Slider::new(tail, 0..=1000).suffix(" ms").step_by(10.0).text("结束后延续"))
                .changed();
            ui.label(th.hint_text(hint));
        });
    });
    edited
}

fn range_slider(ui: &mut egui::Ui, th: &Theme, label: &str, start: &mut u32, end: &mut u32) -> bool {
    *end = (*end).min(100);
    *start = (*start).min(*end);
    let before = (*start, *end);

    ui.push_id(label, |ui| {
        ui.horizontal(|ui| {
            ui.add_sized([83.0, 23.0], egui::Label::new(th.hint_text(label)));
            let (rect, response) = ui.allocate_exact_size(
                egui::vec2(265.0, 26.0),
                egui::Sense::click_and_drag(),
            );
            let track = rect.shrink2(egui::vec2(9.0, 0.0));
            let thumb_x = |value| track.left() + track.width() * value as f32 / 100.0;
            let thumb_id = response.id.with("upper_thumb");

            if let Some(pointer) = response.interact_pointer_pos() {
                if response.drag_started() || response.clicked() {
                    let origin = ui.input(|input| input.pointer.press_origin()).unwrap_or(pointer);
                    let upper = origin.x >= (thumb_x(*start) + thumb_x(*end)) * 0.5;
                    ui.data_mut(|data| data.insert_temp(thumb_id, upper));
                }
                if response.dragged() || response.drag_started() || response.clicked() {
                    let value = ((pointer.x - track.left()) / track.width() * 100.0)
                        .round().clamp(0.0, 100.0) as u32;
                    if ui.data_mut(|data| data.get_temp::<bool>(thumb_id)).unwrap_or(false) {
                        *end = value.max(*start);
                    } else {
                        *start = value.min(*end);
                    }
                }
            }

            let center = track.center().y;
            let bar = |x0, x1| egui::Rect::from_min_max(
                egui::pos2(x0, center - 2.0),
                egui::pos2(x1, center + 2.0),
            );
            let painter = ui.painter();
            painter.rect_filled(bar(track.left(), track.right()), 2.0, th.faint);
            painter.rect_filled(bar(thumb_x(*start), thumb_x(*end)), 2.0, th.accent);
            for value in [*start, *end] {
                painter.circle(
                    egui::pos2(thumb_x(value), center),
                    6.0,
                    th.card,
                    egui::Stroke::new(1.5, th.accent),
                );
            }

            ui.add(egui::DragValue::new(start).range(0..=*end).suffix("%"))
                .on_hover_text("下限");
            ui.label(th.hint_text("–"));
            ui.add(egui::DragValue::new(end).range(*start..=100).suffix("%"))
                .on_hover_text("上限");
        });
    });
    before != (*start, *end)
}
