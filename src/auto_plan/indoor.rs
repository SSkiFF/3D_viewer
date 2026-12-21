use super::AutoPlanState;

pub fn run_indoor_detection(state: &mut AutoPlanState) -> String {
    let p = &state.indoor;
    let msg = format!(
        "Этап 3 (помещение) запущен: высота сечения {:.2} м, порог подоконника {:.2} м, выравнивание 90° {}",
        p.slice_height_m, p.sill_threshold_m, if p.align_90 { "да" } else { "нет" },
    );
    state.report(msg.clone());
    msg
}
