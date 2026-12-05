//! Contraintes `solverforge` miroir de `timefold_engine/constraints.py`
//! (plan_migration_multi_solver.md §2.2) — portées une à une, vérifiées par paramétrisation des
//! tests Python existants (`test_solver.py`), jamais par un nouveau test Rust écrit pour
//! reproduire un scénario Python.
//!
//! Les 4 fonctions pures ci-dessous (zéro dépendance au domaine, zéro accès DB — voir le "cas
//! particulier" du §2.2 point 2) ont été portées en premier pour valider le pipeline Rust -> PyO3
//! -> callable Python de bout en bout. `teacher_conflict`, plus bas, est la première contrainte
//! RÉELLE portée (voir `domain.rs`), écrite avec le DSL `ConstraintFactory` du vrai crate
//! `solverforge` (voir §0 "Correction majeure" — ce n'est plus un DSL maison).

/// Miroir exact de `constraints.py::weeks_overlap`.
pub fn weeks_overlap(w1: &str, w2: &str) -> bool {
    if w1 == "W" || w2 == "W" {
        return true;
    }
    w1 == w2
}

/// Miroir exact de `constraints.py::periods_overlap`.
pub fn periods_overlap(mask_a: i64, mask_b: i64) -> bool {
    if mask_a == 0 || mask_b == 0 {
        return true;
    }
    (mask_a & mask_b) != 0
}

/// Miroir de `constraints.py::hierarchy_overlap` — signature à arguments scalaires (`id`/
/// `parent_id` de chaque cours) plutôt qu'à objets `PlanningCourse` complets : `domain.rs` est
/// encore vide à ce stade du portage (voir le "cas particulier" du §2.2 point 2).
pub fn hierarchy_overlap(c1_id: i64, c1_parent_id: Option<i64>, c2_id: i64, c2_parent_id: Option<i64>) -> bool {
    if let Some(p1) = c1_parent_id {
        if p1 == c2_id {
            return false;
        }
    }
    if let Some(p2) = c2_parent_id {
        if p2 == c1_id {
            return false;
        }
    }
    if let (Some(p1), Some(p2)) = (c1_parent_id, c2_parent_id) {
        if p1 == p2 {
            return false;
        }
    }
    true
}

/// Miroir de `constraints.py::_courses_overlap_in_time` — `c1_start`/`c2_start` correspondent à
/// `course.timeslot.minutes_from_midnight` (`None` si le cours n'a pas de créneau), même
/// signature scalaire que `hierarchy_overlap` ci-dessus.
pub fn courses_overlap_in_time(c1_start: Option<i64>, c1_duration: i64, c2_start: Option<i64>, c2_duration: i64) -> bool {
    let (Some(start1), Some(start2)) = (c1_start, c2_start) else {
        return false;
    };
    let end1 = start1 + c1_duration;
    let end2 = start2 + c2_duration;
    start1 < end2 && start2 < end1
}

/// Miroir exact de `constraints.py::_check_teacher_overlap`.
fn check_teacher_overlap(c1_teacher_ids: &[usize], c2_teacher_ids: &[usize]) -> bool {
    c1_teacher_ids.iter().any(|t1| c2_teacher_ids.contains(t1))
}

use solverforge::prelude::*;
use solverforge::stream::joiner::equal_on;
use solverforge::stream::relational::{operator::Pair, Leaf};

use crate::course_placement::domain::{Course, Schedule, Timeslot};

/// Miroir de `constraints.py::teacher_conflict` : auto-jointure de paire unique sur `Course`
/// (`left.id < right.id`, voir `doc/quick_start/schedule.rs::two_shifts_a_day` du crate
/// `solverforge`), PUIS résolution de `timeslot_idx` en `Timeslot` réel pour chaque côté (deux
/// jointures `equal_on` contre `Schedule::timeslots()`, motif "Keyed cross join of an entity
/// source with a fact source" de `tests/planning_id_constraint_analysis/roster.rs` du crate
/// `solverforge` — la jointure clé doit se faire ici via `equal_on`/une fonction de clé sur toute
/// la "row" accumulée, car au-delà du tout premier `.join()` une closure de prédicat brute à
/// arité aplatie n'est plus supportée : seule la famille `equal`/`filtering` "_on", qui prend la
/// row entière à gauche et l'entité neuve à droite, l'est). Un cours non placé (`timeslot_idx ==
/// None`) ne matche aucun `Timeslot` à ces étapes et sort donc naturellement du flux — pas besoin
/// de filtre explicite, comme côté Python où `_courses_overlap_in_time` renvoie `False` dès qu'un
/// des deux `timeslot` est `None`.
///
/// Mêmes 6 filtres que la version Python ensuite, dans le même ordre : jour, semaine, période,
/// hiérarchie, chevauchement horaire réel, puis partage de professeur. Toujours une jointure par
/// closure brute pour l'auto-jointure initiale (pas encore de joiner indexé comme le `Joiners.
/// equal` Python sur le jour) : cette première contrainte réelle valide la CORRECTION du portage,
/// pas encore sa performance — à revoir une fois plusieurs contraintes portées (voir §2.2 point 3,
/// test différentiel bout-en-bout).
pub fn teacher_conflict() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::courses())
        .join((
            ConstraintFactory::<Schedule, HardSoftScore>::new().for_each(Schedule::courses()),
            |left: &Course, right: &Course| left.id < right.id,
        ))
        .join((
            Schedule::timeslots(),
            equal_on(
                |row: &Pair<Leaf<'_, Course>, Leaf<'_, Course>>| row.left.entity.timeslot_idx,
                |ts: &Leaf<'_, Timeslot>| Some(ts.entity.index),
            ),
        ))
        .join((
            Schedule::timeslots(),
            equal_on(
                |row: &Pair<Pair<Leaf<'_, Course>, Leaf<'_, Course>>, Leaf<'_, Timeslot>>| {
                    row.left.right.entity.timeslot_idx
                },
                |ts: &Leaf<'_, Timeslot>| Some(ts.entity.index),
            ),
        ))
        .filter(|left: &Course, right: &Course, left_ts: &Timeslot, right_ts: &Timeslot| {
            left_ts.day_of_week == right_ts.day_of_week
                && weeks_overlap(&left.week_type, &right.week_type)
                && periods_overlap(left.period_mask, right.period_mask)
                && hierarchy_overlap(
                    left.id as i64, left.parent_id.map(|p| p as i64),
                    right.id as i64, right.parent_id.map(|p| p as i64),
                )
                && courses_overlap_in_time(
                    Some(left_ts.minutes_from_midnight), left.duration_minutes,
                    Some(right_ts.minutes_from_midnight), right.duration_minutes,
                )
                && check_teacher_overlap(&left.teacher_ids, &right.teacher_ids)
        })
        .penalize(HardSoftScore::of_hard(1000))
        .named("Teacher conflict")
}

#[solverforge_constraints]
pub fn define_constraints() -> impl ConstraintSet<Schedule, HardSoftScore> {
    (teacher_conflict(),)
}
