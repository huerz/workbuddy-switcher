//! 账号数据模型。
//!
//! token 字段是 [`serde_json::Value`]：WorkBuddy 5.6 起 `accessToken` / `refreshToken`
//! 可能是 `{"$wbEncrypted": …}` 加密信封，必须原样保存与写回，任何「取成字符串」的
//! 转换都会静默毁掉登录态。

use serde_json::{Map, Value};

use crate::modules::config::{new_id, now_ms};
use crate::modules::variant::Variant;

/// 卡片上显示哪个字段。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayField {
    /// 自动：邮箱 → 昵称 → uid。
    Auto,
    Note,
    Nickname,
    Phone,
}

impl DisplayField {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Note => "note",
            Self::Nickname => "nickname",
            Self::Phone => "phone",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "note" => Self::Note,
            "nickname" => Self::Nickname,
            "phone" => Self::Phone,
            _ => Self::Auto,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动",
            Self::Note => "备注",
            Self::Nickname => "昵称",
            Self::Phone => "手机号",
        }
    }
}

/// 一条账号记录。
#[derive(Clone, Debug)]
pub struct Account {
    pub id: String,
    pub variant: Variant,
    pub uid: Option<String>,
    pub nickname: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub note: Option<String>,
    pub display_field: DisplayField,
    pub token_type: String,
    pub domain: Option<String>,
    /// 明文 token 或加密信封，两者都按 JSON 原样保存。
    pub access_token: Value,
    pub refresh_token: Option<Value>,
    pub expires_at: Option<i64>,
    pub refresh_expires_at: Option<i64>,
    pub enterprise_name: Option<String>,
    /// 官方文件的 `account` 段原样快照（切换时合并回写）。
    pub profile_raw: Value,
    /// 官方文件整体原样快照（含 `auth` 段）。
    pub auth_raw: Value,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_switch_at: Option<i64>,
}

impl Account {
    /// 新建一条空账号（导入流程会填充字段）。
    pub fn blank(variant: Variant) -> Self {
        let ts = now_ms();
        Self {
            id: new_id(),
            variant,
            uid: None,
            nickname: None,
            email: None,
            phone: None,
            note: None,
            display_field: DisplayField::Auto,
            token_type: "Bearer".to_string(),
            domain: None,
            access_token: Value::String(String::new()),
            refresh_token: None,
            expires_at: None,
            refresh_expires_at: None,
            enterprise_name: None,
            profile_raw: Value::Object(Map::new()),
            auth_raw: Value::Object(Map::new()),
            created_at: ts,
            updated_at: ts,
            last_switch_at: None,
        }
    }

    /// 卡片标题：按 `display_field` 选择，兜底 邮箱 → 昵称 → uid。
    pub fn title(&self) -> String {
        let picked = match self.display_field {
            DisplayField::Note => self.note.clone(),
            DisplayField::Nickname => self.nickname.clone(),
            DisplayField::Phone => self.phone.clone(),
            DisplayField::Auto => None,
        };
        picked
            .filter(|s| !s.trim().is_empty())
            .or_else(|| non_empty(&self.email))
            .or_else(|| non_empty(&self.nickname))
            .or_else(|| {
                // WorkBuddy 会把昵称加密保存，此时只剩 uid（通常是 UUID）；
                // 长 uid 截断展示，完整值仍在副标题里。
                non_empty(&self.uid).map(|uid| {
                    if uid.chars().count() > 12 {
                        format!("{}…", uid.chars().take(8).collect::<String>())
                    } else {
                        uid
                    }
                })
            })
            .unwrap_or_else(|| "未知账号".to_string())
    }

    /// 副标题：uid 或域名。
    pub fn subtitle(&self) -> String {
        match (&self.uid, &self.domain) {
            (Some(uid), _) if !uid.is_empty() => format!("uid {uid}"),
            (_, Some(domain)) if !domain.is_empty() => domain.clone(),
            _ => "—".to_string(),
        }
    }

    /// 是否为「本机当前登录」：以 accessToken（明文或信封）按值比较。
    pub fn matches_auth_root(&self, root: &Value) -> bool {
        let file_token = root
            .get("auth")
            .and_then(|auth| auth.get("accessToken"))
            .cloned()
            .unwrap_or(Value::Null);
        tokens_match(&file_token, &self.access_token)
    }

    /// token 是否为加密信封（加密凭据无法直接用于 HTTP，但可原样写回）。
    pub fn token_is_encrypted(&self) -> bool {
        is_envelope(&self.access_token)
    }

    /// 导出为可再次导入的 JSON（含 token，属于敏感文件）。
    pub fn to_export_json(&self) -> Value {
        serde_json::json!({
            "id": self.id,
            "variant": self.variant.as_str(),
            "uid": self.uid,
            "nickname": self.nickname,
            "email": self.email,
            "phone": self.phone,
            "note": self.note,
            "displayField": self.display_field.as_str(),
            "tokenType": self.token_type,
            "domain": self.domain,
            "access_token": self.access_token,
            "refresh_token": self.refresh_token,
            "expiresAt": self.expires_at,
            "refreshExpiresAt": self.refresh_expires_at,
            "enterpriseName": self.enterprise_name,
            "profile_raw": self.profile_raw,
            "auth_raw": self.auth_raw,
            "createdAt": self.created_at,
        })
    }

    /// 从本程序导出的 JSON 还原账号；也兼容 `~/.wb-switch/accounts.json` 的旧结构。
    pub fn from_export_json(value: &Value) -> Option<Self> {
        let access_token =
            secret_value(value, "access_token").or_else(|| secret_value(value, "accessToken"))?;
        let domain = get_str(value, "domain");
        let variant = get_str(value, "variant")
            .map(|raw| Variant::parse(Some(&raw)))
            .unwrap_or_else(|| Variant::from_domain(domain.as_deref()));

        let mut account = Self::blank(variant);
        if let Some(id) = get_str(value, "id") {
            account.id = id;
        }
        account.uid = get_str(value, "uid");
        account.nickname = get_str(value, "nickname");
        account.email = get_str(value, "email");
        account.phone = get_str(value, "phone").or_else(|| {
            value
                .get("profile_raw")
                .and_then(|profile| get_str(profile, "phoneNumber"))
        });
        account.note = get_str(value, "note");
        account.display_field = DisplayField::parse(
            value
                .get("displayField")
                .and_then(Value::as_str)
                .unwrap_or("auto"),
        );
        account.token_type = get_str(value, "tokenType")
            .or_else(|| get_str(value, "token_type"))
            .unwrap_or_else(|| "Bearer".to_string());
        account.domain = domain;
        account.access_token = access_token;
        account.refresh_token =
            secret_value(value, "refresh_token").or_else(|| secret_value(value, "refreshToken"));
        account.expires_at = value.get("expiresAt").and_then(as_i64);
        account.refresh_expires_at = value.get("refreshExpiresAt").and_then(as_i64);
        account.enterprise_name = get_str(value, "enterpriseName");
        account.profile_raw = value.get("profile_raw").cloned().unwrap_or(Value::Null);
        account.auth_raw = value.get("auth_raw").cloned().unwrap_or(Value::Null);
        if let Some(created) = value.get("createdAt").and_then(as_i64) {
            account.created_at = created;
        }
        Some(account)
    }
}

fn as_i64(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
}

pub fn is_envelope(value: &Value) -> bool {
    matches!(value, Value::Object(map) if map.contains_key("$wbEncrypted"))
}

/// 空串 / 纯空白 / null 都视为「没有 token」。
fn token_is_blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        _ => false,
    }
}

/// 两个 token 是否是同一凭据。空 token 不算匹配，否则两条空凭据账号会互相判为当前登录。
pub fn tokens_match(left: &Value, right: &Value) -> bool {
    if token_is_blank(left) || token_is_blank(right) {
        return false;
    }
    left == right
}

/// 取非空字符串字段；空 / 缺失返回 None。
pub fn get_str(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// 取「可能是字符串、也可能是加密信封」的字段，空白字符串视为没有值。
pub fn secret_value(value: &Value, key: &str) -> Option<Value> {
    match value.get(key) {
        Some(Value::String(s)) if !s.trim().is_empty() => Some(Value::String(s.clone())),
        Some(v @ Value::Object(map)) if map.contains_key("$wbEncrypted") => Some(v.clone()),
        _ => None,
    }
}

fn non_empty(value: &Option<String>) -> Option<String> {
    value
        .as_ref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn title_prefers_configured_field() {
        let mut acc = Account::blank(Variant::Cn);
        acc.note = Some("工作号".to_string());
        acc.email = Some("a@b.c".to_string());
        assert_eq!(acc.title(), "a@b.c");

        acc.display_field = DisplayField::Note;
        assert_eq!(acc.title(), "工作号");

        // 备注为空时回落邮箱，而不是显示空白。
        acc.note = Some("   ".to_string());
        assert_eq!(acc.title(), "a@b.c");
    }

    #[test]
    fn envelope_token_is_preserved() {
        let acc = Account {
            access_token: json!({"$wbEncrypted": 1, "envelope": "x"}),
            ..Account::blank(Variant::Cn)
        };
        assert!(acc.token_is_encrypted());
    }

    #[test]
    fn blank_secret_is_not_a_token() {
        assert!(secret_value(&json!({"t": "  "}), "t").is_none());
        assert!(secret_value(&json!({"t": "abc"}), "t").is_some());
        assert!(secret_value(&json!({"t": {"$wbEncrypted": 1}}), "t").is_some());
    }
}
