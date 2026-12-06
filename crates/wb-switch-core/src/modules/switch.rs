//! 切换编排：备份 → 关闭客户端 → 写认证 → 启动。
//!
//! 顺序不能变：客户端还在跑时写认证文件，它退出时会把旧登录态写回去。写认证失败时
//! 不启动客户端，避免用户以为切换成功却在旧账号里继续工作。

use std::path::PathBuf;
use std::time::Duration;

use super::account::Account;
use super::auth_file;
use super::process;

/// 切换选项。
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// 写入前关闭正在运行的客户端。
    pub close_before: bool,
    /// 写入后重新启动客户端。
    pub launch_after: bool,
    /// 覆盖前备份当前认证文件。
    pub backup: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            close_before: true,
            launch_after: true,
            backup: true,
        }
    }
}

/// 切换结果。
#[derive(Debug, Default)]
pub struct Outcome {
    pub backup: Option<PathBuf>,
    /// 实际执行的步骤说明，直接展示给用户。
    pub steps: Vec<String>,
    pub relaunched: bool,
    /// 成功但需要用户注意的提示（例如找不到客户端可执行文件）。
    pub warnings: Vec<String>,
    /// 本次探测到的客户端可执行文件，供缓存。
    pub exe: Option<PathBuf>,
}

/// 执行一次切换。
pub fn switch(
    account: &Account,
    options: Options,
    cached_exe: Option<PathBuf>,
    progress: &dyn Fn(&str),
) -> Result<Outcome, String> {
    let variant = account.variant;
    let mut outcome = Outcome::default();

    progress("检查客户端状态…");
    let running_before = process::is_running(variant);
    outcome.steps.push(if running_before {
        format!("{} 正在运行", variant.app_name())
    } else {
        format!("{} 未运行", variant.app_name())
    });

    if options.backup {
        progress("备份当前认证文件…");
        match auth_file::backup_current(variant) {
            Some(path) => {
                outcome.steps.push(format!("已备份到 {}", path.display()));
                outcome.backup = Some(path);
            }
            None => outcome.steps.push("没有可备份的认证文件".to_string()),
        }
    }

    if options.close_before && running_before {
        progress(&format!("正在关闭 {}…", variant.app_name()));
        process::close(variant, Duration::from_secs(20))?;
        outcome.steps.push(format!("已关闭 {}", variant.app_name()));
    }

    progress("正在写入认证文件…");
    auth_file::write_account(account)?;
    outcome.steps.push(format!(
        "已写入 {}",
        auth_file::auth_path(variant).display()
    ));

    if options.launch_after {
        let exe = cached_exe
            .filter(|path| path.is_file())
            .or_else(|| process::find_exe(variant));
        match exe {
            Some(exe) => {
                progress(&format!("正在启动 {}…", variant.app_name()));
                process::launch(variant, &exe)?;
                outcome.steps.push(format!("已启动 {}", exe.display()));
                outcome.relaunched = true;
                outcome.exe = Some(exe);
            }
            None => {
                // 找不到客户端不算切换失败：认证文件已经写好，用户手动启动也能生效。
                let warning = format!("未找到 {} 的安装位置，请手动启动", variant.app_name());
                outcome.warnings.push(warning.clone());
                outcome.steps.push(warning);
            }
        }
    }

    progress("切换完成");
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_options_are_safe() {
        let options = Options::default();
        assert!(options.close_before, "默认必须关闭客户端再写");
        assert!(options.backup, "默认必须备份");
        assert!(options.launch_after);
    }
}
