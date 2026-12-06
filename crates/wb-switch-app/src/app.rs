//! 应用状态与主循环。

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

use eframe::egui;
use serde_json::Value;

use crate::ui;
use wb_switch_core::modules::account::Account;
use wb_switch_core::modules::auth_file;
use wb_switch_core::modules::config::{fmt_ts_opt, now_ms};
use wb_switch_core::modules::store::Store;
use wb_switch_core::modules::switch::{self, Options, Outcome};
use wb_switch_core::modules::update::{self, RemoteVersion};
use wb_switch_core::modules::variant::Variant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Accounts,
    Logs,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortMode {
    Recent,
    Expiry,
    Name,
}

impl SortMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Recent => "最近切换",
            Self::Expiry => "到期时间",
            Self::Name => "名称",
        }
    }
}

/// 本机当前登录态快照。
#[derive(Clone, Debug, Default)]
pub struct CurrentSnapshot {
    pub present: bool,
    pub title: String,
    pub uid: Option<String>,
    pub expires_at: Option<i64>,
    /// 对应账号库里的哪条记录。
    pub matched: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Ok,
    Err,
}

pub struct Status {
    pub text: String,
    pub level: Level,
}

impl Status {
    pub fn new(text: impl Into<String>, level: Level) -> Self {
        Self {
            text: text.into(),
            level,
        }
    }
}

/// 弹窗状态。渲染时整体取出（`mem::replace`），避免同时借用界面与状态。
pub enum Dialog {
    None,
    Switch {
        id: String,
        close: bool,
        launch: bool,
        backup: bool,
    },
    ImportJson {
        text: String,
        error: Option<String>,
    },
    Note {
        id: String,
        text: String,
    },
    Delete {
        id: String,
        title: String,
    },
    Export {
        json: String,
    },
    About,
}

/// 后台任务结果。
pub enum JobResult {
    Switch { outcome: Box<Outcome> },
    Failed { label: String, error: String },
    Update(Result<Option<RemoteVersion>, String>),
}

pub enum JobMsg {
    Progress(String),
    Done(Box<JobResult>),
}

pub struct Job {
    pub label: String,
    pub progress: String,
    rx: Receiver<JobMsg>,
}

pub struct UpdateState {
    pub latest: Option<RemoteVersion>,
    pub error: Option<String>,
    pub checked_at: Option<i64>,
}

pub struct App {
    pub store: Store,
    pub db_path: PathBuf,
    pub page: Page,
    pub accounts: Vec<Account>,
    pub current: Vec<(Variant, CurrentSnapshot)>,
    pub filter: Option<Variant>,
    pub query: String,
    pub sort: SortMode,
    pub status: Status,
    pub job: Option<Job>,
    pub dialog: Dialog,
    pub dark: bool,
    pub auto_close: bool,
    pub auto_launch: bool,
    pub backup: bool,
    pub update: UpdateState,
    pub logs: Vec<wb_switch_core::modules::store::SwitchLog>,
    legacy_checked: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        ui::setup_fonts(&cc.egui_ctx);
        let dark = true;
        ui::apply_theme(&cc.egui_ctx, dark);

        let db_path = wb_switch_core::modules::config::db_path();
        let mut status = Status::new("就绪", Level::Info);

        let store = match Store::open(&db_path) {
            Ok(store) => store,
            Err(error) => {
                // 数据库打不开时界面仍要起来，否则用户只能看到闪退。
                status = Status::new(error, Level::Err);
                Store::open(&std::env::temp_dir().join("wb-switcher-fallback.db"))
                    .expect("临时数据库不可用")
            }
        };

        let mut app = Self {
            store,
            db_path,
            page: Page::Accounts,
            accounts: Vec::new(),
            current: Vec::new(),
            filter: None,
            query: String::new(),
            sort: SortMode::Recent,
            status,
            job: None,
            dialog: Dialog::None,
            dark,
            auto_close: true,
            auto_launch: true,
            backup: true,
            update: UpdateState {
                latest: None,
                error: None,
                checked_at: None,
            },
            logs: Vec::new(),
            legacy_checked: false,
        };

        app.auto_close = app.store.meta_bool("auto_close", true);
        app.auto_launch = app.store.meta_bool("auto_launch", true);
        app.backup = app.store.meta_bool("backup", true);
        app.update.checked_at = app
            .store
            .meta("update_checked_at")
            .and_then(|v| v.parse().ok());
        if let Some(tag) = app.store.meta("update_latest_tag") {
            app.update.latest = Some(RemoteVersion {
                url: app
                    .store
                    .meta("update_latest_url")
                    .unwrap_or_else(|| format!("https://github.com/{}/releases", update::REPO)),
                tag,
                published_at: String::new(),
                notes: String::new(),
                source: "cache",
            });
        }

        app.refresh();
        app
    }

    // ------------------------------------------------------------------
    // 数据刷新
    // ------------------------------------------------------------------

    pub fn refresh(&mut self) {
        match self.store.accounts() {
            Ok(accounts) => self.accounts = accounts,
            Err(error) => self.status = Status::new(error, Level::Err),
        }
        self.reload_current();
        if let Ok(logs) = self.store.logs(200) {
            self.logs = logs;
        }
    }

    fn reload_current(&mut self) {
        self.current.clear();
        for variant in Variant::ALL {
            let root = auth_file::read_root(variant);
            let snapshot = match auth_file::import_current(variant) {
                Some(account) => {
                    let matched = root.as_ref().and_then(|root| {
                        self.accounts
                            .iter()
                            .find(|candidate| {
                                candidate.variant == variant && candidate.matches_auth_root(root)
                            })
                            .map(|candidate| candidate.id.clone())
                    });
                    CurrentSnapshot {
                        present: true,
                        title: account.title(),
                        uid: account.uid.clone(),
                        expires_at: account.expires_at,
                        matched,
                    }
                }
                None => CurrentSnapshot::default(),
            };
            self.current.push((variant, snapshot));
        }
    }

    pub fn current_of(&self, variant: Variant) -> &CurrentSnapshot {
        self.current
            .iter()
            .find(|(candidate, _)| *candidate == variant)
            .map(|(_, snapshot)| snapshot)
            .expect("快照按档位初始化")
    }

    pub fn is_current(&self, account: &Account) -> bool {
        self.current_of(account.variant).matched.as_deref() == Some(account.id.as_str())
    }

    /// 当前筛选与排序后的账号列表。
    pub fn visible_accounts(&self) -> Vec<&Account> {
        let query = self.query.trim().to_lowercase();
        let mut list: Vec<&Account> = self
            .accounts
            .iter()
            .filter(|account| self.filter.is_none_or(|variant| account.variant == variant))
            .filter(|account| {
                if query.is_empty() {
                    return true;
                }
                let haystack = [
                    account.title(),
                    account.note.clone().unwrap_or_default(),
                    account.uid.clone().unwrap_or_default(),
                    account.email.clone().unwrap_or_default(),
                    account.nickname.clone().unwrap_or_default(),
                ]
                .join(" ")
                .to_lowercase();
                haystack.contains(&query)
            })
            .collect();

        match self.sort {
            SortMode::Recent => list.sort_by_key(|account| -account.last_switch_at.unwrap_or(0)),
            SortMode::Expiry => list.sort_by_key(|account| account.expires_at.unwrap_or(i64::MAX)),
            SortMode::Name => list.sort_by_key(|left| left.title()),
        }
        list
    }

    // ------------------------------------------------------------------
    // 操作
    // ------------------------------------------------------------------

    pub fn import_local(&mut self, variant: Variant) {
        match auth_file::import_current(variant) {
            Some(account) => {
                let title = account.title();
                match self.store.upsert_collected(account) {
                    Ok(_) => {
                        self.status = Status::new(
                            format!("已从本机{}登录态导入：{title}", variant.label()),
                            Level::Ok,
                        );
                        self.refresh();
                    }
                    Err(error) => self.status = Status::new(error, Level::Err),
                }
            }
            None => {
                self.status = Status::new(
                    format!(
                        "未读到{}登录态（{}），请先在客户端登录一次",
                        variant.label(),
                        auth_file::auth_path(variant).display()
                    ),
                    Level::Err,
                )
            }
        }
    }

    pub fn import_json(&mut self, text: &str) -> Result<usize, String> {
        let value: Value =
            serde_json::from_str(text.trim()).map_err(|error| format!("JSON 解析失败：{error}"))?;
        let items: Vec<Value> = match &value {
            Value::Array(items) => items.clone(),
            Value::Object(map) => match map.get("accounts") {
                Some(Value::Array(items)) => items.clone(),
                _ => vec![value.clone()],
            },
            _ => return Err("需要 JSON 对象或数组".to_string()),
        };

        let mut imported = 0;
        for item in items {
            let account = if item.get("account").is_some() && item.get("auth").is_some() {
                // 官方认证文件结构
                auth_file::import_from_root(&item, Variant::Cn)
            } else {
                Account::from_export_json(&item)
            };
            if let Some(account) = account {
                self.store.upsert_collected(account)?;
                imported += 1;
            }
        }
        if imported == 0 {
            return Err("没有识别到可用账号（缺少 accessToken？）".to_string());
        }
        self.refresh();
        Ok(imported)
    }

    pub fn export_json(&self) -> String {
        let accounts: Vec<Value> = self
            .accounts
            .iter()
            .map(|account| account.to_export_json())
            .collect();
        serde_json::to_string_pretty(&Value::Array(accounts)).unwrap_or_else(|_| "[]".to_string())
    }

    pub fn start_switch(&mut self, account: &Account, options: Options) {
        let account = account.clone();
        let (tx, rx) = channel();
        let db_path = self.db_path.clone();
        let cached_exe = self
            .store
            .meta(&format!("exe.{}", account.variant.as_str()))
            .map(PathBuf::from);

        self.job = Some(Job {
            label: format!("切换到 {}", account.title()),
            progress: "准备中…".to_string(),
            rx,
        });

        std::thread::spawn(move || {
            let progress_tx = tx.clone();
            let progress = move |message: &str| {
                let _ = progress_tx.send(JobMsg::Progress(message.to_string()));
            };

            let result = (|| -> Result<Outcome, String> {
                let store = Store::open(&db_path)?;
                let outcome = switch::switch(&account, options, cached_exe, &progress)?;
                store.mark_switched(&account.id)?;
                store.log_switch(&account, true, "切换完成", outcome.backup.as_deref())?;
                if let Some(exe) = &outcome.exe {
                    let _ = store.set_meta(
                        &format!("exe.{}", account.variant.as_str()),
                        &exe.to_string_lossy(),
                    );
                }
                Ok(outcome)
            })();

            if let Err(error) = &result {
                if let Ok(store) = Store::open(&db_path) {
                    let _ = store.log_switch(&account, false, error, None);
                }
            }

            let payload = match result {
                Ok(outcome) => JobResult::Switch {
                    outcome: Box::new(outcome),
                },
                Err(error) => JobResult::Failed {
                    label: format!("切换到 {}", account.title()),
                    error,
                },
            };
            let _ = tx.send(JobMsg::Done(Box::new(payload)));
        });
    }

    pub fn check_update(&mut self) {
        if self.job.is_some() {
            return;
        }
        let (tx, rx) = channel();
        self.job = Some(Job {
            label: "检查更新".to_string(),
            progress: "正在访问 GitHub…".to_string(),
            rx,
        });
        std::thread::spawn(move || {
            let result = update::check_latest();
            let _ = tx.send(JobMsg::Done(Box::new(JobResult::Update(result))));
        });
    }

    pub fn persist_setting(&mut self, key: &str, value: bool) {
        if let Err(error) = self.store.set_meta_bool(key, value) {
            self.status = Status::new(error, Level::Err);
        }
    }

    fn poll_job(&mut self, ctx: &egui::Context) {
        let mut done: Option<Box<JobResult>> = None;
        let mut latest_progress: Option<String> = None;

        if let Some(job) = &self.job {
            loop {
                match job.rx.try_recv() {
                    Ok(JobMsg::Progress(message)) => latest_progress = Some(message),
                    Ok(JobMsg::Done(result)) => {
                        done = Some(result);
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => break,
                }
            }
        }

        if let Some(message) = latest_progress {
            if let Some(job) = &mut self.job {
                job.progress = message;
            }
        }

        if let Some(result) = done {
            self.job = None;
            match *result {
                JobResult::Switch { outcome } => {
                    let mut text = format!("切换完成：{}", outcome.steps.join(" · "));
                    if !outcome.warnings.is_empty() {
                        text.push_str(&format!("（{}）", outcome.warnings.join("；")));
                    }
                    self.status = Status::new(text, Level::Ok);
                    self.refresh();
                }
                JobResult::Failed { label, error } => {
                    self.status = Status::new(format!("{label} 失败：{error}"), Level::Err);
                    self.refresh();
                }
                JobResult::Update(result) => match result {
                    Ok(latest) => {
                        self.update.error = None;
                        self.update.checked_at = Some(now_ms());
                        let _ = self
                            .store
                            .set_meta("update_checked_at", &now_ms().to_string());
                        match latest {
                            Some(remote) => {
                                let newer = update::is_newer(&remote.tag, update::CURRENT_VERSION);
                                let _ = self.store.set_meta("update_latest_tag", &remote.tag);
                                let _ = self.store.set_meta("update_latest_url", &remote.url);
                                self.status = Status::new(
                                    if newer {
                                        format!(
                                            "发现新版本 {}（当前 {}）",
                                            remote.tag,
                                            update::CURRENT_VERSION
                                        )
                                    } else {
                                        format!("已是最新版本 {}", update::CURRENT_VERSION)
                                    },
                                    Level::Ok,
                                );
                                self.update.latest = Some(remote);
                            }
                            None => {
                                self.status = Status::new(
                                    "仓库暂无 Release / Tag，视为已是最新",
                                    Level::Info,
                                );
                                self.update.latest = None;
                            }
                        }
                    }
                    Err(error) => {
                        self.update.error = Some(error.clone());
                        self.status = Status::new(format!("检查更新失败：{error}"), Level::Err);
                    }
                },
            }
        }

        if self.job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
    }

    /// 首次启动时导入原项目 `accounts.json`（幂等，只提示一次）。
    fn migrate_legacy(&mut self) {
        if self.legacy_checked {
            return;
        }
        self.legacy_checked = true;
        if let Ok(count) = self.store.import_legacy_json() {
            if count > 0 {
                self.status = Status::new(
                    format!("已从原项目 accounts.json 导入 {count} 个账号"),
                    Level::Ok,
                );
                self.refresh();
            }
        }
    }

    pub fn last_checked_text(&self) -> String {
        fmt_ts_opt(self.update.checked_at)
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.migrate_legacy();
        self.poll_job(ctx);

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("wb-switcher")
                        .size(18.0)
                        .strong()
                        .color(ui::ACCENT),
                );
                ui.label(
                    egui::RichText::new(format!("v{}", update::CURRENT_VERSION))
                        .small()
                        .weak(),
                );
                ui.add_space(12.0);
                if ui
                    .selectable_label(self.page == Page::Accounts, "账号")
                    .clicked()
                {
                    self.page = Page::Accounts;
                }
                if ui
                    .selectable_label(self.page == Page::Logs, "日志")
                    .clicked()
                {
                    self.page = Page::Logs;
                }
                if ui
                    .selectable_label(self.page == Page::Settings, "设置")
                    .clicked()
                {
                    self.page = Page::Settings;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let dark = self.dark;
                    if ui
                        .button(if dark { "浅色" } else { "深色" })
                        .on_hover_text("切换主题")
                        .clicked()
                    {
                        self.dark = !dark;
                        ui::apply_theme(ctx, self.dark);
                    }
                    let busy = self.job.is_some();
                    if ui
                        .add_enabled(!busy, egui::Button::new("刷新"))
                        .on_hover_text("重新读取账号库与本机登录态")
                        .clicked()
                    {
                        self.refresh();
                        self.status = Status::new("已刷新", Level::Info);
                    }
                });
            });
            ui.add_space(4.0);
        });

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                if let Some(job) = &self.job {
                    ui.spinner();
                    ui.label(
                        egui::RichText::new(format!("{}：{}", job.label, job.progress))
                            .small()
                            .color(ui::ACCENT),
                    );
                } else {
                    let color = match self.status.level {
                        Level::Info => ui.visuals().text_color(),
                        Level::Ok => ui::OK,
                        Level::Err => ui::DANGER,
                    };
                    ui.label(egui::RichText::new(&self.status.text).small().color(color));
                }
            });
            ui.add_space(2.0);
        });

        egui::CentralPanel::default().show(ctx, |ui| match self.page {
            Page::Accounts => ui::accounts::page(self, ui),
            Page::Logs => ui::logs::page(self, ui),
            Page::Settings => ui::settings::page(self, ui),
        });

        self.dialogs(ctx);
    }
}

impl App {
    fn dialogs(&mut self, ctx: &egui::Context) {
        let dialog = std::mem::replace(&mut self.dialog, Dialog::None);
        match dialog {
            Dialog::None => {}
            Dialog::Switch {
                id,
                mut close,
                mut launch,
                mut backup,
            } => {
                let Some(account) = self.accounts.iter().find(|item| item.id == id).cloned() else {
                    return;
                };
                let mut open = true;
                let mut start = false;
                let mut canceled = false;
                let busy = self.job.is_some();
                egui::Window::new("切换账号")
                    .collapsible(false)
                    .resizable(false)
                    .open(&mut open)
                    .show(ctx, |ui| {
                        ui.label(format!("目标：{}", account.title()));
                        ui::kv(ui, "档位", account.variant.label());
                        ui::kv(ui, "uid", &account.subtitle());
                        ui::expiry_chip(ui, account.expires_at);
                        ui.separator();
                        ui.checkbox(&mut close, "写入前关闭客户端（推荐）");
                        ui.checkbox(&mut backup, "覆盖前备份当前认证文件");
                        ui.checkbox(&mut launch, "写入后重新启动客户端");
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.button("取消").clicked() {
                                start = false;
                                canceled = true;
                            }
                            if ui
                                .add_enabled(!busy, egui::Button::new("开始切换"))
                                .clicked()
                            {
                                start = true;
                            }
                        });
                    });

                if start {
                    self.auto_close = close;
                    self.auto_launch = launch;
                    self.backup = backup;
                    self.persist_setting("auto_close", close);
                    self.persist_setting("auto_launch", launch);
                    self.persist_setting("backup", backup);
                    self.start_switch(
                        &account,
                        Options {
                            close_before: close,
                            launch_after: launch,
                            backup,
                        },
                    );
                } else if open && !canceled {
                    self.dialog = Dialog::Switch {
                        id,
                        close,
                        launch,
                        backup,
                    };
                }
            }
            Dialog::ImportJson { text, error } => {
                let mut open = true;
                let mut buffer = text;
                let mut action: Option<bool> = None;
                egui::Window::new("导入账号 JSON")
                    .collapsible(false)
                    .resizable(true)
                    .default_width(560.0)
                    .open(&mut open)
                    .show(ctx, |ui| {
                        ui.label(
                            egui::RichText::new(
                                "支持本程序导出的数组、官方认证文件（含 account / auth 段）、单个账号对象。",
                            )
                            .small()
                            .weak(),
                        );
                        egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut buffer)
                                    .desired_rows(12)
                                    .desired_width(f32::INFINITY)
                                    .hint_text("在此粘贴 JSON"),
                            );
                        });
                        if let Some(message) = &error {
                            ui.colored_label(ui::DANGER, message);
                        }
                        ui.horizontal(|ui| {
                            if ui.button("取消").clicked() {
                                action = Some(false);
                            }
                            if ui.button("导入").clicked() {
                                action = Some(true);
                            }
                        });
                    });

                match action {
                    Some(true) => match self.import_json(&buffer) {
                        Ok(count) => {
                            self.status = Status::new(format!("已导入 {count} 个账号"), Level::Ok);
                        }
                        Err(message) => {
                            self.dialog = Dialog::ImportJson {
                                text: buffer,
                                error: Some(message),
                            };
                        }
                    },
                    Some(false) => {}
                    None if open => {
                        self.dialog = Dialog::ImportJson {
                            text: buffer,
                            error,
                        };
                    }
                    None => {}
                }
            }
            Dialog::Note { id, text } => {
                let mut open = true;
                let mut buffer = text;
                let mut save = false;
                let mut canceled = false;
                egui::Window::new("备注")
                    .collapsible(false)
                    .resizable(false)
                    .open(&mut open)
                    .show(ctx, |ui| {
                        ui.label("备注只保存在本机，用于区分账号。");
                        ui.add(
                            egui::TextEdit::singleline(&mut buffer)
                                .desired_width(320.0)
                                .hint_text("例如：工作号 / 测试号"),
                        );
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.button("取消").clicked() {
                                canceled = true;
                            }
                            if ui.button("保存").clicked() {
                                save = true;
                            }
                        });
                    });

                if save {
                    match self.store.set_note(&id, &buffer) {
                        Ok(()) => {
                            self.status = Status::new("备注已保存", Level::Ok);
                            self.refresh();
                        }
                        Err(message) => self.status = Status::new(message, Level::Err),
                    }
                } else if open && !canceled {
                    self.dialog = Dialog::Note { id, text: buffer };
                }
            }
            Dialog::Delete { id, title } => {
                let mut open = true;
                let mut confirm = false;
                let mut canceled = false;
                egui::Window::new("删除账号")
                    .collapsible(false)
                    .resizable(false)
                    .open(&mut open)
                    .show(ctx, |ui| {
                        ui.label(format!("确定从账号库删除「{title}」？"));
                        ui.label(
                            egui::RichText::new("只删除本机记录，不影响已登录的客户端。")
                                .small()
                                .weak(),
                        );
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.button("取消").clicked() {
                                canceled = true;
                            }
                            if ui.button("删除").clicked() {
                                confirm = true;
                            }
                        });
                    });

                if confirm {
                    match self.store.delete(&id) {
                        Ok(()) => {
                            self.status = Status::new("已删除账号", Level::Ok);
                            self.refresh();
                        }
                        Err(message) => self.status = Status::new(message, Level::Err),
                    }
                } else if open && !canceled {
                    self.dialog = Dialog::Delete { id, title };
                }
            }
            Dialog::Export { json } => {
                let mut open = true;
                egui::Window::new("导出账号")
                    .collapsible(false)
                    .resizable(true)
                    .default_width(560.0)
                    .open(&mut open)
                    .show(ctx, |ui| {
                        ui.colored_label(ui::WARN, "下面内容含登录凭据，请勿分享给他人。");
                        egui::ScrollArea::vertical()
                            .max_height(300.0)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&json).monospace().small(),
                                    )
                                    .selectable(true),
                                );
                            });
                        ui.horizontal(|ui| {
                            if ui.button("复制到剪贴板").clicked() {
                                ui.ctx().copy_text(json.clone());
                            }
                        });
                    });
                if open {
                    self.dialog = Dialog::Export { json };
                }
            }
            Dialog::About => {
                let mut open = true;
                egui::Window::new("关于")
                    .collapsible(false)
                    .resizable(false)
                    .open(&mut open)
                    .show(ctx, |ui| {
                        ui.label(format!("wb-switcher v{}", update::CURRENT_VERSION));
                        ui.label(
                            egui::RichText::new(
                                "独立重写的 WorkBuddy / CodeBuddy 账号切换工具。\n\
                                 与原项目 changexbc/workbuddy-switch 无关联；非官方产品。",
                            )
                            .small()
                            .weak(),
                        );
                        ui.separator();
                        ui::kv(ui, "数据库", &self.db_path.display().to_string());
                        ui::kv(
                            ui,
                            "备份目录",
                            &wb_switch_core::modules::config::backup_dir()
                                .display()
                                .to_string(),
                        );
                        ui.horizontal(|ui| {
                            if ui.button("打开数据目录").clicked() {
                                let _ = wb_switch_core::modules::process::reveal_dir(
                                    &wb_switch_core::modules::config::store_dir(),
                                );
                            }
                            if ui.button("项目主页").clicked() {
                                let _ = wb_switch_core::modules::process::open_url(&format!(
                                    "https://github.com/{}",
                                    update::REPO
                                ));
                            }
                        });
                    });
                if open {
                    self.dialog = Dialog::About;
                }
            }
        }
    }
}
