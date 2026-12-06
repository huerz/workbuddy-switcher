//! 客户端进程：探测、关闭、启动。
//!
//! 写认证文件前必须先让客户端退出，否则它退出时会把内存里的旧登录态再写回文件，
//! 造成「切了但没生效」。这里按档位精确匹配进程映像名，避免误杀同名的其它程序。

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use super::config::normalize_image_name;
use super::variant::Variant;

/// 进程是否在运行。
pub fn is_running(variant: Variant) -> bool {
    let target = normalize_image_name(variant.image_name());
    running_images()
        .iter()
        .any(|image| normalize_image_name(image) == target)
}

/// 关闭客户端并等待其退出。
pub fn close(variant: Variant, timeout: Duration) -> Result<(), String> {
    if !is_running(variant) {
        return Ok(());
    }
    terminate(variant)?;

    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if !is_running(variant) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(format!(
        "{} 未在 {} 秒内退出，请手动关闭后重试",
        variant.app_name(),
        timeout.as_secs()
    ))
}

/// 启动客户端；返回实际使用的可执行文件。
pub fn launch(variant: Variant, exe: &Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let _ = variant;
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        Command::new(exe)
            .current_dir(exe.parent().unwrap_or(Path::new(".")))
            .creation_flags(0x0000_0008) // DETACHED_PROCESS：不继承本程序的句柄
            .spawn()
            .map_err(|error| format!("启动 {} 失败：{error}", exe.display()))?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        let app = exe.to_string_lossy().to_string();
        Command::new("open")
            .args(["-a", &app])
            .spawn()
            .map_err(|error| format!("启动 {} 失败：{error}", variant.app_name()))?;
        Ok(())
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        Command::new(exe)
            .spawn()
            .map_err(|error| format!("启动 {} 失败：{error}", exe.display()))?;
        Ok(())
    }
}

/// 定位客户端可执行文件：常见安装路径 → 注册表（仅 Windows）。
pub fn find_exe(variant: Variant) -> Option<PathBuf> {
    for candidate in candidate_paths(variant) {
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(path) = from_registry(variant) {
            return Some(path);
        }
    }
    None
}

/// 常见安装路径（按优先级）。
fn candidate_paths(variant: Variant) -> Vec<PathBuf> {
    let image = variant.image_name();
    let app = variant.app_name();
    let mut paths = Vec::new();

    #[cfg(target_os = "windows")]
    {
        let image_file = format!("{image}.exe");
        let mut roots: Vec<PathBuf> = Vec::new();
        for key in ["LOCALAPPDATA", "PROGRAMFILES", "PROGRAMFILES(X86)"] {
            if let Some(dir) = std::env::var_os(key) {
                roots.push(PathBuf::from(dir));
            }
        }
        // 国内版 / 国际版安装目录名可能带空格，两种都试。
        for root in &roots {
            for dir in [app, image, "Tencent\\WorkBuddy", "WorkBuddy\\WorkBuddy"] {
                paths.push(root.join(dir).join(&image_file));
            }
            paths.push(root.join("Programs").join(app).join(&image_file));
            paths.push(root.join("Programs").join(image).join(&image_file));
        }
    }

    #[cfg(target_os = "macos")]
    {
        paths.push(PathBuf::from(format!("/Applications/{app}.app")));
        if let Some(home) = dirs::home_dir() {
            paths.push(home.join("Applications").join(format!("{app}.app")));
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        paths.push(PathBuf::from(if variant == Variant::Cn {
            "/usr/bin/workbuddy"
        } else {
            "/usr/bin/workbuddy-ai"
        }));
    }

    paths
}

// ----------------------------------------------------------------------
// 平台实现
// ----------------------------------------------------------------------

#[cfg(target_os = "windows")]
fn hidden(command: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    command.creation_flags(0x0800_0000) // CREATE_NO_WINDOW
}

#[cfg(target_os = "windows")]
fn running_images() -> Vec<String> {
    let output = hidden(Command::new("tasklist").args(["/FO", "CSV", "/NH"])).output();
    let Ok(output) = output else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let rest = line.strip_prefix('"')?;
            let end = rest.find('"')?;
            Some(rest[..end].to_string())
        })
        .collect()
}

#[cfg(target_os = "windows")]
fn terminate(variant: Variant) -> Result<(), String> {
    let image = format!("{}.exe", variant.image_name());
    // 先温和关闭：WorkBuddy 对 WM_CLOSE 会正常落盘；对无窗口进程 taskkill 直接失败。
    let image = image.as_str();
    let _ = hidden(Command::new("taskkill").args(["/IM", image, "/T"])).output();
    std::thread::sleep(Duration::from_millis(800));
    if is_running(variant) {
        hidden(Command::new("taskkill").args(["/IM", image, "/T", "/F"]))
            .output()
            .map_err(|error| format!("调用 taskkill 失败：{error}"))?;
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn from_registry(variant: Variant) -> Option<PathBuf> {
    let needle = variant.image_name().to_ascii_lowercase();
    for root in [
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall",
        r"HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall",
        r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
    ] {
        let output =
            hidden(Command::new("reg").args(["query", root, "/s", "/v", "DisplayIcon"])).output();
        let Ok(output) = output else {
            continue;
        };
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines() {
            let lower = line.to_ascii_lowercase();
            if !lower.contains(&needle) {
                continue;
            }
            let Some(index) = lower.find("reg_sz").or_else(|| lower.find("reg_expand_sz")) else {
                continue;
            };
            let value = line[index..]
                .split_whitespace()
                .skip(1)
                .collect::<Vec<_>>()
                .join(" ");
            let value = value.trim().trim_matches('"');
            let value = value.split(",0").next().unwrap_or(value).trim();
            let path = PathBuf::from(value);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn running_images() -> Vec<String> {
    let output = Command::new("pgrep").arg("-lf").arg("WorkBuddy").output();
    let Ok(output) = output else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .map(|line| line.split_whitespace().nth(1).unwrap_or("").to_string())
        .filter(|name| !name.is_empty())
        .collect()
}

#[cfg(target_os = "macos")]
fn terminate(variant: Variant) -> Result<(), String> {
    let _ = Command::new("osascript")
        .args([
            "-e",
            &format!("tell application \"{}\" to quit", variant.app_name()),
        ])
        .output();
    std::thread::sleep(Duration::from_millis(1000));
    if is_running(variant) {
        let _ = Command::new("pkill")
            .args(["-f", variant.image_name()])
            .output();
    }
    Ok(())
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn running_images() -> Vec<String> {
    let output = Command::new("ps").args(["-eo", "comm"]).output();
    let Ok(output) = output else {
        return Vec::new();
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| line.rsplit('/').next().unwrap_or(line).trim().to_string())
        .collect()
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn terminate(variant: Variant) -> Result<(), String> {
    Command::new("pkill")
        .args(["-f", variant.image_name()])
        .output()
        .map_err(|error| format!("调用 pkill 失败：{error}"))?;
    Ok(())
}

/// 在系统文件管理器里打开目录。
pub fn reveal_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        hidden(Command::new("explorer").arg(dir)).spawn()?;
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg(dir).spawn()?;
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        Command::new("xdg-open").arg(dir).spawn()?;
    }
    Ok(())
}

/// 用系统默认浏览器打开链接。
pub fn open_url(url: &str) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        // 用 cmd /c start 而不是 explorer：后者对带查询串的 URL 会截断。
        hidden(Command::new("cmd").args(["/C", "start", "", url])).spawn()?;
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg(url).spawn()?;
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        Command::new("xdg-open").arg(url).spawn()?;
    }
    Ok(())
}
