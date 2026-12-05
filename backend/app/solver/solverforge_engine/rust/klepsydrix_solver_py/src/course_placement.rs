//! `#[pyfunction]` appelées par `solverforge_engine/course_placement_adapter.py` (futur) et, pour
//! l'instant, directement par les tests paramétrés de `test_solver.py` (plan_migration_multi_solver.md
//! §2.2 point 2, "cas particulier" des fonctions pures sans DB) — zéro logique ici, relais direct
//! vers `klepsydrix_solver_core::course_placement`.

use pyo3::prelude::*;

use klepsydrix_solver_core::course_placement::{Course, Schedule, Timeslot};
use solverforge::analyze;

/// Score un `Schedule` minimal (une seule contrainte réelle portée pour l'instant, voir
/// `klepsydrix_solver_core::course_placement::teacher_conflict`) à partir d'une liste de cours
/// décrits par tuples scalaires — PAS encore le vrai `build_problem` (celui-ci viendra une fois
/// `course_placement_common.gather_course_placement_data` câblé sur ce crate, §2.1.b). Appelée
/// pour l'instant directement par un test paramétré de `test_solver.py`, à la même manière que
/// les 5 fonctions pures ci-dessous (§2.2 point 2/3).
///
/// `day_of_week`/`minutes_from_midnight` restent le format d'entrée côté Python (un `Timeslot`
/// scalaire par cours, par simplicité d'appel depuis le test) : chaque cours ayant les deux
/// renseignés obtient ici son propre `Timeslot` (un seul cours par créneau — suffisant pour cette
/// fonction de vérification ad hoc) ; un cours sans créneau (`None`) reste `timeslot_idx: None`,
/// donc non placé, comme côté Python.
#[pyfunction]
fn score_teacher_conflict(
    courses: Vec<(usize, Option<usize>, i64, i64, String, Vec<usize>, Option<i64>, Option<i64>)>,
) -> (i64, i64) {
    let mut timeslots = Vec::new();
    let courses = courses
        .into_iter()
        .map(|(id, parent_id, duration_minutes, period_mask, week_type, teacher_ids, day_of_week, minutes_from_midnight)| {
            let timeslot_idx = match (day_of_week, minutes_from_midnight) {
                (Some(day_of_week), Some(minutes_from_midnight)) => {
                    let index = timeslots.len();
                    timeslots.push(Timeslot { index, day_of_week, minutes_from_midnight });
                    Some(index)
                }
                _ => None,
            };
            Course {
                id,
                parent_id,
                duration_minutes,
                period_mask,
                week_type,
                teacher_ids,
                timeslot_idx,
            }
        })
        .collect();
    let schedule = Schedule { timeslots, courses, score: None };
    let analysis = analyze(&schedule);
    (analysis.score.hard(), analysis.score.soft())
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
    m.add_function(wrap_pyfunction!(score_teacher_conflict, m)?)?;
    Ok(())
}
