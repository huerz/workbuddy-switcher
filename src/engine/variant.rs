//! WorkBuddy 档位（国内版 / 国际版）的单一事实来源。
//!
//! 档位差异只有这几处：认证文件名、进程映像名、API 基址、数据根、OAuth `platform`。
//! 其它模块不得再出现档位相关字面量。

use std::path::PathBuf;

/// 档位。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Variant {
    /// 国内版：`www.codebuddy.cn`。
    Cn,
    /// 国际版：`www.workbuddy.ai`。
    Ai,
}

impl Variant {
    pub const ALL: [Variant; 2] = [Variant::Cn, Variant::Ai];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cn => "cn",
            Self::Ai => "ai",
        }
    }

    /// 界面展示名。
    pub fn label(self) -> &'static str {
        match self {
            Self::Cn => "国内版",
            Self::Ai => "国际版",
        }
    }

    /// 解析档位；空 / 未知一律回落国内版（与原项目一致，历史数据零迁移）。
    pub fn parse(raw: Option<&str>) -> Self {
        match raw
            .map(str::trim)
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "ai" | "intl" | "global" => Self::Ai,
            _ => Self::Cn,
        }
    }

    /// 由账号域名兜底判定档位：只认 `.workbuddy.ai` 后缀，避免相似域名误判。
    pub fn from_domain(domain: Option<&str>) -> Self {
        match domain {
            Some(domain)
                if domain
                    .trim()
                    .to_ascii_lowercase()
                    .ends_with(".workbuddy.ai") =>
            {
                Self::Ai
            }
            _ => Self::Cn,
        }
    }

    /// 登录态文件名。
    pub fn auth_file_name(self) -> &'static str {
        match self {
            Self::Cn => "workbuddy-desktop.info",
            Self::Ai => "workbuddy-desktop-ai.info",
        }
    }

    /// 登录态文件完整路径。
    ///
    /// Windows：`%LOCALAPPDATA%\CodeBuddyExtension\Data\Public\auth\`
    /// macOS：`~/Library/Application Support/CodeBuddyExtension/Data/Public/auth/`
    /// Linux：`~/.local/share/CodeBuddyExtension/Data/Public/auth/`
    pub fn auth_path(self) -> PathBuf {
        self.auth_dir().join(self.auth_file_name())
    }

    pub fn auth_dir(self) -> PathBuf {
        let base = platform_data_dir();
        base.join("CodeBuddyExtension")
            .join("Data")
            .join("Public")
            .join("auth")
    }

    /// 切换前备份文件名（两档位可区分，避免同名互相覆盖）。
    pub fn backup_file_name(self, stamp: &str) -> String {
        let stem = self.auth_file_name().trim_end_matches(".info");
        format!("{stem}.{stamp}.info")
    }

    /// 进程映像名（不含 `.exe`）。
    pub fn image_name(self) -> &'static str {
        match self {
            Self::Cn => "WorkBuddy",
            Self::Ai => "WorkBuddyAI",
        }
    }

    /// 客户端展示名。
    pub fn app_name(self) -> &'static str {
        match self {
            Self::Cn => "WorkBuddy",
            Self::Ai => "WorkBuddy AI",
        }
    }
}

/// 平台级本地数据目录。
fn platform_data_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        match std::env::var_os("LOCALAPPDATA") {
            Some(dir) => PathBuf::from(dir),
            None => dirs::home_dir()
                .unwrap_or_default()
                .join("AppData")
                .join("Local"),
        }
    }

    #[cfg(target_os = "macos")]
    {
        dirs::home_dir()
            .unwrap_or_default()
            .join("Library")
            .join("Application Support")
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        dirs::home_dir()
            .unwrap_or_default()
            .join(".local")
            .join("share")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_is_backward_compatible() {
        assert_eq!(Variant::parse(None), Variant::Cn);
        assert_eq!(Variant::parse(Some("")), Variant::Cn);
        assert_eq!(Variant::parse(Some("unknown")), Variant::Cn);
        assert_eq!(Variant::parse(Some("AI")), Variant::Ai);
        assert_eq!(Variant::parse(Some("intl")), Variant::Ai);
    }

    #[test]
    fn domain_suffix_is_strict() {
        assert_eq!(Variant::from_domain(Some("www.workbuddy.ai")), Variant::Ai);
        assert_eq!(
            Variant::from_domain(Some("www.workbuddy.ai.evil.com")),
            Variant::Cn
        );
        assert_eq!(Variant::from_domain(Some("www.codebuddy.cn")), Variant::Cn);
        assert_eq!(Variant::from_domain(None), Variant::Cn);
    }

    #[test]
    fn auth_files_share_dir_but_not_name() {
        let cn = Variant::Cn.auth_path();
        let ai = Variant::Ai.auth_path();
        assert_eq!(cn.parent(), ai.parent());
        assert!(cn.to_string_lossy().ends_with("workbuddy-desktop.info"));
        assert!(ai.to_string_lossy().ends_with("workbuddy-desktop-ai.info"));
        assert_ne!(cn, ai);
    }

    #[test]
    fn backup_names_are_distinguishable() {
        assert_eq!(
            Variant::Cn.backup_file_name("20261206T120000"),
            "workbuddy-desktop.20261206T120000.info"
        );
        assert_eq!(
            Variant::Ai.backup_file_name("20261206T120000"),
            "workbuddy-desktop-ai.20261206T120000.info"
        );
    }
}
