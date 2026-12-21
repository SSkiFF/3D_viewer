use super::AutoPlanState;

pub fn run_plan_export(state: &mut AutoPlanState) -> String {
    let msg = format!(
        "Этап 4 (экспорт) запущен: масштаб 1:{}, реальные координаты {}",
        state.export.scale,
        if state.export.real_coords { "да" } else { "нет" },
    );
    state.report(msg.clone());
    msg
}

pub fn clear_vectors(state: &mut AutoPlanState) -> String {
    for l in [
        &mut state.layers.walls,
        &mut state.layers.fences,
        &mut state.layers.stairs,
        &mut state.layers.windows,
        &mut state.layers.doors,
    ] {
        l.count = 0;
    }
    let msg = "Векторы плана очищены (заглушка)".to_string();
    state.report(msg.clone());
    msg
}
