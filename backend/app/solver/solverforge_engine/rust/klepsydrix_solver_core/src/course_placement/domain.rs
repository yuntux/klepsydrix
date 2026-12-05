//! Structures de domaine miroir de `timefold_engine/constraints.py`
//! (plan_migration_multi_solver.md §2.2) — portées une à une, dans l'ordre où leurs contraintes
//! sont portées, en utilisant les macros du vrai crate `solverforge` (pas des structs maison —
//! voir §0 "Correction majeure").
//!
//! **Portage délibérément incomplet pour l'instant** : seuls les champs nécessaires à la première
//! contrainte réelle portée (`teacher_conflict`, voir constraints.rs) existent.
//!
//! **Simplification délibérée, à lever dans un prochain incrément** : `day_of_week`/
//! `minutes_from_midnight` sont des champs PLATS sur `Course` (comme déjà résolus), pas encore
//! dérivés d'un `PlanningTimeslot` séparé référencé par index — contrairement à la vraie
//! `PlanningCourse` Python, dont le `timeslot` est une entité séparée (voir
//! `timefold_engine/constraints.py`). Résoudre `timeslot_idx` vers un `Timeslot` séparé (plan
//! salles réel) demande un deuxième join (`Schedule::timeslots()` via un joiner indexé — voir
//! `doc/quick_start`/`night_shift.rs` du crate `solverforge` pour le motif "résoudre un index puis
//! self-joindre") : du vrai travail, pas fait ici pour garder ce premier incrément borné à la
//! validation du DSL de contraintes lui-même. `timeslot_idx` existe déjà (pour que `Course` soit
//! une entité de planification valide) mais n'est pas encore exploité par `teacher_conflict`.

use solverforge::prelude::*;

use crate::course_placement::constraints::define_constraints;

#[planning_entity]
pub struct Course {
    #[planning_id]
    pub id: usize,
    pub parent_id: Option<usize>,
    pub duration_minutes: i64,
    pub period_mask: i64,
    pub week_type: String,
    pub teacher_ids: Vec<usize>,
    pub day_of_week: Option<i64>,
    pub minutes_from_midnight: Option<i64>,

    // Pas encore exploitée par teacher_conflict (voir docstring de module) — présente uniquement
    // pour que Course soit une entité de planification valide (au moins une variable de décision).
    // `course_count` : nombre de cours du problème, utilisé comme borne de la plage de valeurs —
    // une valeur triviale (toujours 0) suffit pour ce premier incrément, aucun cours n'étant encore
    // réellement déplacé par une résolution.
    #[planning_variable(countable_range = "0..1", allows_unassigned = true)]
    pub timeslot_idx: Option<usize>,
}

#[planning_solution(constraints = "define_constraints", solver_toml = "solver.toml")]
pub struct Schedule {
    #[planning_entity_collection]
    pub courses: Vec<Course>,

    #[planning_score]
    pub score: Option<HardSoftScore>,
}
