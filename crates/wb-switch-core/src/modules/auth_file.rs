//! 官方认证文件 `workbuddy-desktop[-ai].info` 的路径、备份、读取、写入与导入。
//!
//! 文件是四段 JSON：`{account, auth, accounts, allAccounts}`。切换时不能整文件覆盖成
//! 「只有目标账号」的最小结构——WorkBuddy 会读 `allAccounts` 做本地账号列表，被清空后
//! 官方客户端里的账号历史会丢。因此写入策略是：读旧文件 → 并入目标账号 → 回写。

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use super::account::{get_str, secret_value, Account};
use super::config::{atomic_write, backup_dir, now_ms};
use super::variant::Variant;

/// 官方认证文件路径。
pub fn auth_path(variant: Variant) -> PathBuf {
    variant.auth_path()
}

/// 读取认证文件 JSON；不存在或解析失败返回 None。
pub fn read_root(variant: Variant) -> Option<Value> {
    read_root_at(&auth_path(variant))
}

pub fn read_root_at(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// 备份当前认证文件，返回备份路径。文件不存在时返回 None（首次登录不算失败）。
pub fn backup_current(variant: Variant) -> Option<PathBuf> {
    let src = auth_path(variant);
    if !src.exists() {
        return None;
    }
    let dir = backup_dir();
    std::fs::create_dir_all(&dir).ok()?;
    let stamp = chrono::Local::now().format("%Y%m%dT%H%M%S").to_string();
    let dest = dir.join(variant.backup_file_name(&stamp));
    std::fs::copy(&src, &dest).ok()?;
    Some(dest)
}

/// 退出标记：WorkBuddy 在完整文件名后追加后缀，不能替换 `.info` 扩展名。
pub fn logout_marker_path(auth: &Path) -> PathBuf {
    let mut name = auth.as_os_str().to_os_string();
    name.push(".logged-out");
    PathBuf::from(name)
}

/// 由账号记录构造官方 `account` 段：以导入时的原始快照为底，覆盖身份字段并补齐默认值。
pub fn build_account_obj(account: &Account) -> Value {
    let mut obj: Map<String, Value> = match &account.profile_raw {
        Value::Object(map) => map.clone(),
        _ => Map::new(),
    };
    obj.insert(
        "uid".to_string(),
        account
            .uid
            .clone()
            .map(Value::String)
            .unwrap_or_else(|| json!("")),
    );
    obj.insert(
        "nickname".to_string(),
        account
            .nickname
            .clone()
            .map(Value::String)
            .unwrap_or_else(|| json!("")),
    );
    set_default(&mut obj, "type", json!("personal"));
    set_default(&mut obj, "accountType", json!(""));
    set_default(&mut obj, "idp", json!(""));
    set_default(&mut obj, "oneidAccountId", json!(""));
    set_default(&mut obj, "areaInfoComplete", json!(false));
    set_default(&mut obj, "isCurrentOneIdEnterprise", json!(false));
    set_default(&mut obj, "isCurrentOneIdPersonal", json!(false));
    set_default(&mut obj, "isFirstLogin", json!(false));
    set_default(&mut obj, "isCreator", json!(false));
    set_default(&mut obj, "isAdmin", json!(false));
    set_default(&mut obj, "uin", json!(""));
    set_default(&mut obj, "phoneNumber", json!(""));
    set_default(&mut obj, "lastLogin", json!(true));
    set_default(&mut obj, "pluginEnabled", json!(true));
    set_default(
        &mut obj,
        "deployStatus",
        json!({"statusCode": 0, "statusMsg": "", "detailMsg": ""}),
    );
    set_default(
        &mut obj,
        "sso",
        json!({"domain": "", "domainModifiedTimes": 0}),
    );
    Value::Object(obj)
}

/// 由账号记录构造官方 `auth` 段：保留原文件里的其它字段（如 `sessionState`、
/// `refreshExpiresAt`），只刷新 token、域名与有效期时间戳。
pub fn build_auth_obj(account: &Account) -> Value {
    let mut obj: Map<String, Value> = Map::new();
    if let Value::Object(raw) = &account.auth_raw {
        let inner = match raw.get("auth") {
            Some(Value::Object(auth)) => auth.clone(),
            _ => raw.clone(),
        };
        obj.extend(inner);
    }

    let now = now_ms();
    obj.insert("accessToken".to_string(), account.access_token.clone());
    obj.insert(
        "refreshToken".to_string(),
        account.refresh_token.clone().unwrap_or_else(|| json!("")),
    );
    obj.insert(
        "tokenType".to_string(),
        json!(if account.token_type.trim().is_empty() {
            "Bearer"
        } else {
            account.token_type.as_str()
        }),
    );
    obj.insert(
        "domain".to_string(),
        json!(account.domain.clone().unwrap_or_default()),
    );
    obj.insert("lastRefreshTime".to_string(), json!(now));
    set_default(
        &mut obj,
        "scope",
        json!("openid profile offline_access email"),
    );

    match account.expires_at {
        Some(expires_at) => {
            obj.insert("expiresAt".to_string(), json!(expires_at));
            obj.insert(
                "expiresIn".to_string(),
                json!(((expires_at - now) / 1000).max(0)),
            );
            let refresh_exp = account.refresh_expires_at.unwrap_or(expires_at);
            obj.entry("refreshExpiresAt".to_string())
                .or_insert(json!(refresh_exp));
            obj.insert(
                "refreshExpiresIn".to_string(),
                json!(((refresh_exp - now) / 1000).max(0)),
            );
        }
        None => {
            set_default(&mut obj, "expiresIn", json!(0));
            set_default(&mut obj, "refreshExpiresIn", json!(0));
        }
    }
    set_default(&mut obj, "notBeforePolicy", json!(0));
    set_default(&mut obj, "sessionState", json!(""));
    Value::Object(obj)
}

/// 把账号写入官方认证文件：合并 `allAccounts` → 原子写 → 写后校验 → 清理退出标记。
pub fn write_account(account: &Account) -> Result<(), String> {
    write_account_at(account, &auth_path(account.variant))
}

pub fn write_account_at(account: &Account, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("创建认证目录失败：{error}"))?;
    }

    let existing = read_root_at(path).unwrap_or_else(|| json!({}));
    let previous: Vec<Value> = existing
        .get("allAccounts")
        .or_else(|| existing.get("accounts"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let account_obj = build_account_obj(account);
    let auth_obj = build_auth_obj(account);

    // 并入 allAccounts：按 uid（其次 id）去重，保留其它账号的历史记录。
    let target_uid = account.uid.clone().unwrap_or_default();
    let mut merged: Vec<Value> = previous
        .into_iter()
        .filter(|item| primary_id(item) != target_uid)
        .collect();
    merged.push(account_obj.clone());

    let content = serde_json::to_string_pretty(&json!({
        "account": account_obj,
        "auth": auth_obj,
        "accounts": merged,
        "allAccounts": merged,
    }))
    .map_err(|error| format!("序列化认证文件失败：{error}"))?;

    if let Err(error) = atomic_write(path, &content) {
        if error.kind() == std::io::ErrorKind::PermissionDenied {
            return Err(format!(
                "无权限写入认证文件（{}）：请检查文件是否被占用或受安全软件保护",
                path.display()
            ));
        }
        return Err(format!("写入认证文件失败：{error}"));
    }

    // 写后校验：按值比较（token 可能是明文，也可能是加密信封对象）。
    let written: Value = serde_json::from_str(
        &std::fs::read_to_string(path).map_err(|error| format!("回读认证文件失败：{error}"))?,
    )
    .map_err(|error| format!("认证文件不是合法 JSON：{error}"))?;
    let written_token = written
        .get("auth")
        .and_then(|auth| auth.get("accessToken"))
        .cloned()
        .unwrap_or(Value::Null);
    if written_token != account.access_token {
        return Err("认证文件写后校验失败，未写入目标账号".to_string());
    }

    // 有退出标记时 WorkBuddy 会忽略凭据，必须在校验通过后清掉；失败则不能报成功。
    let marker = logout_marker_path(path);
    match std::fs::remove_file(&marker) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("清理退出标记失败（{}）：{error}", marker.display())),
    }
}

/// 从本机当前登录态导入账号。
pub fn import_current(variant: Variant) -> Option<Account> {
    import_from_root(&read_root(variant)?, variant)
}

/// 从任意「官方认证文件结构」构造账号；没有 token 视为导入失败。
pub fn import_from_root(root: &Value, requested: Variant) -> Option<Account> {
    let account_obj = root
        .get("account")
        .filter(|value| value.is_object())
        .cloned()
        .unwrap_or_else(|| json!({}));
    let auth_obj = root
        .get("auth")
        .filter(|value| value.is_object())
        .cloned()
        .unwrap_or_else(|| json!({}));

    let uid = get_str(root, "uid")
        .or_else(|| get_str(&account_obj, "uid"))
        .or_else(|| get_str(&account_obj, "id"));
    let nickname = secret_value(root, "nickname")
        .or_else(|| secret_value(root, "name"))
        .or_else(|| secret_value(&account_obj, "nickname"))
        .or_else(|| secret_value(&account_obj, "label"));
    let email = get_str(root, "email")
        .or_else(|| get_str(&account_obj, "email"))
        .or_else(|| get_str(&auth_obj, "email"));
    let access_token = secret_value(&auth_obj, "accessToken")
        .or_else(|| secret_value(&auth_obj, "access_token"))
        .or_else(|| secret_value(root, "accessToken"))
        .or_else(|| secret_value(root, "access_token"))?;
    let refresh_token = secret_value(&auth_obj, "refreshToken")
        .or_else(|| secret_value(&auth_obj, "refresh_token"))
        .or_else(|| secret_value(root, "refreshToken"))
        .or_else(|| secret_value(root, "refresh_token"));
    let domain = get_str(root, "domain").or_else(|| get_str(&auth_obj, "domain"));
    let token_type = get_str(&auth_obj, "tokenType")
        .or_else(|| get_str(&auth_obj, "token_type"))
        .unwrap_or_else(|| "Bearer".to_string());
    let expires_at = parse_ts(root.get("expiresAt").or_else(|| auth_obj.get("expiresAt")));
    let refresh_expires_at = parse_ts(
        root.get("refreshExpiresAt")
            .or_else(|| auth_obj.get("refreshExpiresAt")),
    );

    // 档位以域名兜底校正：`.workbuddy.ai` 的凭据只可能来自国际版客户端。
    let variant = match domain.as_deref() {
        Some(domain)
            if domain
                .trim()
                .to_ascii_lowercase()
                .ends_with(".workbuddy.ai") =>
        {
            Variant::Ai
        }
        _ => requested,
    };

    let phone = get_str(&account_obj, "phoneNumber").or_else(|| get_str(&account_obj, "phone"));
    let enterprise_name = get_str(root, "enterpriseName")
        .or_else(|| get_str(root, "enterprise_name"))
        .or_else(|| get_str(&account_obj, "enterpriseName"))
        .or_else(|| get_str(&account_obj, "enterprise_name"));

    let mut account = Account::blank(variant);
    account.uid = uid;
    account.nickname = nickname.and_then(|value| value.as_str().map(str::to_string));
    account.email = email;
    account.phone = phone;
    account.token_type = token_type;
    account.domain = domain;
    account.access_token = access_token;
    account.refresh_token = refresh_token;
    account.expires_at = expires_at;
    account.refresh_expires_at = refresh_expires_at;
    account.enterprise_name = enterprise_name;
    account.profile_raw = account_obj;
    account.auth_raw = root.clone();
    Some(account)
}

/// 解析「字符串或数字」时间戳，数字原样保留（不做秒 / 毫秒换算）。
pub fn parse_ts(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(Value::Number(number)) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|f| f as i64)),
        Some(Value::String(text)) => text.trim().parse::<f64>().ok().map(|f| f as i64),
        _ => None,
    }
}

fn set_default(map: &mut Map<String, Value>, key: &str, value: Value) {
    map.entry(key.to_string()).or_insert(value);
}

fn primary_id(item: &Value) -> String {
    get_str(item, "uid")
        .or_else(|| get_str(item, "id"))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let dir = std::env::temp_dir()
                .join(format!("wb-switch-auth-{}", super::super::config::new_id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> PathBuf {
            self.0.join("workbuddy-desktop.info")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn sample_account() -> Account {
        let root = json!({
            "account": {"uid": "u-1", "nickname": "小明", "phoneNumber": "138"},
            "auth": {
                "accessToken": "AT-1",
                "refreshToken": "RT-1",
                "domain": "www.codebuddy.cn",
                "expiresAt": "1791912333558",
                "sessionState": "keep-me"
            },
            "allAccounts": [{"uid": "other", "nickname": "另一个"}]
        });
        import_from_root(&root, Variant::Cn).unwrap()
    }

    #[test]
    fn import_extracts_fields_and_keeps_raw() {
        let account = sample_account();
        assert_eq!(account.uid.as_deref(), Some("u-1"));
        assert_eq!(account.nickname.as_deref(), Some("小明"));
        assert_eq!(account.expires_at, Some(1791912333558));
        assert_eq!(account.auth_raw["auth"]["sessionState"], "keep-me");
    }

    #[test]
    fn import_rejects_blank_token() {
        let root = json!({"account": {"uid": "u-1"}, "auth": {"accessToken": "   "}});
        assert!(import_from_root(&root, Variant::Cn).is_none());
    }

    #[test]
    fn import_keeps_encrypted_envelope() {
        let envelope = json!({"$wbEncrypted": 1, "envelope": "abc"});
        let root = json!({"account": {"uid": "u-2"}, "auth": {"accessToken": envelope}});
        let account = import_from_root(&root, Variant::Cn).unwrap();
        assert!(crate::modules::account::is_envelope(&account.access_token));
    }

    #[test]
    fn import_corrects_variant_by_domain() {
        let root = json!({
            "account": {"uid": "u-ai"},
            "auth": {"accessToken": "at", "domain": "www.workbuddy.ai"}
        });
        let account = import_from_root(&root, Variant::Cn).unwrap();
        assert_eq!(account.variant, Variant::Ai);
    }

    #[test]
    fn write_merges_all_accounts_and_clears_logout_marker() {
        let dir = TempDir::new();
        let path = dir.path();
        std::fs::write(
            &path,
            serde_json::to_string(&json!({"allAccounts": [{"uid": "other"}]})).unwrap(),
        )
        .unwrap();
        let marker = logout_marker_path(&path);
        std::fs::write(&marker, "logged-out").unwrap();

        let account = sample_account();
        write_account_at(&account, &path).unwrap();

        assert!(!marker.exists(), "切换成功必须清理退出标记");
        let written = read_root_at(&path).unwrap();
        assert_eq!(written["auth"]["accessToken"], "AT-1");
        assert_eq!(
            written["auth"]["sessionState"], "keep-me",
            "原文件其它字段应保留"
        );
        assert_eq!(written["account"]["uid"], "u-1");
        let names: Vec<String> = written["allAccounts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["uid"].as_str().unwrap_or("").to_string())
            .collect();
        assert_eq!(names, vec!["other".to_string(), "u-1".to_string()]);
    }

    #[test]
    fn write_is_idempotent() {
        let dir = TempDir::new();
        let path = dir.path();
        let account = sample_account();
        write_account_at(&account, &path).unwrap();
        write_account_at(&account, &path).unwrap();
        let written = read_root_at(&path).unwrap();
        assert_eq!(written["allAccounts"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn written_file_marks_account_as_current() {
        let dir = TempDir::new();
        let path = dir.path();
        let account = sample_account();
        write_account_at(&account, &path).unwrap();
        let written = read_root_at(&path).unwrap();
        assert!(account.matches_auth_root(&written));
    }

    #[test]
    fn blank_secret_token_is_not_treated_as_login() {
        let root = json!({"auth": {"accessToken": ""}});
        let mut account = Account::blank(Variant::Cn);
        account.access_token = json!("");
        assert!(!account.matches_auth_root(&root));
    }
}
