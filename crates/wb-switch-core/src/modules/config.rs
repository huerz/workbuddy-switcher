//! 时间、路径与文件写入的通用工具。

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{Local, TimeZone};

/// 当前毫秒时间戳。
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 数据目录，默认与原项目共享 `~/.wb-switch`。
///
/// 可用环境变量 `WB_SWITCHER_HOME` 覆盖（便于测试与绿色版）。
pub fn store_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("WB_SWITCHER_HOME") {
        return PathBuf::from(dir);
    }
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".wb-switch")
}

/// SQLite 数据库路径，可用 `WB_SWITCHER_DB` 覆盖。
pub fn db_path() -> PathBuf {
    if let Some(path) = std::env::var_os("WB_SWITCHER_DB") {
        return PathBuf::from(path);
    }
    store_dir().join("wb-switcher.db")
}

/// 切换前备份目录（与原项目同名，互相兼容）。
pub fn backup_dir() -> PathBuf {
    store_dir().join("backups")
}

/// 原子写：先写同目录临时文件再改名，避免写一半留下损坏的认证文件。
pub fn atomic_write(path: &Path, content: &str) -> std::io::Result<()> {
    let tmp = tmp_sibling(path);
    std::fs::write(&tmp, content)?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&tmp);
            Err(error)
        }
    }
}

fn tmp_sibling(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp-write");
    path.with_file_name(name)
}

/// 毫秒时间戳 → `YYYY-MM-DD HH:MM`（本地时区）。
pub fn fmt_ts(ms: i64) -> String {
    match Local.timestamp_millis_opt(ms).single() {
        Some(t) => t.format("%Y-%m-%d %H:%M").to_string(),
        None => "-".to_string(),
    }
}

pub fn fmt_ts_opt(ms: Option<i64>) -> String {
    ms.map(fmt_ts).unwrap_or_else(|| "—".to_string())
}

/// 到期时间的展示文案与紧迫程度：`(文案, 剩余天数)`。
///
/// 负数表示已过期；`None` 表示没有到期信息。
pub fn expiry_text(expires_at: Option<i64>) -> (String, Option<i64>) {
    let Some(exp) = expires_at else {
        return ("未知".to_string(), None);
    };
    let remain_ms = exp - now_ms();
    let days = remain_ms / 86_400_000;
    if remain_ms <= 0 {
        ("已过期".to_string(), Some(-1))
    } else if days < 1 {
        let hours = (remain_ms / 3_600_000).max(1);
        (format!("剩 {hours} 小时"), Some(0))
    } else {
        (format!("剩 {days} 天"), Some(days))
    }
}

/// 进程名去扩展名、小写化，便于跨平台比较。
pub fn normalize_image_name(name: &str) -> String {
    let name = name.trim().trim_matches('"').to_ascii_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_string()
}

/// 生成稳定唯一 id（毫秒时间戳 + 进程内计数），避免为一个 uuid 引入依赖。
pub fn new_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{:x}-{:x}", now_ms(), n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiry_text_marks_expired_and_remaining() {
        let past = now_ms() - 10_000;
        assert_eq!(expiry_text(Some(past)).0, "已过期");

        let future = now_ms() + 5 * 86_400_000;
        assert!(expiry_text(Some(future)).0.starts_with("剩 5 天"));

        assert_eq!(expiry_text(None).0, "未知");
    }

    #[test]
    fn image_name_normalization_ignores_case_and_extension() {
        assert_eq!(normalize_image_name("WorkBuddy.EXE"), "workbuddy");
        assert_eq!(normalize_image_name(" \"WorkBuddyAI\" "), "workbuddyai");
    }
}
