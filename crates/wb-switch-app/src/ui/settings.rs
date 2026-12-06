//! 设置页：切换行为、路径与版本检查。

use eframe::egui;

use crate::app::{App, Dialog};
use crate::ui;
use wb_switch_core::modules::auth_file;
use wb_switch_core::modules::config::{backup_dir, db_path, store_dir};
use wb_switch_core::modules::update::{self, REPO};
use wb_switch_core::modules::variant::Variant;

pub fn page(app: &mut App, ui: &mut egui::Ui) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            switch_settings(app, ui);
            ui.add_space(10.0);
            paths(app, ui);
            ui.add_space(10.0);
            version(app, ui);
            ui.add_space(10.0);
            about(app, ui);
        });
}

fn switch_settings(app: &mut App, ui: &mut egui::Ui) {
    ui.group(|ui| {
        ui.label(egui::RichText::new("切换行为").strong());
        ui.add_space(4.0);
        let mut close = app.auto_close;
        let mut launch = app.auto_launch;
        let mut backup = app.backup;

        if ui
            .checkbox(&mut close, "写入前关闭客户端")
            .on_hover_text("不关闭时，客户端退出会把旧登录态写回，切换可能不生效")
            .changed()
        {
            app.auto_close = close;
            app.persist_setting("auto_close", close);
        }
        if ui
            .checkbox(&mut backup, "覆盖前备份当前认证文件")
            .on_hover_text(format!("备份保存到 {}", backup_dir().display()))
            .changed()
        {
            app.backup = backup;
            app.persist_setting("backup", backup);
        }
        if ui.checkbox(&mut launch, "写入后重新启动客户端").changed() {
            app.auto_launch = launch;
            app.persist_setting("auto_launch", launch);
        }
        ui.label(
            egui::RichText::new("以上为「切换」弹窗的默认勾选状态，可按次调整。")
                .small()
                .weak(),
        );
    });
}

fn paths(_app: &mut App, ui: &mut egui::Ui) {
    ui.group(|ui| {
        ui.label(egui::RichText::new("数据位置").strong());
        ui.add_space(4.0);
        ui::kv(ui, "数据库", &db_path().display().to_string());
        ui::kv(ui, "备份目录", &backup_dir().display().to_string());
        for variant in Variant::ALL {
            ui::kv(
                ui,
                &format!("{}登录态", variant.label()),
                &auth_file::auth_path(variant).display().to_string(),
            );
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button("打开数据目录").clicked() {
                let _ = wb_switch_core::modules::process::reveal_dir(&store_dir());
            }
            if ui.button("打开认证目录").clicked() {
                let _ = wb_switch_core::modules::process::reveal_dir(&Variant::Cn.auth_dir());
            }
        });
        ui.label(
            egui::RichText::new("可用环境变量 WB_SWITCHER_HOME / WB_SWITCHER_DB 覆盖路径。")
                .small()
                .weak(),
        );
    });
}

fn version(app: &mut App, ui: &mut egui::Ui) {
    ui.group(|ui| {
        ui.label(egui::RichText::new("版本").strong());
        ui.add_space(4.0);
        ui::kv(ui, "当前版本", update::CURRENT_VERSION);
        ui::kv(ui, "仓库", REPO);
        ui::kv(ui, "上次检查", &app.last_checked_text());

        if let Some(latest) = &app.update.latest {
            let newer = update::is_newer(&latest.tag, update::CURRENT_VERSION);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("远端版本").small().weak());
                ui.label(egui::RichText::new(&latest.tag).small().color(if newer {
                    ui::WARN
                } else {
                    ui::OK
                }));
                if newer {
                    ui.label(egui::RichText::new("有新版本").small().color(ui::WARN));
                }
                if latest.source == "tag" {
                    ui.label(egui::RichText::new("（来自 Tags）").small().weak());
                }
            });
            if !latest.published_at.is_empty() {
                ui.label(
                    egui::RichText::new(format!("发布时间 {}", latest.published_at))
                        .small()
                        .weak(),
                );
            }
            if !latest.notes.is_empty() {
                ui.add(
                    egui::Label::new(egui::RichText::new(&latest.notes).small().weak())
                        .wrap_mode(egui::TextWrapMode::Truncate),
                )
                .on_hover_text(&latest.notes);
            }
        }
        if let Some(error) = &app.update.error {
            ui.colored_label(ui::DANGER, error);
        }

        ui.horizontal(|ui| {
            let busy = app.job.is_some();
            if ui
                .add_enabled(!busy, egui::Button::new("检查更新"))
                .clicked()
            {
                app.check_update();
            }
            if ui.button("打开发布页").clicked() {
                let _ = wb_switch_core::modules::process::open_url(&format!(
                    "https://github.com/{REPO}/releases"
                ));
            }
        });
        ui.label(
            egui::RichText::new("只做版本提示，不自动下载替换可执行文件。")
                .small()
                .weak(),
        );
    });
}

fn about(app: &mut App, ui: &mut egui::Ui) {
    ui.group(|ui| {
        ui.label(egui::RichText::new("关于").strong());
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(
                "wb-switcher 是 Rust + egui + SQLite 的独立重写实现，单 exe、无 WebView。\n\
                 只在本机读写 WorkBuddy 的登录态文件，不联网上传任何凭据。",
            )
            .small()
            .weak(),
        );
        ui.add_space(4.0);
        if ui.button("查看详情").clicked() {
            app.dialog = Dialog::About;
        }
    });
}
