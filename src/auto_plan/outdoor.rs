use super::AutoPlanState;

pub fn run_outdoor_detection(state: &mut AutoPlanState) -> String {
    let p = &state.outdoor;
    let msg = format!(
        "Этап 2 (улица) запущен: стены {}, заборы {}, лестницы {}, мин. высота стены {:.2} м",
        if p.walls { "да" } else { "нет" },
        if p.fences { "да" } else { "нет" },
        if p.stairs { "да" } else { "нет" },
        p.min_wall_height_m,
    );
    state.report(msg.clone());
    msg
}
