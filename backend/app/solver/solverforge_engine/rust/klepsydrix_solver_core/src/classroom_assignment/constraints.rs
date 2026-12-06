//! Contraintes `solverforge` miroir de `timefold_engine/room_constraints.py`
//! (plan_migration_multi_solver.md §2.2) — portées une à une, vérifiées par paramétrisation des
//! tests Python existants (`test_solver.py`), même discipline que `course_placement/constraints.rs`.
//!
//! Premier lot : les 9 contraintes qui n'ont besoin ni de la famille `teacher_room_continuity_*`/
//! `division_room_continuity_*` ni de `PlanningRoomOptimizationSettings` (Phase 2, pas encore
//! portée — voir domain.rs).

use solverforge::prelude::*;
use solverforge::stream::joiner::equal_bi;

use crate::classroom_assignment::domain::{Classroom, FixedRoomBooking, Preference, RoomAssignment, Schedule};
use crate::course_placement::{periods_overlap, weeks_overlap};

fn end_minutes(start: i64, duration: i64) -> i64 {
    start + duration
}

fn not_overlapping(a_start: i64, a_dur: i64, b_start: i64, b_dur: i64) -> bool {
    a_start >= end_minutes(b_start, b_dur) || b_start >= end_minutes(a_start, a_dur)
}

/// Miroir exact de `room_constraints.py::_rooms_overlap` — les 5 conditions de chevauchement
/// (mêmes que `leaf_classroom_conflict` côté COURSE_PLACEMENT) : jour, semaine (`weeks_overlap`,
/// réutilisée depuis `course_placement` — même raisonnement de partage que côté Python, où
/// `room_constraints.py` importe cette fonction depuis `constraints.py`), période
/// (`periods_overlap`), puis chevauchement horaire réel.
#[allow(clippy::too_many_arguments)]
pub fn rooms_overlap(
    day1: i64, week1: &str, period1: i64, start1: i64, dur1: i64,
    day2: i64, week2: &str, period2: i64, start2: i64, dur2: i64,
) -> bool {
    if day1 != day2 {
        return false;
    }
    if !weeks_overlap(week1, week2) {
        return false;
    }
    if !periods_overlap(period1, period2) {
        return false;
    }
    !not_overlapping(start1, dur1, start2, dur2)
}

/// Miroir de `room_constraints.py::_assignments_overlap` (inlinée — `rooms_overlap` prend déjà des
/// args scalaires, pas besoin d'un wrapper nommé séparé côté Rust).
fn assignments_overlap(a1: &RoomAssignment, a2: &RoomAssignment) -> bool {
    rooms_overlap(
        a1.day_of_week, &a1.week_type, a1.period_mask, a1.minutes_from_midnight, a1.duration_minutes,
        a2.day_of_week, &a2.week_type, a2.period_mask, a2.minutes_from_midnight, a2.duration_minutes,
    )
}

/// Miroir de `room_constraints.py::_assignment_overlaps_booking`.
fn assignment_overlaps_booking(a: &RoomAssignment, b: &FixedRoomBooking) -> bool {
    rooms_overlap(
        a.day_of_week, &a.week_type, a.period_mask, a.minutes_from_midnight, a.duration_minutes,
        b.day_of_week, &b.week_type, b.period_mask, b.minutes_from_midnight, b.duration_minutes,
    )
}

/// Miroir de `room_constraints.py::room_conflict_between_assignments` — PAS de `hierarchy_overlap`
/// ici (voir le docstring Python : deux enfants d'un même cours composé DOIVENT être traités en
/// conflit normal, c'est ce qui les force vers des salles distinctes), à la différence de
/// `leaf_classroom_conflict` côté COURSE_PLACEMENT. `for_each_unique_pair(..., Joiners.equal(...))`
/// côté Python (jointure ET dédoublonnage en une étape) devient ici le motif déjà établi côté
/// `leaf_classroom_conflict` (self-join dédoublonné par `id <`), suivi d'un filtre explicite sur
/// l'égalité de `classroom_idx` (équivalent à la clé d'égalité Python, sentinelle `-1` incluse :
/// ici `is_some() && ==` exclut directement la paire non-assignée/non-assignée que la sentinelle
/// Python excluait aussi via son filtre `a1.classroom is not None and a2.classroom is not None`).
pub fn room_conflict_between_assignments() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .join((
            ConstraintFactory::<Schedule, HardSoftScore>::new().for_each(Schedule::assignments()),
            |left: &RoomAssignment, right: &RoomAssignment| left.id < right.id,
        ))
        .filter(|a1: &RoomAssignment, a2: &RoomAssignment| {
            a1.classroom_idx.is_some() && a1.classroom_idx == a2.classroom_idx
        })
        .filter(assignments_overlap)
        .penalize(HardSoftScore::of_hard(1000))
        .named("Room conflict between assignments")
}

/// Miroir de `room_constraints.py::room_conflict_with_fixed_booking`.
pub fn room_conflict_with_fixed_booking() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_some())
        .join((
            Schedule::fixed_bookings(),
            equal_bi(
                |a: &RoomAssignment| a.classroom_idx,
                |b: &FixedRoomBooking| Some(b.classroom_idx),
            ),
        ))
        .filter(assignment_overlaps_booking)
        .penalize(HardSoftScore::of_hard(1000))
        .named("Room conflict with fixed booking")
}

/// Miroir de `room_constraints.py::room_capacity_hard` — jointure contre `Classroom` nécessaire
/// (contrairement aux deux contraintes précédentes) pour lire `capacity`, pas seulement comparer
/// des index.
pub fn room_capacity_hard() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_some() && a.effective_headcount.is_some())
        .join((
            Schedule::classrooms(),
            equal_bi(|a: &RoomAssignment| a.classroom_idx, |c: &Classroom| Some(c.id)),
        ))
        .filter(|a: &RoomAssignment, c: &Classroom| {
            c.capacity.is_some() && a.effective_headcount.unwrap() > c.capacity.unwrap()
        })
        .penalize(HardSoftScore::of_hard(1000))
        .named("Room capacity exceeded")
}

/// Miroir de `room_constraints.py::unassigned_room_assignment_penalty` — `for_each` suffit (PAS
/// `for_each_including_unassigned`, qui n'existe pas côté `solverforge` : `for_each` inclut déjà
/// les entités non assignées, confirmé par `penalize_unassigned_course` côté COURSE_PLACEMENT).
pub fn unassigned_room_assignment_penalty() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_none())
        .penalize(HardSoftScore::ONE_HARD)
        .named("Unassigned room assignment")
}

/// Miroir de `room_constraints.py::room_preference_hard` — jointure sur `timeslot_idx` (entier de
/// corrélation scalaire, PAS `Option`, voir domain.rs : `equal_bi` accepte directement des clés
/// `usize` brutes, pas seulement `Option<usize>` — voir sa doc, exemple `Employee.id`/
/// `Task.assigned_to`).
pub fn room_preference_hard() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_some())
        .join((
            Schedule::preferences(),
            equal_bi(|a: &RoomAssignment| a.timeslot_idx, |p: &Preference| p.timeslot_idx),
        ))
        .filter(|a: &RoomAssignment, p: &Preference| {
            p.resource_type == "Classroom"
                && p.preference_level == "Unsuited"
                && p.resource_id == a.classroom_idx.unwrap() as i64
                && weeks_overlap(&a.week_type, &p.week_type)
                && periods_overlap(a.period_mask, p.period_mask)
        })
        .penalize(HardSoftScore::of_hard(1000))
        .named("Room preference unsuited")
}

/// Miroir de `room_constraints.py::room_preference_soft_penalty` — copie structurelle exacte de
/// `room_preference_hard`, `preference_level` et poids seuls changés.
pub fn room_preference_soft_penalty() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_some())
        .join((
            Schedule::preferences(),
            equal_bi(|a: &RoomAssignment| a.timeslot_idx, |p: &Preference| p.timeslot_idx),
        ))
        .filter(|a: &RoomAssignment, p: &Preference| {
            p.resource_type == "Classroom"
                && p.preference_level == "Undesirable"
                && p.resource_id == a.classroom_idx.unwrap() as i64
                && weeks_overlap(&a.week_type, &p.week_type)
                && periods_overlap(a.period_mask, p.period_mask)
        })
        .penalize(HardSoftScore::of_soft(10))
        .named("Room preference undesirable")
}

/// Miroir de `room_constraints.py::room_preference_soft_reward` — copie structurelle exacte,
/// `preference_level` et `.reward()` au lieu de `.penalize()`.
pub fn room_preference_soft_reward() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_some())
        .join((
            Schedule::preferences(),
            equal_bi(|a: &RoomAssignment| a.timeslot_idx, |p: &Preference| p.timeslot_idx),
        ))
        .filter(|a: &RoomAssignment, p: &Preference| {
            p.resource_type == "Classroom"
                && p.preference_level == "Preferred"
                && p.resource_id == a.classroom_idx.unwrap() as i64
                && weeks_overlap(&a.week_type, &p.week_type)
                && periods_overlap(a.period_mask, p.period_mask)
        })
        .reward(HardSoftScore::of_soft(10))
        .named("Room preference preferred")
}

/// Miroir de `room_constraints.py::teacher_preferred_classroom_reward` — aucune jointure
/// nécessaire, `teacher_preferred_classroom_ids` est déjà porté par `RoomAssignment` lui-même
/// (précalculé côté `gather_*`/binding PyO3, comme l'original Python).
pub fn teacher_preferred_classroom_reward() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| {
            a.classroom_idx.is_some_and(|idx| a.teacher_preferred_classroom_ids.contains(&idx))
        })
        .reward(HardSoftScore::ONE_SOFT)
        .named("Teacher preferred classroom reward")
}

/// Miroir de `room_constraints.py::division_preferred_classroom_reward`.
pub fn division_preferred_classroom_reward() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| {
            a.classroom_idx.is_some_and(|idx| a.division_preferred_classroom_ids.contains(&idx))
        })
        .reward(HardSoftScore::ONE_SOFT)
        .named("Division preferred classroom reward")
}

/// Assemble les 9 contraintes de ce premier lot (voir le commentaire de module) — pas besoin de
/// tuple imbriqué (`(...)` à plat suffit, largement sous le plafond 32, voir
/// plan_migration_multi_solver.md pour la vérification de ce plafond).
pub fn define_room_constraints() -> impl ConstraintSet<Schedule, HardSoftScore> {
    (
        unassigned_room_assignment_penalty(),
        room_conflict_between_assignments(),
        room_conflict_with_fixed_booking(),
        room_capacity_hard(),
        room_preference_hard(),
        room_preference_soft_penalty(),
        room_preference_soft_reward(),
        teacher_preferred_classroom_reward(),
        division_preferred_classroom_reward(),
    )
}
