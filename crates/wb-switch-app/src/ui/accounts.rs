//! 账号页：本机登录态、导入、列表与切换入口。

use eframe::egui;

use crate::app::{App, Dialog};
use crate::ui;
use wb_switch_core::modules::account::{Account, DisplayField};
use wb_switch_core::modules::auth_file;
use wb_switch_core::modules::config::fmt_ts_opt;
use wb_switch_core::modules::variant::Variant;

/// 卡片上的操作，先收集、循环结束后再执行，避免与账号列表的借用冲突。
enum Action {
    Switch(String),
    Note(String),
    Delete(String, String),
    Display(String, DisplayField),
    CopyJson(String),
}

pub fn page(app: &mut App, ui: &mut egui::Ui) {
    current_banner(app, ui);
    ui.add_space(4.0);
    toolbar(app, ui);
    ui.separator();

    let list: Vec<Account> = app.visible_accounts().into_iter().cloned().collect();
    if list.is_empty() {
        empty_state(app, ui);
        return;
    }

    let mut action: Option<Action> = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for account in &list {
                card(app, ui, account, &mut action);
                ui.add_space(6.0);
            }
        });

    match action {
        Some(Action::Switch(id)) => {
            app.dialog = Dialog::Switch {
                id,
                close: app.auto_close,
                launch: app.auto_launch,
                backup: app.backup,
            };
        }
        Some(Action::Note(id)) => {
            let text = app
                .accounts
                .iter()
                .find(|account| account.id == id)
                .and_then(|account| account.note.clone())
                .unwrap_or_default();
            app.dialog = Dialog::Note { id, text };
        }
        Some(Action::Delete(id, title)) => {
            app.dialog = Dialog::Delete { id, title };
        }
        Some(Action::Display(id, field)) => {
            if let Err(error) = app.store.set_display_field(&id, field) {
                app.status = crate::app::Status::new(error, crate::app::Level::Err);
            } else {
                app.refresh();
            }
        }
        Some(Action::CopyJson(id)) => {
            if let Some(account) = app.accounts.iter().find(|account| account.id == id) {
                ui.ctx().copy_text(account.to_export_json().to_string());
                app.status =
                    crate::app::Status::new("已复制账号 JSON（含凭据）", crate::app::Level::Ok);
            }
        }
        None => {}
    }
}

/// 顶部：本机当前登录态。
fn current_banner(app: &App, ui: &mut egui::Ui) {
    ui.group(|ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("本机当前登录").strong());
            ui.add_space(8.0);
            for variant in Variant::ALL {
                let snapshot = app.current_of(variant);
                ui::variant_badge(ui, variant);
                if snapshot.present {
                    ui.label(egui::RichText::new(&snapshot.title).small());
                    if let Some(uid) = &snapshot.uid {
                        // 昵称被客户端加密时标题就是 uid 前缀，不必再重复一遍完整 uid。
                        let short: String = uid.chars().take(8).collect();
                        if !snapshot.title.starts_with(&short) {
                            ui.label(egui::RichText::new(uid).small().weak());
                        }
                    }
                    ui::expiry_chip(ui, snapshot.expires_at);
                    if snapshot.matched.is_none() {
                        ui.label(egui::RichText::new("（未入库）").small().color(ui::WARN));
                    }
                } else {
                    ui.label(egui::RichText::new("未登录").small().weak());
                }
                ui.add_space(12.0);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("认证目录")
                    .on_hover_text(auth_file::auth_path(Variant::Cn).display().to_string())
                    .clicked()
                {
                    let _ = wb_switch_core::modules::process::reveal_dir(&Variant::Cn.auth_dir());
                }
            });
        });
    });
}

fn toolbar(app: &mut App, ui: &mut egui::Ui) {
    ui.horizontal_wrapped(|ui| {
        if ui
            .button("导入本机登录")
            .on_hover_text("从当前 WorkBuddy 登录态读取账号（国内版）")
            .clicked()
        {
            app.import_local(Variant::Cn);
        }
        if ui
            .button("导入国际版登录")
            .on_hover_text("从 WorkBuddy AI 登录态读取账号")
            .clicked()
        {
            app.import_local(Variant::Ai);
        }
        if ui.button("粘贴导入").clicked() {
            app.dialog = Dialog::ImportJson {
                text: String::new(),
                error: None,
            };
        }
        let has_accounts = !app.accounts.is_empty();
        if ui
            .add_enabled(has_accounts, egui::Button::new("导出"))
            .on_hover_text("导出全部账号为 JSON（含凭据）")
            .clicked()
        {
            let json = app.export_json();
            app.dialog = Dialog::Export { json };
        }

        ui.separator();

        ui.label(egui::RichText::new("搜索").small().weak());
        ui.add(
            egui::TextEdit::singleline(&mut app.query)
                .desired_width(150.0)
                .hint_text("名称 / uid / 备注"),
        );

        egui::ComboBox::from_id_salt("filter")
            .selected_text(match app.filter {
                None => "全部档位",
                Some(Variant::Cn) => "国内版",
                Some(Variant::Ai) => "国际版",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut app.filter, None, "全部档位");
                ui.selectable_value(&mut app.filter, Some(Variant::Cn), "国内版");
                ui.selectable_value(&mut app.filter, Some(Variant::Ai), "国际版");
            });

        egui::ComboBox::from_id_salt("sort")
            .selected_text(app.sort.label())
            .show_ui(ui, |ui| {
                for mode in [
                    crate::app::SortMode::Recent,
                    crate::app::SortMode::Expiry,
                    crate::app::SortMode::Name,
                ] {
                    ui.selectable_value(&mut app.sort, mode, mode.label());
                }
            });
    });
}

fn empty_state(app: &mut App, ui: &mut egui::Ui) {
    ui.add_space(40.0);
    ui.vertical_centered(|ui| {
        ui.label(egui::RichText::new("账号库还是空的").size(16.0).strong());
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(
                "先在 WorkBuddy 登录一个账号，再点「导入本机登录」；\n也可以「粘贴导入」官方认证文件或本程序导出的 JSON。",
            )
            .small()
            .weak(),
        );
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.add_space(ui.available_width() / 2.0 - 120.0);
            if ui.button("导入本机登录（国内版）").clicked() {
                app.import_local(Variant::Cn);
            }
            if ui.button("导入国际版").clicked() {
                app.import_local(Variant::Ai);
            }
        });
    });
}

fn card(app: &App, ui: &mut egui::Ui, account: &Account, action: &mut Option<Action>) {
    let is_current = app.is_current(account);
    let (expiry, days) = wb_switch_core::modules::config::expiry_text(account.expires_at);

    ui.group(|ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(account.title()).size(15.0).strong());
            ui::variant_badge(ui, account.variant);
            if is_current {
                ui.label(
                    egui::RichText::new("当前登录")
                        .small()
                        .strong()
                        .color(ui::OK),
                );
            }
            if account.token_is_encrypted() {
                ui.label(egui::RichText::new("加密凭据").small().color(ui::WARN))
                    .on_hover_text(
                        "该账号的 token 由客户端加密保存，只能原样写回，不能用于联网查询",
                    );
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let busy = app.job.is_some();
                if ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(if is_current { "重新写入" } else { "切换" }),
                    )
                    .clicked()
                {
                    *action = Some(Action::Switch(account.id.clone()));
                }
                if ui.small_button("删除").clicked() {
                    *action = Some(Action::Delete(account.id.clone(), account.title()));
                }
                if ui.small_button("备注").clicked() {
                    *action = Some(Action::Note(account.id.clone()));
                }
                egui::ComboBox::from_id_salt(format!("display-{}", account.id))
                    .selected_text(format!("显示：{}", account.display_field.label()))
                    .width(110.0)
                    .show_ui(ui, |ui| {
                        for field in [
                            DisplayField::Auto,
                            DisplayField::Note,
                            DisplayField::Nickname,
                            DisplayField::Phone,
                        ] {
                            if ui
                                .selectable_label(account.display_field == field, field.label())
                                .clicked()
                            {
                                *action = Some(Action::Display(account.id.clone(), field));
                            }
                        }
                    });
                if ui.small_button("复制").clicked() {
                    *action = Some(Action::CopyJson(account.id.clone()));
                }
            });
        });

        ui.horizontal_wrapped(|ui| {
            ui::kv(ui, "uid", account.uid.as_deref().unwrap_or("—"));
            ui::kv(ui, "域名", account.domain.as_deref().unwrap_or("—"));
            if let Some(note) = &account.note {
                ui::kv(ui, "备注", note);
            }
            if account.enterprise_name.is_some() {
                ui::kv(
                    ui,
                    "企业",
                    account.enterprise_name.as_deref().unwrap_or("—"),
                );
            }
        });

        ui.horizontal_wrapped(|ui| {
            let color = match days {
                Some(days) if days < 0 => ui::DANGER,
                Some(0..=7) => ui::WARN,
                Some(_) => ui::OK,
                None => ui.visuals().weak_text_color(),
            };
            ui.label(
                egui::RichText::new(format!("凭据 {expiry}"))
                    .small()
                    .color(color),
            );
            ui.label(
                egui::RichText::new(format!("到期 {}", fmt_ts_opt(account.expires_at)))
                    .small()
                    .weak(),
            );
            if let Some(last) = account.last_switch_at {
                ui.label(
                    egui::RichText::new(format!("上次切换 {}", fmt_ts_opt(Some(last))))
                        .small()
                        .weak(),
                );
            }
        });
    });
}
