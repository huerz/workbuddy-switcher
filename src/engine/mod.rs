//! 核心层：不依赖任何 GUI，可单独测试。
//!
//! 分层约定：
//! - [`variant`]：WorkBuddy 档位（国内版 / 国际版）的单一事实来源；
//! - [`auth`]：官方认证文件 `workbuddy-desktop[-ai].info` 的路径、读写与备份；
//! - [`store`]：SQLite 账号库（替代原项目的 `~/.wb-switch/accounts.json`）；
//! - [`process`]：客户端进程探测、关闭与启动；
//! - [`switch`]：切换编排（备份 → 关进程 → 写认证 → 启动）。

pub mod auth;
pub mod model;
pub mod process;
pub mod store;
pub mod switch;
pub mod update;
pub mod util;
pub mod variant;
