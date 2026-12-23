use super::*;

impl App {
    pub fn license_show(&mut self, ctx: &egui::Context) {
        crate::license::show_window(&mut self.license, ctx);
    }
}
