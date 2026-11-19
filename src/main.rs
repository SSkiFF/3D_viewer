// ... (в начале файла импорты остаются теми же)

impl ApplicationHandler for State {
    fn resumed(&mut self, _event_loop: &ActiveEventLoop) {
        if self.render_state.is_none() {
            self.render_state = Some(pollster::block_on(RenderState::new(self.window.clone())));
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if let Some(egui_state) = &mut self.egui_state { egui_state.on_window_event(&self.window, &event); }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(physical_size) => {
                if let Some(rs) = &mut self.render_state { rs.resize(physical_size); }
                self.camera.aspect = physical_size.width as f32 / physical_size.height as f32;
                self.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                if let Ok(Some(cloud)) = self.app.process_loading() {
                    self.camera.eye = cloud.center() + glam::Vec3::new(0.0, 0.0, cloud.size().length() * 1.5);
                    self.camera.target = cloud.center();
                    if let Some(rs) = &mut self.render_state { rs.update_points(&cloud); }
                    self.app.clouds.push(cloud);
                }

                // Обновляем стены в рендерере, если они изменились
                if let Some(rs) = &mut self.render_state {
                    rs.update_walls(&self.app.walls);
                }

                let raw_input = self.egui_state.as_mut().unwrap().take_egui_input(&self.window);
                self.egui_context.run(raw_input, |ctx| { self.app.ui(ctx); });
                
                if let Some(rs) = &mut self.render_state {
                    if let Err(e) = rs.render(&self.camera) {
                        if matches!(e, wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) { rs.resize(self.window.inner_size()); }
                    }
                }
                self.window.request_redraw();
            }
            _ => {}
        }
    }
    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) { self.window.request_redraw(); }
}
// ... (остальное без изменений)