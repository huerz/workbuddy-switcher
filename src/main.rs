use eframe::egui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([520.0, 420.0])
            .with_title("wb-switcher"),
        ..Default::default()
    };
    eframe::run_native(
        "wb-switcher",
        options,
        Box::new(|_cc| Ok(Box::new(App::default()))),
    )
}

#[derive(Default)]
struct App {
    accounts: Vec<String>,
    selected: usize,
    status: String,
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("wb-switcher");
            ui.separator();
            ui.label("账号列表（MVP）");
            for (i, name) in self.accounts.iter().enumerate() {
                ui.radio_value(&mut self.selected, i, name);
            }
            if ui.button("添加演示账号").clicked() {
                self.accounts.push(format!("account-{}", self.accounts.len() + 1));
                self.status = format!("已添加，共 {} 个账号", self.accounts.len());
            }
            ui.separator();
            ui.label(&self.status);
        });
    }
}
