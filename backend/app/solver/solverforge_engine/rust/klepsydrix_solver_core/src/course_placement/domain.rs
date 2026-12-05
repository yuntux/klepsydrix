//! Structures de domaine miroir de `timefold_engine/constraints.py`
//! (plan_migration_multi_solver.md §2.2) — portées une à une, dans l'ordre où leurs contraintes
//! sont portées, en utilisant les macros du vrai crate `solverforge` (pas des structs maison —
//! voir §0 "Correction majeure").
//!
//! **Portage délibérément incomplet pour l'instant** : seuls les champs nécessaires à la première
//! contrainte réelle portée (`teacher_conflict`, voir constraints.rs) existent.
//!
//! `Timeslot` est un `#[problem_fact]` séparé, référencé par `Course::timeslot_idx` (planning
//! variable dont la plage de valeurs est `Schedule::timeslots`, voir `#[planning_variable]`
//! ci-dessous) — comme la vraie `PlanningCourse.timeslot: PlanningTimeslot` côté Python
//! (`timefold_engine/constraints.py`), contrairement à une version antérieure de ce fichier qui
//! gardait `day_of_week`/`minutes_from_midnight` en champs plats directement sur `Course` (une
//! simplification délibérée, levée dans cet incrément). `Timeslot.index` doit rester égal à la
//! position de l'élément dans `Schedule::timeslots` : c'est ce que `value_range_provider` expose
//! comme plage de valeurs pour `timeslot_idx`, et c'est la clé utilisée par les contraintes pour
//! résoudre l'index en faits réels (`joiner::equal_bi`/`equal_on`, voir constraints.rs et
//! `tests/planning_id_constraint_analysis/roster.rs` du crate `solverforge`, motif "Keyed cross
//! join of an entity source with a fact source").
//!
//! Seuls `day_of_week`/`minutes_from_midnight` sont portés sur `Timeslot` pour l'instant (champs
//! nécessaires à `teacher_conflict`) — la vraie `PlanningTimeslot` Python a aussi
//! `absolute_end_of_day`/`noon_boundary_minutes`/`morning_break_minutes`/`afternoon_break_minutes`,
//! à ajouter au fil des prochaines contraintes qui en ont besoin (même discipline qu'ailleurs dans
//! ce portage : pas de champ ajouté avant sa première contrainte consommatrice).

use solverforge::prelude::*;

use crate::course_placement::constraints::define_constraints;

#[problem_fact]
pub struct Timeslot {
    #[planning_id]
    pub index: usize,
    pub day_of_week: i64,
    pub minutes_from_midnight: i64,
}

#[planning_entity]
pub struct Course {
    #[planning_id]
    pub id: usize,
    pub parent_id: Option<usize>,
    pub duration_minutes: i64,
    pub period_mask: i64,
    pub week_type: String,
    pub teacher_ids: Vec<usize>,

    #[planning_variable(value_range_provider = "timeslots", allows_unassigned = true)]
    pub timeslot_idx: Option<usize>,
}

// Ni `solver_toml` ni `config` : les deux sont optionnels (voir
// `golden_solution_expansion_without_solver_toml_starts_from_defaults` dans le crate
// `solverforge-macros`, qui confirme que `SolverConfig::default()` est utilisé en leur absence) et
// aucun n'est consommé aujourd'hui — seul `solverforge::analyze()` est appelé pour l'instant (pur
// calcul de score, zéro notion de terminaison). Un `solver.toml` à `seconds_spent_limit` figé en
// dur a été ajouté puis retiré ici : erroné, car le budget de résolution n'est PAS une constante
// de compilation côté Klepsydrix — il est transmis dynamiquement à chaque appel via
// `engine_protocol.TerminationPolicy` (voir `run_solve(problem, policy, ...)`). Quand §2.1.b
// câblera le vrai `run_solve` sur `SolverManager`, la traduction `TerminationPolicy` ->
// `SolverConfig` devra passer par l'attribut `config = "fn_name"` (fonction `fn(&Schedule,
// SolverConfig) -> SolverConfig`, voir `tests/readme_examples/nurses/schedule.rs` du crate
// `solverforge`), pas par un fichier TOML statique.
#[planning_solution(constraints = "define_constraints")]
pub struct Schedule {
    #[problem_fact_collection]
    pub timeslots: Vec<Timeslot>,

    #[planning_entity_collection]
    pub courses: Vec<Course>,

    #[planning_score]
    pub score: Option<HardSoftScore>,
}
