//! Structures de domaine miroir de `timefold_engine/room_constraints.py`
//! (`PlanningRoomAssignment`, `PlanningFixedRoomBooking`, `PlanningRoomTimetable`, ...) — portées
//! une à une une fois COURSE_PLACEMENT intégralement validé en Rust (plan_migration_multi_solver.md
//! §2.2 point 5).
//!
//! **Portage délibérément incomplet pour l'instant** : seuls les champs nécessaires aux 9
//! premières contraintes portées (constraints.rs) existent — `PlanningRoomOptimizationSettings`
//! et les champs `course_id`/`teacher_ids`/`division_ids` de `PlanningRoomAssignment`, nécessaires
//! seulement à la famille `teacher_room_continuity_*`/`division_room_continuity_*` (Phase 2, pas
//! encore portée), restent absents (même discipline que `course_placement/domain.rs`).
//!
//! `Preference` est dupliqué ici plutôt que réutilisé depuis `course_placement::domain::Preference`
//! (bien que Python importe littéralement la MÊME `PlanningPreference` dans les deux fichiers,
//! `constraints.py`/`room_constraints.py`) : `solverforge::planning_model!` prend un `root` en
//! CHEMIN DE FICHIERS (`root = "src/classroom_assignment"`, voir mod.rs) — tout indique une
//! macro qui scanne les fichiers sous ce répertoire, pas le graphe de modules Rust ; un type
//! `#[problem_fact]` défini sous `src/course_placement/` n'a aucune raison d'être visible à son
//! analyse. Dupliquer évite de découvrir cette limite (réelle ou non) au prix d'un cycle de build
//! complet — `timeslot_idx` ici est un simple entier de corrélation (voir plus bas), aucune entité
//! `Timeslot` n'est nécessaire dans CE domaine (contrairement à COURSE_PLACEMENT), donc la
//! duplication reste minime.
//!
//! `RoomAssignment.classroom_idx` (miroir de `PlanningRoomAssignment.classroom` côté Python) est
//! un INDEX dans `Schedule::classrooms()` (même convention que `Course::timeslot_idx`/
//! `Timeslot::index` côté `course_placement` : `Classroom.id` doit rester égal à sa position dans
//! `Schedule::classrooms()`) — mais ici la plage de valeurs légales (`candidate_classrooms` côté
//! Python) est PROPRE À CHAQUE ENTITÉ, pas une collection partagée au niveau `Schedule` : c'est un
//! champ `Vec<usize>` sur `RoomAssignment` lui-même (`candidate_classroom_idxs`), lu directement
//! par le `value_range_provider` quand sa valeur correspond au nom d'un AUTRE champ du MÊME struct
//! plutôt qu'à une méthode de `Schedule` — confirmé en lisant `solverforge-macros-0.32.0/src/
//! planning_entity/scalar_variable.rs` (`provider_is_entity_field`, génère un accesseur
//! `&entity.#provider_field` au lieu d'appeler `Schedule::candidate_classroom_idxs()`) et le propre
//! guide du crate (`docs/modeling.md`, section "Scalar variables" : "Point it at a solution
//! collection for one shared domain, or at a `Vec<usize>` field on the entity for a per-entity
//! domain.").
//!
//! `FixedRoomBooking.classroom_idx` (renommé depuis `classroom_id` côté Python) est dans ce MÊME
//! espace d'index (`Schedule::classrooms()`), PAS l'identifiant BDD réel de la salle — même
//! raisonnement que `Preference::timeslot_idx` côté `course_placement` : le mapping id BDD ->
//! index reste un détail du futur `build_problem` réel (§2.1.b, pas encore écrit), et nommer le
//! champ `_idx` plutôt que `_id` rend cette convention visible au premier coup d'œil.

use solverforge::prelude::*;

use crate::classroom_assignment::constraints::define_room_constraints;

/// Miroir de la vraie `PlanningClassroom` côté Python (`timefold_engine/constraints.py`) — `id`
/// ici tient lieu d'INDEX dans `Schedule::classrooms()` (voir le commentaire de module ci-dessus),
/// pas l'identifiant BDD réel. `name` de l'original absent : non consommé par les contraintes déjà
/// portées (même discipline que `Teacher`/`Division` côté `course_placement`).
#[problem_fact]
pub struct Classroom {
    #[planning_id]
    pub id: usize,
    pub capacity: Option<i64>,
}

/// Miroir PARTIEL de la vraie `PlanningFixedRoomBooking` côté Python — `teacher_ids`/
/// `division_ids` de l'original absents (nécessaires seulement à `teacher_room_continuity_with_
/// fixed_booking`/`division_room_continuity_with_fixed_booking`, Phase 2 pas encore portée).
#[problem_fact]
pub struct FixedRoomBooking {
    // Synthétique, absent de l'original Python (comme `ClassPartLink.id` côté `course_placement`)
    // — `#[problem_fact]` exige un `#[planning_id]`.
    #[planning_id]
    pub id: usize,
    pub classroom_idx: usize,
    pub day_of_week: i64,
    pub minutes_from_midnight: i64,
    pub duration_minutes: i64,
    pub week_type: String,
    pub period_mask: i64,
}

/// Dupliqué de `course_placement::domain::Preference` (voir commentaire de module ci-dessus pour
/// la justification) — mêmes champs, `timeslot_idx` ici n'est qu'un entier de corrélation avec
/// `RoomAssignment::timeslot_idx` (aucune entité `Timeslot` dans ce domaine, contrairement à
/// `course_placement`).
///
/// **Divergence volontaire avec `course_placement::domain::Preference.resource_id`** : là-bas,
/// `resource_id` reste dans l'espace d'id BDD RÉEL (comparé directement à `Course.leaf_classroom_
/// ids`, qui ne sont PAS dans un espace d'index — `course_placement` n'a pas de `Classroom`
/// problem fact du tout). Ici, `RoomAssignment.classroom_idx`/`Classroom.id` vivent dans l'espace
/// d'INDEX `Schedule::classrooms()` (voir plus haut) — pour que `room_preference_*`
/// (constraints.rs) compare directement `p.resource_id == a.classroom_idx`, ce `resource_id` doit
/// donc être traduit dans ce MÊME espace d'index par le futur binding PyO3 (comme `FixedRoomBooking
/// ::classroom_idx` ci-dessus), pas laissé en id BDD réel comme côté `course_placement`.
#[problem_fact]
pub struct Preference {
    #[planning_id]
    pub id: usize,
    pub resource_type: String,
    pub resource_id: i64,
    pub timeslot_idx: usize,
    pub preference_level: String,
    pub week_type: String,
    pub period_mask: i64,
}

#[planning_entity]
pub struct RoomAssignment {
    #[planning_id]
    pub id: usize,
    pub day_of_week: i64,
    pub minutes_from_midnight: i64,
    pub duration_minutes: i64,
    pub week_type: String,
    pub period_mask: i64,
    // Entier de corrélation avec `Preference::timeslot_idx` (voir plus haut) — PAS un index dans
    // une collection `Schedule::timeslots()` (qui n'existe pas dans ce domaine).
    pub timeslot_idx: usize,
    pub teacher_preferred_classroom_ids: Vec<usize>,
    pub division_preferred_classroom_ids: Vec<usize>,
    pub effective_headcount: Option<i64>,

    // Plage de valeurs PROPRE À CETTE ENTITÉ (voir commentaire de module) — PAS
    // `Schedule::classrooms()` dans son intégralité.
    pub candidate_classroom_idxs: Vec<usize>,

    #[planning_variable(value_range_provider = "candidate_classroom_idxs", allows_unassigned = true)]
    pub classroom_idx: Option<usize>,
}

#[planning_solution(constraints = "define_room_constraints")]
pub struct Schedule {
    #[problem_fact_collection]
    pub classrooms: Vec<Classroom>,

    #[problem_fact_collection]
    pub fixed_bookings: Vec<FixedRoomBooking>,

    #[problem_fact_collection]
    pub preferences: Vec<Preference>,

    #[planning_entity_collection]
    pub assignments: Vec<RoomAssignment>,

    #[planning_score]
    pub score: Option<HardSoftScore>,
}
