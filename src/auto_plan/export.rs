use super::edit::PlanLayer;
use super::AutoPlanState;
use std::fmt::Write as _;
use std::io::Write as _;

/// Пары (код группы, значение) для ASCII DXF R12.
fn grp(out: &mut String, code: i32, value: &str) {
    let _ = writeln!(out, "{:>3}\r\n{}", code, value);
}
fn grp_f(out: &mut String, code: i32, value: f64) {
    grp(out, code, &format!("{:.6}", value));
}

fn build_dxf(state: &AutoPlanState, offset: [f64; 3], real: bool) -> (String, usize) {
    let mut out = String::with_capacity(4096);
    let dimscale = state.export.scale as f64;

    // HEADER
    grp(&mut out, 0, "SECTION");
    grp(&mut out, 2, "HEADER");
    grp(&mut out, 9, "$ACADVER"); grp(&mut out, 1, "AC1009");
    grp(&mut out, 9, "$INSUNITS"); grp(&mut out, 70, "6");
    grp(&mut out, 9, "$DIMSCALE"); grp_f(&mut out, 40, dimscale);
    grp(&mut out, 9, "$LTSCALE"); grp_f(&mut out, 40, dimscale);
    grp(&mut out, 9, "$MEASUREMENT"); grp(&mut out, 70, "1");
    grp(&mut out, 0, "ENDSEC");

    // TABLES: LAYER
    grp(&mut out, 0, "SECTION");
    grp(&mut out, 2, "TABLES");
    grp(&mut out, 0, "TABLE");
    grp(&mut out, 2, "LAYER");
    grp(&mut out, 70, "6");
    let layers = [
        ("0", 7u32),
        ("WALLS", PlanLayer::Walls.aci()),
        ("FENCES", PlanLayer::Fences.aci()),
        ("STAIRS", PlanLayer::Stairs.aci()),
        ("WINDOWS", PlanLayer::Windows.aci()),
        ("DOORS", PlanLayer::Doors.aci()),
    ];
    for (name, aci) in layers {
        grp(&mut out, 0, "LAYER");
        grp(&mut out, 2, name);
        grp(&mut out, 70, "0");
        grp(&mut out, 62, &aci.to_string());
        grp(&mut out, 6, "CONTINUOUS");
    }
    grp(&mut out, 0, "ENDTAB");
    grp(&mut out, 0, "ENDSEC");

    // ENTITIES
    grp(&mut out, 0, "SECTION");
    grp(&mut out, 2, "ENTITIES");
    let mut count = 0usize;
    for l in &state.plan_lines {
        let ls = super::edit::layer_ref(state, l.layer);
        if !ls.visible { continue; }
        let ox = if real { offset[0] } else { 0.0 };
        let oy = if real { offset[1] } else { 0.0 };
        let oz = if real { offset[2] } else { 0.0 };
        let x1 = l.start[0] as f64 + ox;
        let y1 = l.start[1] as f64 + oy;
        let z1 = l.start[2] as f64 + oz;
        let x2 = l.end[0] as f64 + ox;
        let y2 = l.end[1] as f64 + oy;
        let z2 = l.end[2] as f64 + oz;
        grp(&mut out, 0, "LINE");
        grp(&mut out, 8, l.layer.dxf_name());
        grp(&mut out, 62, &l.layer.aci().to_string());
        grp_f(&mut out, 10, x1);
        grp_f(&mut out, 20, y1);
        grp_f(&mut out, 30, z1);
        grp_f(&mut out, 11, x2);
        grp_f(&mut out, 21, y2);
        grp_f(&mut out, 31, z2);
        count += 1;
    }
    grp(&mut out, 0, "ENDSEC");
    grp(&mut out, 0, "EOF");
    (out, count)
}

/// Экспорт с учётом состояния приложения.
pub fn export_plan(app: &mut crate::app::App) -> String {
    let count_lines = app.auto_plan.plan_lines.len();
    if count_lines == 0 {
        let msg = "Нет векторных объектов плана для экспорта".to_string();
        app.auto_plan.report(msg.clone());
        app.say(msg.clone());
        return msg;
    }
    let def_name = "auto_plan.dxf";
    let Some(path) = crate::platform_io::FileDialog::new()
        .set_file_name(def_name)
        .add_filter("DXF", &["dxf"])
        .save_file() else {
        let msg = "Экспорт отменён".to_string();
        app.auto_plan.report(msg.clone());
        app.say(msg.clone());
        return msg;
    };
    let offset = app.real_offset();
    let real = app.auto_plan.export.real_coords;
    let (dxf, count) = build_dxf(&app.auto_plan, offset, real);
    match std::fs::File::create(&path).and_then(|mut f| f.write_all(dxf.as_bytes())) {
        Ok(_) => {
            let msg = format!(
                "План экспортирован в DXF: {} (объектов: {}, масштаб 1:{})",
                path.display(), count, app.auto_plan.export.scale
            );
            app.auto_plan.report(msg.clone());
            app.say(msg.clone());
            msg
        }
        Err(e) => {
            let msg = format!("Ошибка записи DXF: {}", e);
            app.auto_plan.report(msg.clone());
            app.say(msg.clone());
            msg
        }
    }
}

#[allow(dead_code)]
pub fn clear_vectors(state: &mut AutoPlanState) -> String {
    state.plan_lines.clear();
    state.selected_line = None;
    super::edit::recalc_counts(state);
    let msg = "Векторы плана очищены".to_string();
    state.report(msg.clone());
    msg
}

pub fn apply_request(app: &mut crate::app::App) {
    if app.auto_plan.request_export {
        app.auto_plan.request_export = false;
        export_plan(app);
    }
}
