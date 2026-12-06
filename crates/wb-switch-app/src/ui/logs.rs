//! 日志页：切换历史。

use eframe::egui;

use crate::app::App;
use crate::ui;
use wb_switch_core::modules::config::{fmt_ts, store_dir};

pub fn page(app: &mut App, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("切换记录").strong());
        ui.label(
            egui::RichText::new(format!("共 {} 条（最多显示 200 条）", app.logs.len()))
                .small()
                .weak(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("打开备份目录").clicked() {
                let _ = wb_switch_core::modules::process::reveal_dir(
                    &wb_switch_core::modules::config::backup_dir(),
                );
            }
            if ui
                .add_enabled(!app.logs.is_empty(), egui::Button::new("清空"))
                .clicked()
            {
                match app.store.clear_logs() {
                    Ok(()) => {
                        app.status = crate::app::Status::new("日志已清空", crate::app::Level::Ok);
                        app.refresh();
                    }
                    Err(error) => {
                        app.status = crate::app::Status::new(error, crate::app::Level::Err)
                    }
                }
            }
        });
    });
    ui.separator();

    if app.logs.is_empty() {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| {
            ui.label(egui::RichText::new("还没有切换记录").small().weak());
        });
        return;
    }

    let logs = app.logs.clone();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for log in &logs {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(if log.ok { "成功" } else { "失败" })
                            .small()
                            .strong()
                            .color(if log.ok { ui::OK } else { ui::DANGER }),
                    );
                    ui.label(egui::RichText::new(fmt_ts(log.at)).small().weak());
                    ui::variant_badge(ui, log.variant);
                    ui.label(egui::RichText::new(&log.account_name).small())
                        .on_hover_text(format!("账号 id：{}", log.account_id));
                    ui.label(egui::RichText::new(&log.message).small().weak());
                    ui.label(egui::RichText::new(format!("#{}", log.id)).small().weak());
                });
                if let Some(backup) = &log.backup_path {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(format!("备份 {backup}")).small().weak());
                    });
                }
                ui.separator();
            }
        });

    ui.add_space(2.0);
    ui.label(
        egui::RichText::new(format!("数据目录：{}", store_dir().display()))
            .small()
            .weak(),
    );
}
