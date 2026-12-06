//! `#[pyfunction]` appelées par `solverforge_engine/classroom_assignment_adapter.py` (futur) et,
//! pour l'instant, directement par les tests paramétrés de `test_solver.py` — voir
//! `course_placement.rs` pour le détail de la démarche (`score_classroom_assignment` ci-dessous en
//! est la copie structurelle, struct `PyXxx` + `impl From<PyXxx> for Xxx` par fait/entité, pour les
//! mêmes raisons : pas de limite d'arité, lisible au fil des contraintes futures).

use std::collections::HashMap;

use pyo3::prelude::*;

use klepsydrix_solver_core::classroom_assignment::{
    Classroom, FixedRoomBooking, Preference, RoomAssignment, RoomOptimizationSettings, Schedule,
};
use solverforge::analyze;

#[derive(FromPyObject)]
struct PyClassroom {
    id: usize,
    capacity: Option<i64>,
}

impl From<PyClassroom> for Classroom {
    fn from(c: PyClassroom) -> Self {
        Classroom { id: c.id, capacity: c.capacity }
    }
}

#[derive(FromPyObject)]
struct PyFixedRoomBooking {
    id: usize,
    classroom_idx: usize,
    day_of_week: i64,
    minutes_from_midnight: i64,
    duration_minutes: i64,
    week_type: String,
    period_mask: i64,
    teacher_ids: Vec<usize>,
    division_ids: Vec<usize>,
}

impl From<PyFixedRoomBooking> for FixedRoomBooking {
    fn from(b: PyFixedRoomBooking) -> Self {
        FixedRoomBooking {
            id: b.id,
            classroom_idx: b.classroom_idx,
            day_of_week: b.day_of_week,
            minutes_from_midnight: b.minutes_from_midnight,
            duration_minutes: b.duration_minutes,
            week_type: b.week_type,
            period_mask: b.period_mask,
            teacher_ids: b.teacher_ids,
            division_ids: b.division_ids,
        }
    }
}

/// Miroir PyO3 de `klepsydrix_solver_core::classroom_assignment::RoomOptimizationSettings`.
#[derive(FromPyObject)]
struct PyRoomOptimizationSettings {
    id: usize,
    optimize_target: String,
}

impl From<PyRoomOptimizationSettings> for RoomOptimizationSettings {
    fn from(s: PyRoomOptimizationSettings) -> Self {
        RoomOptimizationSettings { id: s.id, optimize_target: s.optimize_target }
    }
}

/// Miroir PyO3 de `klepsydrix_solver_core::classroom_assignment::Preference` — PAS la même struct
/// Rust que `course_placement::Preference` (voir le commentaire de `domain.rs` sur la duplication),
/// mais un `PyPreference` structurellement identique à celui de `course_placement.rs` : `resource_id`
/// est ici dans l'espace d'index `Schedule::classrooms()`, pas l'id BDD réel (voir `domain.rs`).
#[derive(FromPyObject)]
struct PyPreference {
    id: usize,
    resource_type: String,
    resource_id: i64,
    timeslot_idx: usize,
    preference_level: String,
    week_type: String,
    period_mask: i64,
}

impl From<PyPreference> for Preference {
    fn from(p: PyPreference) -> Self {
        Preference {
            id: p.id,
            resource_type: p.resource_type,
            resource_id: p.resource_id,
            timeslot_idx: p.timeslot_idx,
            preference_level: p.preference_level,
            week_type: p.week_type,
            period_mask: p.period_mask,
        }
    }
}

#[derive(FromPyObject)]
struct PyRoomAssignment {
    id: usize,
    day_of_week: i64,
    minutes_from_midnight: i64,
    duration_minutes: i64,
    week_type: String,
    period_mask: i64,
    timeslot_idx: usize,
    teacher_preferred_classroom_ids: Vec<usize>,
    division_preferred_classroom_ids: Vec<usize>,
    effective_headcount: Option<i64>,
    teacher_ids: Vec<usize>,
    division_ids: Vec<usize>,
    candidate_classroom_idxs: Vec<usize>,
    classroom_idx: Option<usize>,
}

impl From<PyRoomAssignment> for RoomAssignment {
    fn from(a: PyRoomAssignment) -> Self {
        RoomAssignment {
            id: a.id,
            day_of_week: a.day_of_week,
            minutes_from_midnight: a.minutes_from_midnight,
            duration_minutes: a.duration_minutes,
            week_type: a.week_type,
            period_mask: a.period_mask,
            timeslot_idx: a.timeslot_idx,
            teacher_preferred_classroom_ids: a.teacher_preferred_classroom_ids,
            division_preferred_classroom_ids: a.division_preferred_classroom_ids,
            effective_headcount: a.effective_headcount,
            teacher_ids: a.teacher_ids,
            division_ids: a.division_ids,
            candidate_classroom_idxs: a.candidate_classroom_idxs,
            classroom_idx: a.classroom_idx,
        }
    }
}

/// Score un `Schedule` CLASSROOM_ASSIGNMENT (les 13 contraintes réelles, voir
/// `klepsydrix_solver_core::classroom_assignment::define_room_constraints`) — même démarche que
/// `score_course_placement` (`course_placement.rs`), même format de retour
/// `(hard_total, soft_total, par_contrainte)`. `optimization_settings` : défaut vide comme les
/// autres listes (PAS la défense "toujours exactement une instance" du docstring Python de
/// `PlanningRoomOptimizationSettings` — c'est une contrainte du futur `build_problem` réel, §2.1.b,
/// pas de cet oracle de test) : une liste vide fait simplement disparaître toute ligne de la
/// jointure à clé constante (`domain.rs`), donc les 9 contraintes du premier lot (aucune n'en
/// dépend) restent inchangées pour les tests déjà écrits qui n'en passent pas.
#[pyfunction]
#[pyo3(signature = (assignments, classrooms=Vec::new(), fixed_bookings=Vec::new(), preferences=Vec::new(), optimization_settings=Vec::new()))]
fn score_classroom_assignment(
    assignments: Vec<PyRoomAssignment>,
    classrooms: Vec<PyClassroom>,
    fixed_bookings: Vec<PyFixedRoomBooking>,
    preferences: Vec<PyPreference>,
    optimization_settings: Vec<PyRoomOptimizationSettings>,
) -> (i64, i64, HashMap<String, (i64, i64, usize)>) {
    let classrooms = classrooms.into_iter().map(Classroom::from).collect();
    let fixed_bookings = fixed_bookings.into_iter().map(FixedRoomBooking::from).collect();
    let preferences = preferences.into_iter().map(Preference::from).collect();
    let optimization_settings = optimization_settings.into_iter().map(RoomOptimizationSettings::from).collect();
    let assignments = assignments.into_iter().map(RoomAssignment::from).collect();
    let schedule = Schedule {
        classrooms, fixed_bookings, preferences, optimization_settings, assignments,
        score: None,
    };
    let analysis = analyze(&schedule);
    let mut breakdown: HashMap<String, (i64, i64, usize)> = HashMap::new();
    for c in analysis.constraints {
        let entry = breakdown.entry(c.name).or_insert((0, 0, 0));
        entry.0 += c.score.hard();
        entry.1 += c.score.soft();
        entry.2 += c.match_count;
    }
    (analysis.score.hard(), analysis.score.soft(), breakdown)
}

#[pyfunction]
#[allow(clippy::too_many_arguments)]
fn rooms_overlap(
    day1: i64, week1: &str, period1: i64, start1: i64, dur1: i64,
    day2: i64, week2: &str, period2: i64, start2: i64, dur2: i64,
) -> bool {
    klepsydrix_solver_core::classroom_assignment::rooms_overlap(
        day1, week1, period1, start1, dur1, day2, week2, period2, start2, dur2,
    )
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(rooms_overlap, m)?)?;
    m.add_function(wrap_pyfunction!(score_classroom_assignment, m)?)?;
    Ok(())
}
