//! GitHub 版本检查与手动下载入口。
//!
//! 只读取公开仓库的 Releases / Tags，不做自动下载与安装：整包更新涉及签名与替换正在
//! 运行的可执行文件，桌面版更适合给出链接让用户自己决定。

use std::time::Duration;

use serde_json::Value;

/// 本程序对应的仓库。
pub const REPO: &str = "huerz/workbuddy-switcher";

/// 当前版本（与 Cargo.toml 保持一致）。
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug)]
pub struct RemoteVersion {
    pub tag: String,
    pub url: String,
    pub published_at: String,
    pub notes: String,
    pub source: &'static str,
}

/// 查询远端最新版本。仓库尚无 Release 时回落到 Tags。
pub fn check_latest() -> Result<Option<RemoteVersion>, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent(format!("wb-switcher/{CURRENT_VERSION}"))
        .build()
        .map_err(|error| format!("创建 HTTP 客户端失败：{error}"))?;

    let release_url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    match client.get(&release_url).send() {
        Ok(response) if response.status().is_success() => {
            let value: Value = response
                .json()
                .map_err(|error| format!("解析 Release 失败：{error}"))?;
            let tag = value
                .get("tag_name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if tag.is_empty() {
                return Ok(None);
            }
            return Ok(Some(RemoteVersion {
                tag,
                url: value
                    .get("html_url")
                    .and_then(Value::as_str)
                    .unwrap_or(&release_url)
                    .to_string(),
                published_at: value
                    .get("published_at")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                notes: value
                    .get("body")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .chars()
                    .take(500)
                    .collect(),
                source: "release",
            }));
        }
        Ok(response) if response.status().as_u16() == 404 => {}
        Ok(response) => {
            return Err(format!("GitHub 返回 HTTP {}", response.status()));
        }
        Err(error) => return Err(format!("访问 GitHub 失败：{error}")),
    }

    let tags_url = format!("https://api.github.com/repos/{REPO}/tags?per_page=1");
    let response = client
        .get(&tags_url)
        .send()
        .map_err(|error| format!("访问 GitHub 失败：{error}"))?;
    if !response.status().is_success() {
        return Ok(None);
    }
    let value: Value = response
        .json()
        .map_err(|error| format!("解析 Tags 失败：{error}"))?;
    let tag = value
        .get(0)
        .and_then(|item| item.get("name"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if tag.is_empty() {
        return Ok(None);
    }
    Ok(Some(RemoteVersion {
        url: format!("https://github.com/{REPO}/releases"),
        tag,
        published_at: String::new(),
        notes: String::new(),
        source: "tag",
    }))
}

/// 远端 tag 是否比当前版本新。无法解析时按「不提示」处理。
pub fn is_newer(remote: &str, current: &str) -> bool {
    let parse = |text: &str| -> Option<Vec<u64>> {
        let core = text.trim().trim_start_matches(['v', 'V']);
        if core.is_empty() {
            return None;
        }
        core.split(['.', '-', '+'])
            .map(|part| part.parse::<u64>().ok())
            .collect()
    };
    let (Some(remote), Some(current)) = (parse(remote), parse(current)) else {
        return false;
    };
    for index in 0..remote.len().max(current.len()) {
        let left = remote.get(index).copied().unwrap_or(0);
        let right = current.get(index).copied().unwrap_or(0);
        if left != right {
            return left > right;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison_handles_prefix_and_padding() {
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("0.1.1", "0.1.0"));
        assert!(is_newer("v1.0", "0.9.9"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("v0.0.9", "0.1.0"));
        assert!(!is_newer("nightly", "0.1.0"));
    }
}
