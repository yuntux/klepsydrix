//! Structures de domaine miroir de `timefold_engine/room_constraints.py`
//! (`PlanningRoomAssignment`, `PlanningFixedRoomBooking`, `PlanningRoomTimetable`, ...) — portées
//! une à une une fois COURSE_PLACEMENT intégralement validé en Rust (plan_migration_multi_solver.md
//! §2.2 point 5).
//!
//! **Portage délibérément incomplet pour l'instant** : seuls les champs nécessaires aux
//! contraintes déjà portées (constraints.rs) existent — `course_id` de `PlanningRoomAssignment`
//! (jamais consommé par aucune des 13 contraintes, write-back uniquement) reste absent, même
//! discipline que `course_placement/domain.rs`.
//!
//! `RoomOptimizationSettings` (Phase 2, famille `*_room_continuity_*`) est un fait GARANTI unique
//! dans `Schedule::optimization_settings()` (voir le docstring Python de `PlanningRoomOptimization
//! Settings` : une assertion défensive à la construction du problème empêche une liste vide). Pour
//! le lire depuis un flux déjà construit sur `RoomAssignment` (et au-delà), ce portage utilise une
//! jointure `equal_bi` à CLÉ CONSTANTE (`|_| ()`) — technique standard de "cross join via clé
//! constante" (l'équivalent SQL de `JOIN b ON 1=1`) : chaque ligne du côté gauche matche l'unique
//! fait côté droit, peu importe ses propres champs, SANS introduire de dépendance au jour/
//! professeur/division. Nécessaire parce que `.join(PlanningRoomOptimizationSettings)` côté Python
//! (Timefold, SANS `Joiners`) est un vrai produit cartésien inconditionnel — `solverforge` n'expose
//! cette forme QUE via un joiner explicite, jamais un "join sans condition" à l'état brut (vérifié :
//! `(UniConstraintStream, predicate)` existe bien pour un cross join explicite, mais son résultat
//! ne supporte PAS `.group_by()` ensuite — seul `BiUnaryPlan` issu d'un `equal`/`equal_bi` le
//! supporte, voir `cross_bi_stream/base.rs` — d'où le choix d'une clé constante plutôt que d'un
//! prédicat toujours vrai).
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
use solverforge::SolverConfig;

use crate::classroom_assignment::constraints::define_room_constraints;

/// Miroir de la vraie `PlanningClassroom` côté Python (`timefold_engine/constraints.py`) — `id`
/// ici tient lieu d'INDEX dans `Schedule::classrooms()` (voir le commentaire de module ci-dessus),
/// pas l'identifiant BDD réel. `name` de l'original absent : non consommé par les contraintes déjà
/// portées (même discipline que `Teacher`/`Division` côté `course_placement`).
#[derive(serde::Serialize, serde::Deserialize)]
#[problem_fact]
pub struct Classroom {
    #[planning_id]
    pub id: usize,
    pub capacity: Option<i64>,
}

/// Miroir de la vraie `PlanningFixedRoomBooking` côté Python.
#[derive(serde::Serialize, serde::Deserialize)]
#[problem_fact]
pub struct FixedRoomBooking {
    // Synthétique, absent de l'original Python (comme `ClassPartLink.id` côté `course_placement`)
    // — `#[problem_fact]` exige un `#[planning_id]`. Utilisé comme moitié de clé de groupe par
    // `teacher_room_continuity_with_fixed_booking`/`division_room_continuity_with_fixed_booking`
    // (constraints.rs) : l'original Python n'a pas besoin d'identité propre à une `PlanningFixedRoom
    // Booking` (jamais comparée par égalité), mais le groupement par PAIRE (a.id, b.id) de ce
    // portage en a besoin.
    #[planning_id]
    pub id: usize,
    pub classroom_idx: usize,
    pub day_of_week: i64,
    pub minutes_from_midnight: i64,
    pub duration_minutes: i64,
    pub week_type: String,
    pub period_mask: i64,
    pub teacher_ids: Vec<usize>,
    pub division_ids: Vec<usize>,
}

/// Miroir de la vraie `PlanningRoomOptimizationSettings` côté Python — voir le commentaire de
/// module ci-dessus pour la jointure "clé constante" utilisée pour l'atteindre depuis les flux
/// `RoomAssignment`. `id` synthétique, même raisonnement que `FixedRoomBooking.id`.
#[derive(serde::Serialize, serde::Deserialize)]
#[problem_fact]
pub struct RoomOptimizationSettings {
    #[planning_id]
    pub id: usize,
    pub optimize_target: String,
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
#[derive(serde::Serialize, serde::Deserialize)]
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

#[derive(serde::Serialize, serde::Deserialize)]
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
    // Nécessaires pour la famille `*_room_continuity_*` (constraints.rs) — absents des 9 premières
    // contraintes portées.
    pub teacher_ids: Vec<usize>,
    pub division_ids: Vec<usize>,

    // Plage de valeurs PROPRE À CETTE ENTITÉ (voir commentaire de module) — PAS
    // `Schedule::classrooms()` dans son intégralité.
    pub candidate_classroom_idxs: Vec<usize>,

    #[planning_variable(value_range_provider = "candidate_classroom_idxs", allows_unassigned = true)]
    pub classroom_idx: Option<usize>,
}

// §2.1.b (plan_migration_multi_solver.md) — même motif que `course_placement::domain::Schedule` :
// `config = "classroom_assignment_solver_config"` traduit dynamiquement `engine_protocol.
// TerminationPolicy` -> `SolverConfig` (PAS un `solver.toml` figé, voir son commentaire complet
// côté `course_placement`).
#[derive(serde::Serialize, serde::Deserialize)]
#[planning_solution(constraints = "define_room_constraints", config = "classroom_assignment_solver_config")]
pub struct Schedule {
    #[problem_fact_collection]
    pub classrooms: Vec<Classroom>,

    #[problem_fact_collection]
    pub fixed_bookings: Vec<FixedRoomBooking>,

    #[problem_fact_collection]
    pub preferences: Vec<Preference>,

    #[problem_fact_collection]
    pub optimization_settings: Vec<RoomOptimizationSettings>,

    #[planning_entity_collection]
    pub assignments: Vec<RoomAssignment>,

    // Les 3 champs de `engine_protocol.TerminationPolicy` (Python) — voir le commentaire complet
    // sur les champs homologues de `course_placement::domain::Schedule` (même rôle, même
    // justification, rien de spécifique à CLASSROOM_ASSIGNMENT ici).
    pub spent_limit_seconds: u64,
    pub best_score_feasible: bool,
    pub unimproved_spent_limit_seconds: Option<u64>,

    #[planning_score]
    pub score: Option<HardSoftScore>,
}

/// Voir `course_placement::domain::course_placement_solver_config` pour la justification
/// complète (`best_score_feasible` -> `i64::MIN` au niveau soft, pas un wildcard — identique ici).
///
/// `unimproved_spent_limit_seconds` (plan_migration_multi_solver.md §3.1, constat confirmé par
/// lecture de `solverforge-solver` : `lower_default_runtime` — `runtime/compiler/executor/runner/
/// lowering.rs` — pose TOUJOURS `phase_termination: None` sur la phase de recherche locale
/// implicite du profil "model-aware" (déclenché quand `config.phases` est vide) : le
/// `TerminationConfig` solveur-global que l'on pose ci-dessous via `config.termination` n'est
/// JAMAIS relu pour ce champ dans ce cas précis — confirmé aussi empiriquement (`unimproved_
/// spent_limit_seconds=1` n'avait AUCUN effet, budget complet toujours consommé). SEULE façon de
/// l'honorer : un `TerminationConfig` posé explicitement sur la phase (`LocalSearchConfig.
/// termination`), ce qui exige de sortir du profil "model-aware" implicite pour CETTE phase.
/// Risque mesuré SANS INCIDENT ici : CLASSROOM_ASSIGNMENT n'a qu'UNE seule variable scalaire
/// (`RoomAssignment::classroom_idx`), donc une construction explicite à une seule étape
/// (`ConstructionHeuristicConfig::default()`) reproduit fidèlement ce que ferait le profil par
/// défaut — aucune structuration par-variable à perdre. `course_placement_solver_config` applique
/// le même correctif pour COURSE_PLACEMENT (deux variables scalaires, donc deux étapes explicites
/// ciblées au lieu d'une) — voir son commentaire pour le détail de ce cas, plus délicat.
fn classroom_assignment_solver_config(solution: &Schedule, mut config: SolverConfig) -> SolverConfig {
    config.termination = Some(solverforge::config::TerminationConfig {
        seconds_spent_limit: Some(solution.spent_limit_seconds),
        best_score_limit: solution
            .best_score_feasible
            .then(|| format!("0hard/{}soft", i64::MIN)),
        ..Default::default()
    });
    if let Some(unimproved_seconds) = solution.unimproved_spent_limit_seconds {
        config.phases = vec![
            solverforge::config::PhaseConfig::ConstructionHeuristic(
                solverforge::config::ConstructionHeuristicConfig::default(),
            ),
            solverforge::config::PhaseConfig::LocalSearch(solverforge::config::LocalSearchConfig {
                termination: Some(solverforge::config::TerminationConfig {
                    unimproved_seconds_spent_limit: Some(unimproved_seconds),
                    ..Default::default()
                }),
                ..Default::default()
            }),
        ];
    }
    config
}
