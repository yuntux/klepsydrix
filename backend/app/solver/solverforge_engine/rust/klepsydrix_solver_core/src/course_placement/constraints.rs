//! Contraintes `solverforge` miroir de `timefold_engine/constraints.py`
//! (plan_migration_multi_solver.md §2.2) — portées une à une, vérifiées par paramétrisation des
//! tests Python existants (`test_solver.py`), jamais par un nouveau test Rust écrit pour
//! reproduire un scénario Python.
//!
//! Les 4 fonctions ci-dessous sont les premières portées : elles sont pures (aucune dépendance au
//! domaine, aucun accès DB) — voir le "cas particulier" du §2.2 point 2 — et servent à valider le
//! pipeline complet (Rust -> PyO3 -> callable Python) de bout en bout avant d'attaquer les
//! contraintes réelles, qui ont elles besoin des structures de `domain.rs` (encore vide).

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
