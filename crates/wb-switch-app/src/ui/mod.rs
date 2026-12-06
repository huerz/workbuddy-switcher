//! 界面公共部分：中文字体、配色与小组件。

pub mod accounts;
pub mod logs;
pub mod settings;

use eframe::egui;

use wb_switch_core::modules::variant::Variant;

/// 强调色。
pub const ACCENT: egui::Color32 = egui::Color32::from_rgb(0x3B, 0x82, 0xF6);
pub const OK: egui::Color32 = egui::Color32::from_rgb(0x2E, 0xA0, 0x43);
pub const WARN: egui::Color32 = egui::Color32::from_rgb(0xD8, 0x8A, 0x00);
pub const DANGER: egui::Color32 = egui::Color32::from_rgb(0xD1, 0x3B, 0x3B);

/// 载入系统中文字体；egui 自带字体不含 CJK，不载入会整屏方框。
pub fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut loaded = false;

    for (name, path) in font_candidates() {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        fonts
            .font_data
            .insert(name.to_string(), egui::FontData::from_owned(bytes).into());
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts
                .families
                .entry(family)
                .or_default()
                .insert(0, name.to_string());
        }
        loaded = true;
        break;
    }

    if loaded {
        ctx.set_fonts(fonts);
    }
}

fn font_candidates() -> Vec<(&'static str, String)> {
    let mut paths: Vec<(&'static str, String)> = Vec::new();

    #[cfg(target_os = "windows")]
    {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string());
        for file in [
            "msyh.ttc",
            "msyh.ttf",
            "simhei.ttf",
            "simsun.ttc",
            "Deng.ttf",
        ] {
            paths.push(("cjk", format!("{windir}\\Fonts\\{file}")));
        }
    }

    #[cfg(target_os = "macos")]
    {
        for file in [
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/STHeiti Light.ttc",
            "/Library/Fonts/Arial Unicode.ttf",
        ] {
            paths.push(("cjk", file.to_string()));
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        for file in [
            "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        ] {
            paths.push(("cjk", file.to_string()));
        }
    }

    paths
}

/// 应用主题与间距。
pub fn apply_theme(ctx: &egui::Context, dark: bool) {
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.selection.bg_fill = ACCENT.gamma_multiply(0.45);
    visuals.hyperlink_color = ACCENT;
    ctx.set_visuals(visuals);

    ctx.style_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 4.0);
        style.spacing.interact_size.y = 24.0;
    });
}

/// 档位徽标。
pub fn variant_badge(ui: &mut egui::Ui, variant: Variant) {
    let color = match variant {
        Variant::Cn => egui::Color32::from_rgb(0xC0, 0x39, 0x2B),
        Variant::Ai => egui::Color32::from_rgb(0x1F, 0x6F, 0xB2),
    };
    ui.label(
        egui::RichText::new(variant.label())
            .small()
            .color(color)
            .strong(),
    );
}

/// 一行「键：值」，值可选颜色。
pub fn kv(ui: &mut egui::Ui, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(key).weak().small());
        ui.label(egui::RichText::new(value).small());
    });
}

/// 到期信息文本与颜色。
pub fn expiry_chip(ui: &mut egui::Ui, expires_at: Option<i64>) {
    let (text, days) = wb_switch_core::modules::config::expiry_text(expires_at);
    let color = match days {
        Some(days) if days < 0 => DANGER,
        Some(0..=7) => WARN,
        Some(_) => OK,
        None => ui.visuals().weak_text_color(),
    };
    ui.label(egui::RichText::new(text).small().color(color));
}
