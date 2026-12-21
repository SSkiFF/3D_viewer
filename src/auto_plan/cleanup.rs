use super::AutoPlanState;

pub fn run_cleanup(state: &mut AutoPlanState) -> String {
    let msg = format!(
        "Этап 1 (очистка) запущен: радиус {:.2} м, мин. точек {}, авто/люди {}, воздушный шум {}",
        state.cleanup.neighbor_radius_m,
        state.cleanup.min_points,
        if state.cleanup.remove_vehicles_people { "да" } else { "нет" },
        if state.cleanup.remove_air_noise { "да" } else { "нет" },
    );
    state.report(msg.clone());
    msg
}

pub fn reset_cleanup(state: &mut AutoPlanState) -> String {
    let msg = "Фильтр очистки сброшен: исходные точки возвращены (заглушка)".to_string();
    state.report(msg.clone());
    msg
}
