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

        if (config.left.enabled && config.left.strength > 0)
            || (config.right.enabled && config.right.strength > 0)
        {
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
            config.strength = config.strength.min(100);
            edited |= ui
                .add(egui::Slider::new(&mut config.strength, 0..=100).suffix("%").text("震动力度"))
                .changed();

            ui.add_space(SP_XS);
            ui.horizontal(|ui| {
                edited |= ui.selectable_value(&mut config.mode, TriggerRumbleMode::Hold, "按住持续震").changed();
                edited |= ui.selectable_value(&mut config.mode, TriggerRumbleMode::Pulse, "按下震一下").changed();
            });
            let slider = match config.mode {
                TriggerRumbleMode::Hold => egui::Slider::new(&mut config.release_ms, 0..=1000)
                    .text("松手后延续"),
                TriggerRumbleMode::Pulse => egui::Slider::new(&mut config.pulse_ms, 40..=1000)
                    .text("单次震动时长"),
            };
            edited |= ui.add(slider.suffix(" ms").step_by(10.0)).changed();
        });
    });
    edited
}
