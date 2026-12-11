warning: in the working copy of 'src/app/mod.rs', LF will be replaced by CRLF the next time Git touches it
warning: in the working copy of 'src/main.rs', LF will be replaced by CRLF the next time Git touches it
[1mdiff --git a/src/app/mod.rs b/src/app/mod.rs[m
[1mindex ac6ec8e..6e85150 100644[m
[1m--- a/src/app/mod.rs[m
[1m+++ b/src/app/mod.rs[m
[36m@@ -123,6 +123,7 @@[m [mpub struct App {[m
     pub picks: Vec<Vec3>,[m
     pub measurements: Vec<(Vec3, Vec3)>,[m
     pub selection: Vec<usize>,[m
[32m+[m[32m    pub undo_stack: Vec<Vec<Point>>,[m
     pub selection_dirty: bool,[m
     pub measure_dirty: bool,[m
     pub cloud_dirty: bool,[m
[36m@@ -219,7 +220,7 @@[m [mimpl App {[m
             select_preview: None, select_preview_dirty: false, select_line_dirty: false,[m
             select_points: Vec::new(), loaded_polys: Vec::new(),[m
             picks: Vec::new(), measurements: Vec::new(),[m
[31m-            selection: Vec::new(), selection_dirty: false, measure_dirty: false,[m
[32m+[m[32m            selection: Vec::new(), undo_stack: Vec::new(), selection_dirty: false, measure_dirty: false,[m
             cloud_dirty: false, replan_all: false,[m
             show_state: false, show_legend: true, show_color_menu: false,[m
             color_mode: ColorMode::Rgb,[m
[36m@@ -511,6 +512,7 @@[m [mimpl App {[m
     pub fn crop_keep(&mut self) {[m
         if self.selection.is_empty() { return; }[m
         let idx = self.active;[m
[32m+[m[32m        self.undo_push();[m
         let new: Vec<Point> = self.selection.iter()[m
             .filter_map(|&i| self.clouds[idx].points.get(i).copied()).collect();[m
         self.full[idx].points = new;[m
[36m@@ -522,17 +524,33 @@[m [mimpl App {[m
         self.say("Оставлено только выделенное");[m
     }[m
 [m
[32m+[m[32m    pub fn undo(&mut self) {[m
[32m+[m[32m        if let Some(v) = self.undo_stack.pop() {[m
[32m+[m[32m            let idx = self.active;[m
[32m+[m[32m            self.full[idx].points = v;[m
[32m+[m[32m            self.full[idx].recalc_bounds();[m
[32m+[m[32m            self.selection.clear(); self.select_points.clear();[m
[32m+[m[32m            self.selection_dirty = true;[m
[32m+[m[32m            self.classified = false; self.classes.clear();[m
[32m+[m[32m            self.rebuild_display();[m
[32m+[m[32m            self.say("Отменено");[m
[32m+[m[32m        } else { self.say("Нечего отменять"); }[m
[32m+[m[32m    }[m
[32m+[m
[32m+[m[32m    fn undo_push(&mut self) {[m
[32m+[m[32m        self.undo_stack.push(self.full[self.active].points.clone());[m
[32m+[m[32m        if self.undo_stack.len() > 3 { self.undo_stack.remove(0); }[m
[32m+[m[32m    }[m
[32m+[m
     pub fn crop_remove(&mut self) {[m
         if self.selection.is_empty() { return; }[m
         let idx = self.active;[m
[31m-        let n = self.full[idx].points.len();[m
[31m-        let mut mask = vec![false; n];[m
[31m-        for &i in &self.selection { if i < mask.len() { mask[i] = true; } }[m
[31m-        let mut k = 0;[m
[31m-        self.full[idx].points.retain(|_| {[m
[31m-            let keep = !mask.get(k).copied().unwrap_or(false);[m
[31m-            k += 1; keep[m
[31m-        });[m
[32m+[m[32m        self.undo_push();[m
[32m+[m[32m        let sel: std::collections::HashSet<(u32,u32,u32)> = self.selection.iter()[m
[32m+[m[32m            .filter_map(|&i| self.clouds[idx].points.get(i))[m
[32m+[m[32m            .map(|p| (p.position[0].to_bits(), p.position[1].to_bits(), p.position[2].to_bits()))[m
[32m+[m[32m            .collect();[m
[32m+[m[32m        self.full[idx].points.retain(|p| !sel.contains(&(p.position[0].to_bits(), p.position[1].to_bits(), p.position[2].to_bits())));[m
         self.full[idx].recalc_bounds();[m
         self.selection.clear(); self.select_points.clear();[m
         self.selection_dirty = true;[m
[1mdiff --git a/src/main.rs b/src/main.rs[m
[1mindex b7bb06a..4a455c8 100644[m
[1m--- a/src/main.rs[m
[1m+++ b/src/main.rs[m
[36m@@ -209,7 +209,9 @@[m [mfn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: W[m
              if !event.repeat {[m
                  if let PhysicalKey::Code(code) = event.physical_key {[m
                      if event.state == ElementState::Pressed {[m
[31m-                         if code == KeyCode::F2 {[m
[32m+[m[32m                         let ctrl = self.keys.contains(&KeyCode::ControlLeft) || self.keys.contains(&KeyCode::ControlRight);[m
[32m+[m[32m                        if ctrl && code == KeyCode::KeyZ { self.app.undo(); }[m
[32m+[m[32m                        else if code == KeyCode::F2 {[m
                              self.app.show_props = !self.app.show_props;[m
                              self.app.say(if self.app.show_props { "Свойства открыты" } else { "Свойства скрыты" });[m
                          }[m
