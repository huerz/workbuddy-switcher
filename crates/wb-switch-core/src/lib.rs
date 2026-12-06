//! WorkBuddy / CodeBuddy 账号切换核心层。
//!
//! 与原项目 `crates/wb-switch-core` 对应：只放业务逻辑，不引入任何 GUI / WebView
//! 依赖，便于单测和未来被别的宿主复用。
//!
//! 模块沿用原项目命名：`variant`（档位）、`auth_file`（认证文件）、`account`
//! （账号模型）、`config`（路径与配置）、`process`（进程与系统调用）、`switch`
//! （切换编排）、`update`（版本检查）。差异只有一处：原项目用 `accounts.json`
//! 存账号，本项目换成 `store`（SQLite）。

pub mod modules;
