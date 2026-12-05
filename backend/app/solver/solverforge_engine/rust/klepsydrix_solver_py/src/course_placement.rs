//! `#[pyfunction]` appelées par `solverforge_engine/course_placement_adapter.py` (futur) et, pour
//! l'instant, directement par les tests paramétrés de `test_solver.py` (plan_migration_multi_solver.md
//! §2.2 point 2, "cas particulier" des fonctions pures sans DB) — zéro logique ici, relais direct
//! vers `klepsydrix_solver_core::course_placement`.

use std::collections::HashMap;

use pyo3::prelude::*;

use klepsydrix_solver_core::course_placement::{Course, Preference, Schedule, Timeslot};
use solverforge::analyze;

/// Score un `Schedule` (toutes les contraintes réelles portées à date, voir
/// `klepsydrix_solver_core::course_placement::define_constraints`) à partir de tuples scalaires
/// `Timeslot`/`Course` — PAS encore le vrai `build_problem` (celui-ci viendra une fois
/// `course_placement_common.gather_course_placement_data` câblé sur ce crate, §2.1.b). Appelée
/// pour l'instant directement par les tests différentiels de `test_solver.py` (plan_migration_
/// multi_solver.md §2.2 point 2/3), qui comparent chaque contrainte au score Timefold équivalent
/// (`calculate_course_heatmap`/`explain_timetable_score`).
///
/// Retourne `(hard_total, soft_total, par_contrainte)`, `par_contrainte` étant un dict Python
/// `{nom_contrainte: (hard, soft, nombre_de_matches)}` — même structure que les `reasons`/
/// `matches` déjà exposés côté Python (`calculate_course_heatmap`/`explain_timetable_score`), pour
/// qu'un test puisse aller chercher directement la contrainte qu'il vérifie sans que les autres
/// contraintes actives n'interfèrent dans l'assertion.
///
/// `timeslots`/`courses` restent des tuples explicites (pas de struct nommée exposée à PyO3) : un
/// `Timeslot` est maintenant partagé entre plusieurs cours (comme le vrai domaine), donc
/// `Course.timeslot_idx` référence un INDEX dans `timeslots` (pas de `Timeslot` recréé par cours
/// comme l'ancienne version de cette fonction, `score_teacher_conflict`).
#[pyfunction]
#[pyo3(signature = (timeslots, courses, preferences=Vec::new()))]
fn score_course_placement(
    timeslots: Vec<(usize, i64, i64, i64, Option<i64>, Option<i64>)>,
    courses: Vec<(usize, Option<usize>, i64, i64, String, Vec<usize>, Vec<usize>, Vec<usize>, Vec<usize>, bool, Option<usize>)>,
    preferences: Vec<(usize, String, usize, usize, String, String, i64)>,
) -> (i64, i64, HashMap<String, (i64, i64, usize)>) {
    let timeslots = timeslots
        .into_iter()
        .map(|(index, day_of_week, minutes_from_midnight, absolute_end_of_day, morning_break_minutes, afternoon_break_minutes)| Timeslot {
            index,
            day_of_week,
            minutes_from_midnight,
            absolute_end_of_day,
            morning_break_minutes,
            afternoon_break_minutes,
        })
        .collect();
    let preferences = preferences
        .into_iter()
        .map(|(id, resource_type, resource_id, timeslot_idx, preference_level, week_type, period_mask)| Preference {
            id,
            resource_type,
            resource_id,
            timeslot_idx,
            preference_level,
            week_type,
            period_mask,
        })
        .collect();
    let courses = courses
        .into_iter()
        .map(|(id, parent_id, duration_minutes, period_mask, week_type, teacher_ids, non_teaching_staff_ids, division_ids, leaf_classroom_ids, forbid_break_overlap, timeslot_idx)| Course {
            id,
            parent_id,
            duration_minutes,
            period_mask,
            week_type,
            teacher_ids,
            non_teaching_staff_ids,
            division_ids,
            leaf_classroom_ids,
            forbid_break_overlap,
            timeslot_idx,
        })
        .collect();
    let schedule = Schedule { timeslots, preferences, courses, score: None };
    let analysis = analyze(&schedule);
    let breakdown = analysis
        .constraints
        .into_iter()
        .map(|c| (c.name, (c.score.hard(), c.score.soft(), c.match_count)))
        .collect();
    (analysis.score.hard(), analysis.score.soft(), breakdown)
}

#[pyfunction]
fn weeks_overlap(w1: &str, w2: &str) -> bool {
    klepsydrix_solver_core::course_placement::weeks_overlap(w1, w2)
}

#[pyfunction]
fn periods_overlap(mask_a: i64, mask_b: i64) -> bool {
    klepsydrix_solver_core::course_placement::periods_overlap(mask_a, mask_b)
}

#[pyfunction]
#[pyo3(signature = (c1_id, c1_parent_id, c2_id, c2_parent_id))]
fn hierarchy_overlap(c1_id: i64, c1_parent_id: Option<i64>, c2_id: i64, c2_parent_id: Option<i64>) -> bool {
    klepsydrix_solver_core::course_placement::hierarchy_overlap(c1_id, c1_parent_id, c2_id, c2_parent_id)
}

#[pyfunction]
#[pyo3(signature = (c1_start, c1_duration, c2_start, c2_duration))]
fn courses_overlap_in_time(c1_start: Option<i64>, c1_duration: i64, c2_start: Option<i64>, c2_duration: i64) -> bool {
    klepsydrix_solver_core::course_placement::courses_overlap_in_time(c1_start, c1_duration, c2_start, c2_duration)
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(weeks_overlap, m)?)?;
    m.add_function(wrap_pyfunction!(periods_overlap, m)?)?;
    m.add_function(wrap_pyfunction!(hierarchy_overlap, m)?)?;
    m.add_function(wrap_pyfunction!(courses_overlap_in_time, m)?)?;
    m.add_function(wrap_pyfunction!(score_course_placement, m)?)?;
    Ok(())
}
