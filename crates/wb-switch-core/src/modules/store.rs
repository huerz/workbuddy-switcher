//! SQLite 账号库。
//!
//! 原项目把账号存在 `~/.wb-switch/accounts.json`（整文件重写）。这里改为 SQLite：
//! 单条账号的增删改不再重写整库，切换日志与界面设置也有了落地位置。旧文件会在首次
//! 启动时被一次性导入（不删除原文件）。

use std::path::Path;
use std::time::Duration;

use rusqlite::{params, Connection, Row};
use serde_json::Value;

use super::account::{is_envelope, Account, DisplayField};
use super::config::{new_id, now_ms};
use super::variant::Variant;

/// 一条切换记录。
#[derive(Clone, Debug)]
pub struct SwitchLog {
    pub id: i64,
    pub account_id: String,
    pub account_name: String,
    pub variant: Variant,
    pub at: i64,
    pub ok: bool,
    pub message: String,
    pub backup_path: Option<String>,
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open_default() -> Result<Self, String> {
        Self::open(&super::config::db_path())
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("创建数据目录失败：{error}"))?;
        }
        let conn = Connection::open(path).map_err(|error| format!("打开数据库失败：{error}"))?;
        conn.busy_timeout(Duration::from_secs(5))
            .map_err(|error| format!("设置忙等待失败：{error}"))?;
        let store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&self) -> Result<(), String> {
        self.conn
            .execute_batch(
                r#"
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS accounts (
    id                   TEXT PRIMARY KEY,
    variant              TEXT NOT NULL DEFAULT 'cn',
    uid                  TEXT,
    nickname             TEXT,
    email                TEXT,
    phone                TEXT,
    note                 TEXT,
    display_field        TEXT NOT NULL DEFAULT 'auto',
    token_type           TEXT NOT NULL DEFAULT 'Bearer',
    domain               TEXT,
    access_token         TEXT NOT NULL,
    refresh_token        TEXT,
    expires_at           INTEGER,
    refresh_expires_at   INTEGER,
    enterprise_name      TEXT,
    profile_raw          TEXT NOT NULL DEFAULT '{}',
    auth_raw             TEXT NOT NULL DEFAULT '{}',
    created_at           INTEGER NOT NULL,
    updated_at           INTEGER NOT NULL,
    last_switch_at       INTEGER
);

CREATE INDEX IF NOT EXISTS idx_accounts_variant ON accounts(variant);
CREATE INDEX IF NOT EXISTS idx_accounts_uid ON accounts(uid);

CREATE TABLE IF NOT EXISTS switch_log (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id   TEXT NOT NULL,
    account_name TEXT NOT NULL,
    variant      TEXT NOT NULL,
    at           INTEGER NOT NULL,
    ok           INTEGER NOT NULL,
    message      TEXT NOT NULL,
    backup_path  TEXT
);

CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#,
            )
            .map_err(|error| format!("初始化数据库失败：{error}"))?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // 账号
    // ------------------------------------------------------------------

    pub fn accounts(&self) -> Result<Vec<Account>, String> {
        let mut stmt = self
            .conn
            .prepare(
                r#"SELECT id, variant, uid, nickname, email, phone, note, display_field,
                          token_type, domain, access_token, refresh_token, expires_at,
                          refresh_expires_at, enterprise_name, profile_raw, auth_raw,
                          created_at, updated_at, last_switch_at
                   FROM accounts
                   ORDER BY COALESCE(last_switch_at, 0) DESC, created_at ASC"#,
            )
            .map_err(|error| format!("查询账号失败：{error}"))?;
        let rows = stmt
            .query_map([], row_to_account)
            .map_err(|error| format!("查询账号失败：{error}"))?;
        let mut accounts = Vec::new();
        for row in rows {
            accounts.push(row.map_err(|error| format!("解析账号失败：{error}"))?);
        }
        Ok(accounts)
    }

    pub fn save(&self, account: &Account) -> Result<(), String> {
        self.conn
            .execute(
                r#"INSERT INTO accounts (
                       id, variant, uid, nickname, email, phone, note, display_field,
                       token_type, domain, access_token, refresh_token, expires_at,
                       refresh_expires_at, enterprise_name, profile_raw, auth_raw,
                       created_at, updated_at, last_switch_at)
                   VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                           ?15, ?16, ?17, ?18, ?19, ?20)
                   ON CONFLICT(id) DO UPDATE SET
                       variant = excluded.variant,
                       uid = excluded.uid,
                       nickname = excluded.nickname,
                       email = excluded.email,
                       phone = excluded.phone,
                       note = excluded.note,
                       display_field = excluded.display_field,
                       token_type = excluded.token_type,
                       domain = excluded.domain,
                       access_token = excluded.access_token,
                       refresh_token = excluded.refresh_token,
                       expires_at = excluded.expires_at,
                       refresh_expires_at = excluded.refresh_expires_at,
                       enterprise_name = excluded.enterprise_name,
                       profile_raw = excluded.profile_raw,
                       auth_raw = excluded.auth_raw,
                       updated_at = excluded.updated_at,
                       last_switch_at = excluded.last_switch_at"#,
                params![
                    account.id,
                    account.variant.as_str(),
                    account.uid,
                    account.nickname,
                    account.email,
                    account.phone,
                    account.note,
                    account.display_field.as_str(),
                    account.token_type,
                    account.domain,
                    serde_json::to_string(&account.access_token).unwrap_or_else(|_| "\"\"".into()),
                    account
                        .refresh_token
                        .as_ref()
                        .map(|value| serde_json::to_string(value).unwrap_or_default()),
                    account.expires_at,
                    account.refresh_expires_at,
                    account.enterprise_name,
                    serde_json::to_string(&account.profile_raw).unwrap_or_else(|_| "{}".into()),
                    serde_json::to_string(&account.auth_raw).unwrap_or_else(|_| "{}".into()),
                    account.created_at,
                    account.updated_at,
                    account.last_switch_at,
                ],
            )
            .map_err(|error| format!("写入账号失败：{error}"))?;
        Ok(())
    }

    /// 采集结果入库：同 uid（同档位）视为同一账号，保留本地 id、备注与创建时间。
    pub fn upsert_collected(&self, mut incoming: Account) -> Result<Account, String> {
        let existing = self
            .accounts()?
            .into_iter()
            .find(|candidate| same_identity(candidate, &incoming));

        if let Some(existing) = existing {
            incoming.id = existing.id.clone();
            incoming.created_at = existing.created_at;
            incoming.last_switch_at = existing.last_switch_at;
            if incoming.note.is_none() {
                incoming.note = existing.note.clone();
            }
            if incoming.display_field == DisplayField::Auto {
                incoming.display_field = existing.display_field;
            }
            // 明文 token 保护：本机重导入得到的是加密信封时，不得覆盖尚未过期的明文凭据，
            // 否则扫码登录得到的凭据会被本机登录态冲掉。
            if is_envelope(&incoming.access_token)
                && !is_envelope(&existing.access_token)
                && existing.expires_at.is_some_and(|exp| exp > now_ms())
            {
                incoming.access_token = existing.access_token.clone();
            }
            // 展示字段兜底：新采集缺失时保留已有明文，避免卡片退化成 uid。
            if incoming.nickname.is_none() {
                incoming.nickname = existing.nickname.clone();
            }
            if incoming.email.is_none() {
                incoming.email = existing.email.clone();
            }
            if incoming.phone.is_none() {
                incoming.phone = existing.phone.clone();
            }
            if incoming.enterprise_name.is_none() {
                incoming.enterprise_name = existing.enterprise_name.clone();
            }
        } else if incoming.id.trim().is_empty() {
            incoming.id = new_id();
        }

        incoming.updated_at = now_ms();
        self.save(&incoming)?;
        Ok(incoming)
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM accounts WHERE id = ?1", params![id])
            .map_err(|error| format!("删除账号失败：{error}"))?;
        Ok(())
    }

    pub fn set_note(&self, id: &str, note: &str) -> Result<(), String> {
        let note = note.trim();
        let note = if note.is_empty() { None } else { Some(note) };
        self.conn
            .execute(
                "UPDATE accounts SET note = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, note, now_ms()],
            )
            .map_err(|error| format!("保存备注失败：{error}"))?;
        Ok(())
    }

    pub fn set_display_field(&self, id: &str, field: DisplayField) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE accounts SET display_field = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, field.as_str(), now_ms()],
            )
            .map_err(|error| format!("保存显示字段失败：{error}"))?;
        Ok(())
    }

    pub fn mark_switched(&self, id: &str) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE accounts SET last_switch_at = ?2 WHERE id = ?1",
                params![id, now_ms()],
            )
            .map_err(|error| format!("记录切换时间失败：{error}"))?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // 切换日志
    // ------------------------------------------------------------------

    pub fn log_switch(
        &self,
        account: &Account,
        ok: bool,
        message: &str,
        backup: Option<&Path>,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO switch_log (account_id, account_name, variant, at, ok, message, backup_path)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    account.id,
                    account.title(),
                    account.variant.as_str(),
                    now_ms(),
                    ok as i32,
                    message,
                    backup.map(|path| path.to_string_lossy().to_string()),
                ],
            )
            .map_err(|error| format!("写入切换日志失败：{error}"))?;
        Ok(())
    }

    pub fn logs(&self, limit: usize) -> Result<Vec<SwitchLog>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, account_id, account_name, variant, at, ok, message, backup_path
                 FROM switch_log ORDER BY at DESC LIMIT ?1",
            )
            .map_err(|error| format!("查询日志失败：{error}"))?;
        let rows = stmt
            .query_map(params![limit as i64], |row| {
                Ok(SwitchLog {
                    id: row.get(0)?,
                    account_id: row.get(1)?,
                    account_name: row.get(2)?,
                    variant: Variant::parse(Some(&row.get::<_, String>(3)?)),
                    at: row.get(4)?,
                    ok: row.get::<_, i32>(5)? != 0,
                    message: row.get(6)?,
                    backup_path: row.get(7)?,
                })
            })
            .map_err(|error| format!("查询日志失败：{error}"))?;
        let mut logs = Vec::new();
        for row in rows {
            logs.push(row.map_err(|error| format!("解析日志失败：{error}"))?);
        }
        Ok(logs)
    }

    pub fn clear_logs(&self) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM switch_log", [])
            .map_err(|error| format!("清空日志失败：{error}"))?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // 键值设置
    // ------------------------------------------------------------------

    pub fn meta(&self, key: &str) -> Option<String> {
        self.conn
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                params![key],
                |row| row.get::<_, String>(0),
            )
            .ok()
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map_err(|error| format!("保存设置失败：{error}"))?;
        Ok(())
    }

    pub fn meta_bool(&self, key: &str, fallback: bool) -> bool {
        self.meta(key)
            .map(|value| value == "1" || value.eq_ignore_ascii_case("true"))
            .unwrap_or(fallback)
    }

    pub fn set_meta_bool(&self, key: &str, value: bool) -> Result<(), String> {
        self.set_meta(key, if value { "1" } else { "0" })
    }

    // ------------------------------------------------------------------
    // 旧版 JSON 迁移
    // ------------------------------------------------------------------

    /// 导入原项目 `~/.wb-switch/accounts.json`（幂等，按 uid / id 去重）。
    pub fn import_legacy_json(&self) -> Result<usize, String> {
        self.import_legacy_json_at(&super::config::store_dir().join("accounts.json"))
    }

    pub fn import_legacy_json_at(&self, path: &Path) -> Result<usize, String> {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Ok(0);
        };
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            return Ok(0);
        };
        let Some(items) = value.as_array() else {
            return Ok(0);
        };

        let existing = self.accounts()?;
        let mut imported = 0usize;
        for item in items {
            let Some(mut account) = account_from_legacy(item) else {
                continue;
            };
            if existing
                .iter()
                .any(|candidate| same_identity(candidate, &account))
            {
                continue;
            }
            if existing
                .iter()
                .any(|candidate| candidate.id == account.id && !account.id.trim().is_empty())
            {
                account.id = new_id();
            }
            self.save(&account)?;
            imported += 1;
        }
        Ok(imported)
    }
}

fn row_to_account(row: &Row<'_>) -> rusqlite::Result<Account> {
    let variant = row.get::<_, String>(1)?;
    let access_token: String = row.get(10)?;
    let refresh_token: Option<String> = row.get(11)?;
    let profile_raw: String = row.get(15)?;
    let auth_raw: String = row.get(16)?;
    Ok(Account {
        id: row.get(0)?,
        variant: Variant::parse(Some(&variant)),
        uid: row.get(2)?,
        nickname: row.get(3)?,
        email: row.get(4)?,
        phone: row.get(5)?,
        note: row.get(6)?,
        display_field: DisplayField::parse(&row.get::<_, String>(7)?),
        token_type: row.get(8)?,
        domain: row.get(9)?,
        access_token: parse_json(&access_token),
        refresh_token: refresh_token.map(|text| parse_json(&text)),
        expires_at: row.get(12)?,
        refresh_expires_at: row.get(13)?,
        enterprise_name: row.get(14)?,
        profile_raw: parse_json(&profile_raw),
        auth_raw: parse_json(&auth_raw),
        created_at: row.get(17)?,
        updated_at: row.get(18)?,
        last_switch_at: row.get(19)?,
    })
}

fn parse_json(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::String(text.to_string()))
}

fn same_identity(left: &Account, right: &Account) -> bool {
    match (&left.uid, &right.uid) {
        (Some(a), Some(b)) if !a.trim().is_empty() && !b.trim().is_empty() => {
            a == b && left.variant == right.variant
        }
        _ => left.id == right.id && !left.id.trim().is_empty(),
    }
}

fn account_from_legacy(item: &Value) -> Option<Account> {
    let variant = item
        .get("variant")
        .and_then(Value::as_str)
        .map(|raw| Variant::parse(Some(raw)))
        .unwrap_or_else(|| Variant::from_domain(item.get("domain").and_then(Value::as_str)));

    let access_token = item
        .get("access_token")
        .cloned()
        .filter(|value| match value {
            Value::String(text) => !text.trim().is_empty(),
            Value::Object(map) => map.contains_key("$wbEncrypted"),
            _ => false,
        })?;

    let mut account = Account::blank(variant);
    if let Some(id) = item.get("id").and_then(Value::as_str) {
        if !id.trim().is_empty() {
            account.id = id.to_string();
        }
    }
    account.uid = item
        .get("uid")
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|uid| !uid.trim().is_empty());
    account.nickname = item
        .get("nickname")
        .and_then(Value::as_str)
        .map(str::to_string);
    account.email = item
        .get("email")
        .and_then(Value::as_str)
        .map(str::to_string);
    account.note = item.get("note").and_then(Value::as_str).map(str::to_string);
    account.display_field = DisplayField::parse(
        item.get("displayField")
            .and_then(Value::as_str)
            .unwrap_or("auto"),
    );
    account.token_type = item
        .get("token_type")
        .and_then(Value::as_str)
        .unwrap_or("Bearer")
        .to_string();
    account.domain = item
        .get("domain")
        .and_then(Value::as_str)
        .map(str::to_string);
    account.access_token = access_token;
    account.refresh_token = item.get("refresh_token").cloned();
    account.expires_at = item.get("expiresAt").and_then(Value::as_i64).or_else(|| {
        item.get("expiresAt")
            .and_then(Value::as_str)
            .and_then(|s| s.parse().ok())
    });
    account.refresh_expires_at = item.get("refreshExpiresAt").and_then(Value::as_i64);
    account.enterprise_name = item
        .get("enterpriseName")
        .and_then(Value::as_str)
        .map(str::to_string);
    account.profile_raw = item
        .get("profile_raw")
        .cloned()
        .unwrap_or_else(|| Value::Object(Default::default()));
    account.auth_raw = item
        .get("auth_raw")
        .cloned()
        .unwrap_or_else(|| Value::Object(Default::default()));
    if let Some(created) = item.get("createdAt").and_then(Value::as_i64) {
        account.created_at = created;
    }
    account.phone = item
        .get("profile_raw")
        .and_then(|profile| profile.get("phoneNumber"))
        .and_then(Value::as_str)
        .map(str::to_string);
    Some(account)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempStore {
        store: Store,
        dir: std::path::PathBuf,
    }

    impl TempStore {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("wb-switch-store-{}", new_id()));
            std::fs::create_dir_all(&dir).unwrap();
            let store = Store::open(&dir.join("test.db")).unwrap();
            Self { store, dir }
        }
    }

    impl Drop for TempStore {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn account(uid: &str, token: &str) -> Account {
        let mut account = Account::blank(Variant::Cn);
        account.uid = Some(uid.to_string());
        account.nickname = Some(format!("昵称-{uid}"));
        account.access_token = Value::String(token.to_string());
        account
    }

    #[test]
    fn accounts_round_trip_with_tokens() {
        let tmp = TempStore::new();
        let mut acc = account("u-1", "AT-1");
        acc.expires_at = Some(1_900_000_000_000);
        tmp.store.save(&acc).unwrap();

        let loaded = tmp.store.accounts().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].access_token, Value::String("AT-1".into()));
        assert_eq!(loaded[0].expires_at, Some(1_900_000_000_000));
        assert_eq!(loaded[0].title(), "昵称-u-1");
    }

    #[test]
    fn envelope_token_survives_round_trip() {
        let tmp = TempStore::new();
        let mut acc = account("u-2", "x");
        acc.access_token = serde_json::json!({"$wbEncrypted": 1, "envelope": "e"});
        tmp.store.save(&acc).unwrap();
        let loaded = tmp.store.accounts().unwrap();
        assert!(is_envelope(&loaded[0].access_token));
    }

    #[test]
    fn upsert_keeps_local_id_and_note() {
        let tmp = TempStore::new();
        let mut first = account("u-1", "AT-1");
        first.note = Some("工作号".into());
        first.display_field = DisplayField::Note;
        let saved = tmp.store.upsert_collected(first).unwrap();

        let refreshed = account("u-1", "AT-2");
        let merged = tmp.store.upsert_collected(refreshed).unwrap();

        assert_eq!(merged.id, saved.id, "同 uid 必须复用本地 id");
        assert_eq!(merged.note.as_deref(), Some("工作号"));
        assert_eq!(merged.display_field, DisplayField::Note);
        assert_eq!(merged.access_token, Value::String("AT-2".into()));
        assert_eq!(tmp.store.accounts().unwrap().len(), 1);
    }

    #[test]
    fn envelope_does_not_override_unexpired_plain_token() {
        let tmp = TempStore::new();
        let mut plain = account("u-1", "AT-1");
        plain.expires_at = Some(now_ms() + 86_400_000);
        tmp.store.upsert_collected(plain).unwrap();

        let mut encrypted = account("u-1", "ignored");
        encrypted.access_token = serde_json::json!({"$wbEncrypted": 1});
        let merged = tmp.store.upsert_collected(encrypted).unwrap();
        assert_eq!(merged.access_token, Value::String("AT-1".into()));
    }

    #[test]
    fn same_uid_in_other_variant_is_a_different_account() {
        let tmp = TempStore::new();
        tmp.store.upsert_collected(account("u-1", "AT")).unwrap();
        let mut ai = account("u-1", "AT-AI");
        ai.variant = Variant::Ai;
        tmp.store.upsert_collected(ai).unwrap();
        assert_eq!(tmp.store.accounts().unwrap().len(), 2);
    }

    #[test]
    fn logs_are_written_and_read_back() {
        let tmp = TempStore::new();
        let acc = account("u-1", "AT");
        tmp.store.save(&acc).unwrap();
        tmp.store.log_switch(&acc, true, "切换完成", None).unwrap();
        tmp.store.log_switch(&acc, false, "写入失败", None).unwrap();

        let logs = tmp.store.logs(10).unwrap();
        assert_eq!(logs.len(), 2);
        assert!(logs.iter().any(|log| log.ok && log.message == "切换完成"));
        tmp.store.clear_logs().unwrap();
        assert!(tmp.store.logs(10).unwrap().is_empty());
    }

    #[test]
    fn meta_round_trip() {
        let tmp = TempStore::new();
        assert!(tmp.store.meta_bool("auto_close", true));
        tmp.store.set_meta_bool("auto_close", false).unwrap();
        assert!(!tmp.store.meta_bool("auto_close", true));
    }

    #[test]
    fn legacy_json_is_imported_once() {
        let tmp = TempStore::new();
        let dir = std::env::temp_dir().join(format!("wb-switch-legacy-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let legacy = dir.join("accounts.json");
        std::fs::write(
            &legacy,
            serde_json::json!([{
                "id": "legacy-1",
                "uid": "u-9",
                "nickname": "旧账号",
                "variant": "ai",
                "access_token": "AT-LEGACY",
                "expiresAt": 1800000000000i64
            }])
            .to_string(),
        )
        .unwrap();

        let first = tmp.store.import_legacy_json_at(&legacy).unwrap();
        let second = tmp.store.import_legacy_json_at(&legacy).unwrap();

        assert_eq!(first, 1);
        assert_eq!(second, 0, "重复导入必须幂等");
        let loaded = tmp.store.accounts().unwrap();
        assert_eq!(loaded[0].variant, Variant::Ai);
        assert_eq!(loaded[0].expires_at, Some(1_800_000_000_000));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
