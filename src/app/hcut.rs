use super::*;

impl App {
    /// Панель «Сечение по высоте» (F4). Рисует горизонтальную секущую плоскость.
    pub fn hcut_panel(&mut self, ctx: &egui::Context) {
        if !self.show_hcut { return; }
        let mut open = true;
        egui::Window::new("✂ Сечение по высоте (F4)")
            .open(&mut open).movable(true).collapsible(true)
            .default_pos(egui::pos2(640.0, 420.0)).default_size(egui::vec2(300.0, 150.0))
            .show(ctx, |ui| {
                if ui.checkbox(&mut self.hcut_on, "Включено").changed() {
                    self.say(if self.hcut_on { "Сечение по высоте включено" } else { "Сечение по высоте выключено" });
                }
                let Some(c) = self.clouds.get(self.active) else {
                    ui.label("Нет активного облака"); return;
                };
                let zmin = c.bounds_min.z; let zmax = c.bounds_max.z;
                if self.hcut_z < zmin || self.hcut_z > zmax { self.hcut_z = (zmin + zmax) * 0.5; }
                ui.horizontal(|ui| {
                    ui.label("Высота:");
                    ui.add(egui::Slider::new(&mut self.hcut_z, zmin..=zmax).show_value(false));
                    let rep = self.real_offset();
                    ui.label(format!("{:.2} м", self.hcut_z as f64 + rep[2]));
                });
                ui.horizontal(|ui| {
                    ui.radio_value(&mut self.hcut_below, true, "Скрыть выше");
                    ui.radio_value(&mut self.hcut_below, false, "Скрыть ниже");
                });
                ui.label(egui::RichText::new("F4 — вкл/выкл. Работает для точек и CAD-линий.").weak().small());
            });
        self.show_hcut = open;
    }

    /// Значения для uniform'а: (порог, ниже_скрывать). Порог 0 = выключено.
    pub fn hcut_uniform(&self) -> (f32, bool) {
        if self.hcut_on { (self.hcut_z, self.hcut_below) } else { (0.0, false) }
    }
}