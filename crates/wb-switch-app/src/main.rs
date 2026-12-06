//! wb-switcher：Rust + egui + SQLite 的 WorkBuddy / CodeBuddy 账号切换工具。
//!
//! 启动参数：
//!   （无）            打开图形界面
//!   --status         终端输出本机当前登录账号
//!   --list           终端列出账号库
//!   --switch <账户>  终端直接切换（匹配 uid 或本地 id）
//!   --version        版本号

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod ui;

use std::process::ExitCode;

use wb_switch_core::modules::auth_file;
use wb_switch_core::modules::config::fmt_ts_opt;
use wb_switch_core::modules::store::Store;
use wb_switch_core::modules::switch::{self, Options};
use wb_switch_core::modules::update::CURRENT_VERSION;
use wb_switch_core::modules::variant::Variant;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(command) = args.first() {
        match command.as_str() {
            "--status" | "status" => {
                attach_console();
                return match print_status() {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(error) => fail(&error),
                };
            }
            "--list" | "list" => {
                attach_console();
                return match print_list() {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(error) => fail(&error),
                };
            }
            "--switch" | "switch" => {
                attach_console();
                let Some(target) = args.get(1) else {
                    return fail("用法：--switch <uid 或账号 id>");
                };
                return match run_switch(target) {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(error) => fail(&error),
                };
            }
            "--version" | "-V" => {
                attach_console();
                println!("wb-switcher {CURRENT_VERSION}");
                return ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                attach_console();
                print_help();
                return ExitCode::SUCCESS;
            }
            _ => {}
        }
    }

    run_gui()
}

fn run_gui() -> ExitCode {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([780.0, 580.0])
            .with_min_inner_size([620.0, 420.0])
            .with_title("wb-switcher"),
        ..Default::default()
    };

    match eframe::run_native(
        "wb-switcher",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => fail(&format!("界面启动失败：{error}")),
    }
}

fn fail(message: &str) -> ExitCode {
    eprintln!("{message}");
    ExitCode::FAILURE
}

fn print_help() {
    println!(
        "wb-switcher {CURRENT_VERSION}\n\
         \n\
         不带参数启动图形界面。\n\
         --status         显示本机当前登录账号\n\
         --list           列出账号库\n\
         --switch <账户>  直接切换（匹配 uid 或本地 id）\n\
         --version        版本号"
    );
}

fn print_status() -> Result<(), String> {
    let store = Store::open_default()?;
    let accounts = store.accounts()?;
    let mut known = false;

    for variant in Variant::ALL {
        match auth_file::import_current(variant) {
            Some(current) => {
                known = true;
                println!("{}：{}", variant.label(), current.title());
                if let Some(uid) = &current.uid {
                    println!("  uid      {uid}");
                }
                if let Some(domain) = &current.domain {
                    println!("  域名     {domain}");
                }
                println!("  到期     {}", fmt_ts_opt(current.expires_at));
                let matched = accounts.iter().any(|account| {
                    account.variant == variant && account.access_token == current.access_token
                });
                if !matched {
                    println!("  （该登录态尚未加入账号库）");
                }
            }
            None => println!("{}：未登录", variant.label()),
        }
    }

    if !known {
        return Err("未检测到任何 WorkBuddy 登录态".to_string());
    }
    Ok(())
}

fn print_list() -> Result<(), String> {
    let store = Store::open_default()?;
    let accounts = store.accounts()?;
    if accounts.is_empty() {
        println!("账号库为空");
        return Ok(());
    }
    for account in accounts {
        println!(
            "{}  {:<6}  {:<28}  uid={}  到期={}",
            account.id,
            account.variant.label(),
            account.title(),
            account.uid.as_deref().unwrap_or("-"),
            fmt_ts_opt(account.expires_at)
        );
    }
    Ok(())
}

fn run_switch(target: &str) -> Result<(), String> {
    let store = Store::open_default()?;
    let accounts = store.accounts()?;
    let account = accounts
        .iter()
        .find(|account| account.uid.as_deref() == Some(target) || account.id == target)
        .ok_or_else(|| format!("账号不存在：{target}"))?
        .clone();

    let exe = store
        .meta(&format!("exe.{}", account.variant.as_str()))
        .map(std::path::PathBuf::from);

    let progress = |message: &str| println!("[切换] {message}");
    let outcome = switch::switch(&account, Options::default(), exe, &progress)?;
    store.mark_switched(&account.id)?;
    store.log_switch(&account, true, "命令行切换完成", outcome.backup.as_deref())?;
    if let Some(path) = &outcome.exe {
        let _ = store.set_meta(
            &format!("exe.{}", account.variant.as_str()),
            &path.to_string_lossy(),
        );
    }
    println!("已切换到 {}", account.title());
    Ok(())
}

/// Windows 下本程序是 GUI 子系统，命令行模式需要挂到父进程控制台才能看到输出。
#[cfg(target_os = "windows")]
fn attach_console() {
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(target_os = "windows"))]
fn attach_console() {}
