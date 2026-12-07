use eframe::egui;
use sorahk::config::AppConfig;
use sorahk::gui::headless::{HeadlessGui, HeadlessOptions};
use sorahk::gui::types::Page;

fn label_position(frame: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
    fn find(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, label)),
            egui::Shape::Text(text) if text.galley.text() == label => {
                Some(text.pos + text.galley.rect.center().to_vec2())
            }
            _ => None,
        }
    }
    frame.shapes.iter().find_map(|shape| find(&shape.shape, label))
}

fn click(app: &mut HeadlessGui, position: egui::Pos2) -> egui::FullOutput {
    for pressed in [true, false] {
        app.headless.pending_events.extend([
            egui::Event::PointerMoved(position),
            egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        app.render_once();
    }
    app.warmup(3)
}

#[test]
fn both_trigger_preset_buttons_open_the_five_slots() {
    let config = AppConfig {
        guide_seen: true,
        dfo_player: false,
        ..AppConfig::default()
    };
    let preview = std::env::var_os("DFO_PRESET_PREVIEW").map(std::path::PathBuf::from);
    let options = HeadlessOptions {
        width: 820.0,
        height: 650.0,
        out_dir: preview.clone().unwrap_or_default(),
        ..HeadlessOptions::default()
    };
    let mut app = HeadlessGui::new(config, options).unwrap();
    app.gui.set_page(Page::TriggerRumble);
    let page = app.warmup(5);
    let save = click(&mut app, label_position(&page, "保存配置").unwrap());
    for slot in 1..=5 {
        assert!(label_position(&save, &format!("配置 {slot}")).is_some());
    }
    assert!(label_position(&save, "配置名称").is_some());
    if preview.is_some() {
        app.headless.shot(&save, "trigger-preset-save").unwrap();
    }

    let page = click(&mut app, label_position(&save, "取消").unwrap());
    let load = click(&mut app, label_position(&page, "读取配置").unwrap());
    for slot in 1..=5 {
        assert!(label_position(&load, &format!("配置 {slot}")).is_some());
    }
    assert!(label_position(&load, "这栏还没有保存配置。").is_some());
}
