//! Structures de domaine miroir de `timefold_engine/constraints.py`
//! (plan_migration_multi_solver.md §2.2) — portées une à une, dans l'ordre où leurs contraintes
//! sont portées, en utilisant les macros du vrai crate `solverforge` (pas des structs maison —
//! voir §0 "Correction majeure").
//!
//! **Portage délibérément incomplet pour l'instant** : seuls les champs nécessaires aux
//! contraintes réelles déjà portées existent (voir constraints.rs).
//!
//! `Timeslot` est un `#[problem_fact]` séparé, référencé par `Course::timeslot_idx` (planning
//! variable dont la plage de valeurs est `Schedule::timeslots`, voir `#[planning_variable]`
//! ci-dessous) — comme la vraie `PlanningCourse.timeslot: PlanningTimeslot` côté Python
//! (`timefold_engine/constraints.py`). `Timeslot.index` doit rester égal à la position de
//! l'élément dans `Schedule::timeslots` : c'est ce que `value_range_provider` expose comme plage
//! de valeurs pour `timeslot_idx`, et c'est la clé utilisée par les contraintes pour résoudre
//! l'index en faits réels (`joiner::equal_bi`/`equal_on`, voir constraints.rs et
//! `tests/planning_id_constraint_analysis/roster.rs` du crate `solverforge`, motif "Keyed cross
//! join of an entity source with a fact source").
//!
//! `absolute_end_of_day`/`morning_break_minutes`/`afternoon_break_minutes` ajoutés à `Timeslot`
//! pour `course_day_overflow`/`course_break_overlap` ; `noon_boundary_minutes` ajouté pour
//! `teacher_max_hours_per_am/pm`.
//!
//! `Preference` est un second `#[problem_fact]` séparé, miroir de la vraie `PlanningPreference`
//! côté Python — `period_ids`/`id` de l'original restent absents (seul `period_mask` est
//! consommé par les contraintes, comme pour `Course`/`PlanningCourse` ; `id` n'est utilisé par
//! aucune contrainte, seul `#[planning_id]` compte ici). `timeslot_idx` y est un INDEX dans
//! `Schedule::timeslots` (même espace que `Course::timeslot_idx`/`Timeslot::index`), PAS le
//! `timeslot_id` (identifiant BDD réel) de l'original Python — cohérent avec le reste de ce
//! portage, où `Timeslot::index` tient déjà lieu d'identifiant partout, le vrai mapping id BDD ->
//! index restant un détail du futur `build_problem` réel (§2.1.b, pas encore écrit).

use solverforge::prelude::*;
use solverforge::SolverConfig;

use crate::course_placement::constraints::define_constraints;

#[derive(serde::Serialize, serde::Deserialize)]
#[problem_fact]
pub struct Timeslot {
    #[planning_id]
    pub index: usize,
    pub day_of_week: i64,
    pub minutes_from_midnight: i64,
    pub absolute_end_of_day: i64,
    // Ajouté pour `teacher_max_hours_per_am/pm` (et toute la famille `_is_morning`-dépendante à
    // venir) — miroir de `PlanningTimeslot.noon_boundary_minutes` côté Python, PAS une constante
    // 720 en dur : la frontière matin/après-midi est paramétrable par établissement.
    pub noon_boundary_minutes: i64,
    pub morning_break_minutes: Option<i64>,
    pub afternoon_break_minutes: Option<i64>,
}

/// Miroir de la vraie `PlanningClassPartLink` côté Python — SANS `id` dans l'original (juste
/// `class_part_a_id`/`class_part_b_id`), `id` ajouté ici uniquement parce que `#[problem_fact]`
/// exige un `#[planning_id]` (même situation que `Preference.id` plus bas, non consommé par les
/// contraintes elles-mêmes).
#[derive(serde::Serialize, serde::Deserialize)]
#[problem_fact]
pub struct ClassPartLink {
    #[planning_id]
    pub id: usize,
    pub class_part_a_id: usize,
    pub class_part_b_id: usize,
}

/// Miroir de la vraie `PlanningTeacher` côté Python — un simple `id`, le reste (nom/code...)
/// n'est consommé par aucune contrainte. Nécessaire pour `teacher_max_hours_per_day` (et toute
/// la famille `teacher_max_*`/`teacher_only_one_half_day_*`/`teacher_late_start_*` à venir) :
/// Python fait `for_each(PlanningTeacher).join(PlanningCourse, Joiners.filtering(_course_has_
/// teacher))`, un vrai problem fact séparé des cours, pas une liste d'ids dérivée des cours (les
/// deux sont équivalents en pratique — un professeur sans aucun cours ne peut jamais violer une
/// contrainte de volume horaire — mais autant mirroir le vrai domaine).
#[derive(serde::Serialize, serde::Deserialize)]
#[problem_fact]
pub struct Teacher {
    #[planning_id]
    pub id: usize,
}

/// Miroir PARTIEL de la vraie `PlanningResourceConstraint` côté Python — `max_hours_per_day/am/pm`
/// existent (famille `teacher_max_hours_per_day/am/pm`) ; `only_one_half_day_per_day`/
/// `late_start_time`/`late_start_days_per_week`/`early_end_time`/`early_end_days_per_week`/...
/// restent absents, à ajouter au fil des prochaines contraintes de cette famille qui en ont
/// besoin (même discipline que partout ailleurs dans ce portage).
#[derive(serde::Serialize, serde::Deserialize)]
#[problem_fact]
pub struct ResourceConstraint {
    // `i64`, PAS `usize` : `id` sert UNIQUEMENT de `#[planning_id]` (égalité/hachage pour
    // `group_by` — jamais lu par aucune contrainte, confirmé par `grep` dans constraints.rs),
    // donc aucune raison métier de l'exiger non-négatif. `course_placement_common.
    // gather_course_placement_data` donne délibérément un id NÉGATIF (`-rc.id`) aux lignes
    // synthétisées depuis `SubjectToSubjectConstraint` (resource_type="Subject") pour qu'elles ne
    // collisionnent jamais avec un vrai `ResourceConstraint.id` BDD (toujours positif,
    // auto-incrémenté) — les deux familles partagent une seule liste Python, jamais désambiguïsée
    // autrement. `usize` ici faisait planter `solve_course_placement`/`score_course_placement`
    // (PyO3 : "can't convert negative int to unsigned") dès qu'une vraie contrainte `Subject`
    // traverse cette frontière — jamais détecté avant (aucun test différentiel ni comparaison
    // n'avait encore exercé ce chemin avec des données réelles contenant une telle contrainte).
    #[planning_id]
    pub id: i64,
    pub resource_type: String,
    pub resource_id: usize,
    pub max_hours_per_day: Option<i64>,
    pub max_hours_per_am: Option<i64>,
    pub max_hours_per_pm: Option<i64>,
    pub only_one_half_day_per_day: bool,
    // "HH:MM", miroir du champ string de la vraie `PlanningResourceConstraint` — converti en
    // minutes via `time_to_minutes` (constraints.rs), jamais stocké pré-converti : la vraie BDD
    // (`backend/app/models/constraint.py`) garde ce format string, autant mirroiter le domaine
    // à l'identique plutôt que déplacer la conversion côté PyO3/Python.
    pub late_start_time: Option<String>,
    pub late_start_days_per_week: Option<i64>,
    pub early_end_time: Option<String>,
    pub early_end_days_per_week: Option<i64>,
    pub max_presence_days_per_week: Option<i64>,
    pub min_free_days_per_week: Option<i64>,
    pub max_worked_am_per_week: Option<i64>,
    pub max_worked_pm_per_week: Option<i64>,
    // Champs ajoutés pour la famille `subject_*` — une ligne `SubjectToSubjectConstraint` (BDD,
    // `backend/app/models/constraint.py`) devient une `ResourceConstraint` (`resource_type=
    // "Subject"`, `resource_id=target_subject_a_id`) côté `gather_course_placement_data`
    // (`backend/app/solver/course_placement_common.py`), exactement comme `Teacher`/`Division`
    // réutilisent déjà ce même struct — AUCUN nouveau problem fact nécessaire pour cette famille.
    pub target_subject_b_id: Option<usize>,
    pub incompatible_same_half_day: bool,
    pub incompatible_same_day: bool,
    pub incompatible_two_consecutive_days: bool,
    pub prevent_consecutive_a_then_b: bool,
    pub prevent_consecutive_b_then_a: bool,
    pub weekly_order: String,
    pub group_course_order: String,
    pub max_separation: String,
    pub division_ids: Vec<usize>,
    pub is_optional: bool,
}

/// Miroir de la vraie `PlanningDivision` côté Python — nécessaire pour `division_max_pedagogic_
/// weight_per_day/am/pm` (`for_each(PlanningDivision)`, PAS dérivé de `Course::division_ids`, même
/// raisonnement que `Teacher` ci-dessus). Le champ réel (`max_pedagogic_weight_per_day/morning/
/// afternoon`) est un `float` côté Python — en réalité une limite au niveau ÉTABLISSEMENT
/// (`School.max_pedagogic_weight_per_day`, recopiée identique sur chaque `DivisionData` par
/// `course_placement_common.gather_course_placement_data`, PAS un champ propre à `Division` côté
/// BDD, voir `backend/app/models/school.py`) — mais `#[problem_fact]` dérive `Eq`/`Hash` sur TOUT
/// le struct (nécessaire pour servir de clé de `group_by`), que `f64` n'implémente pas. Stocké ici
/// PRÉ-CONVERTI en entier "x10" (`max_pedagogic_weight_per_day_x10`, conversion faite une seule
/// fois côté binding PyO3 — voir `course_placement.rs` — plutôt que côté Rust à chaque usage),
/// comme `constraints.py` le fait via `int(x * 10)`. `max_hours_per_day/am/pm` d'une division
/// (contrainte `division_max_hours_per_day/am/pm`) ne sont PAS ici : comme pour `Teacher`, ils
/// vivent sur la vraie `PlanningResourceConstraint` (`resource_type="Division"`), déjà portée
/// (`ResourceConstraint` ci-dessus) — aucun nouveau champ nécessaire pour cette moitié de la
/// famille.
#[derive(serde::Serialize, serde::Deserialize)]
#[problem_fact]
pub struct Division {
    #[planning_id]
    pub id: usize,
    pub max_pedagogic_weight_per_day_x10: Option<i64>,
    pub max_pedagogic_weight_per_morning_x10: Option<i64>,
    pub max_pedagogic_weight_per_afternoon_x10: Option<i64>,
}

/// Miroir de la vraie `PlanningCourseToCourseConstraint` côté Python — nécessaire pour toute la
/// famille `course_to_course_*` (`for_each(PlanningCourseToCourseConstraint)`, jamais dérivé des
/// cours eux-mêmes). `type` est un mot-clé réservé en Rust : renommé `kind` ici, remappé côté
/// binding PyO3 (`course_placement.rs`, `#[pyo3(attribute("type"))]`) plutôt que porté tel quel.
#[derive(serde::Serialize, serde::Deserialize)]
#[problem_fact]
pub struct CourseToCourseConstraint {
    #[planning_id]
    pub id: usize,
    pub kind: String,
    // `Option`, PAS `String` : la vraie `PlanningCourseToCourseConstraint.scope` côté Python
    // est `None` pour les types `ORDER`/`FORBID_CONSECUTIVE` (voir `CourseToCourseConstraint.
    // _apply_business_rules`, backend/app/models/constraint.py — "le périmètre est interdit pour
    // ce type de contrainte") ; un premier essai en `String` non optionnel a fait planter
    // `#[derive(FromPyObject)]` côté binding PyO3 (`failed to extract field ... scope`, l'objet
    // Python passant bien `scope=None`), confirmé par les tests différentiels `order_*`/
    // `forbid_consecutive_*` avant d'être corrigé ici.
    pub scope: Option<String>,
    pub custom_half_days: Option<i64>,
    pub course_ids: Vec<usize>,
    pub is_optional: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[problem_fact]
pub struct Preference {
    #[planning_id]
    pub id: usize,
    pub resource_type: String,
    // `i64`, PAS `usize` : miroir exact de la vraie `PlanningPreference.resource_id: int` côté
    // Python, qui n'est pas bornée à des entiers positifs — `classroom_group_capacity`
    // (constraints.rs) en a besoin pour la préférence SENTINELLE injectée par `_build_course_
    // placement_problem` (`resource_id=-1`, jamais une vraie ressource), que `usize` ne pourrait
    // pas représenter. Les 3 contraintes `resource_preference_*` qui consomment déjà ce champ
    // (jamais de sentinelle dans leur cas) font le cast `as usize` au point d'usage
    // (`is_preference_violated`), sans risque : un `resource_id` négatif ne matche alors jamais
    // aucun id réel (`usize::MAX` ou proche, par wraparound), exactement comme côté Python où
    // `-1 in [liste d'ids réels]` est toujours `False`.
    pub resource_id: i64,
    pub timeslot_idx: usize,
    pub preference_level: String,
    pub week_type: String,
    pub period_mask: i64,
}

/// Miroir de la vraie `PlanningGroupDemand` côté Python — SANS `id` dans l'original (comme
/// `ClassPartLink`), `id` ajouté ici uniquement parce que `#[problem_fact]` l'exige. Nécessaire
/// pour `classroom_group_capacity` (constraints.rs).
#[derive(serde::Serialize, serde::Deserialize)]
#[problem_fact]
pub struct GroupDemand {
    #[planning_id]
    pub id: usize,
    pub course_id: usize,
    pub demand_key: String,
    pub group_id: usize,
    pub needed_count: i64,
    pub group_leaf_ids: Vec<usize>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[planning_entity]
pub struct Course {
    #[planning_id]
    pub id: usize,
    pub parent_id: Option<usize>,
    pub subject_id: Option<usize>,
    pub duration_minutes: i64,
    pub period_mask: i64,
    // `week_type` est une VRAIE variable de décision côté Python (`PlanningCourse.week_type:
    // Annotated[Optional[str], PlanningVariable(value_range_provider_refs=['weekTypeRange'])]` —
    // un cours "Q" (quinzaine) n'a pas de week_type fixe, le solveur DOIT choisir A ou B ; "W" n'a
    // qu'une seule option légale, `week_type_range = ["W"]`), PAS une donnée fixe — découvert
    // manquant ici en préparant §2.1.b (run_solve réel) : les 62 tests différentiels ne l'auraient
    // jamais révélé, chacun fournissant un `week_type` déjà fixé pour son scénario, jamais une
    // vraie résolution. `#[planning_variable]` scalaire n'existe qu'en index `usize` côté
    // `solverforge` (jamais une `String` directement, voir `classroom_assignment::RoomAssignment::
    // classroom_idx` pour le même motif) : `week_type_range` ci-dessous mirrors `PlanningCourse.
    // week_type_range` (liste PROPRE À CHAQUE COURS, PAS `Schedule::timeslots()` — même "plage de
    // valeurs propre à l'entité" déjà établie pour `classroom_idx`) ; `week_type_choices` est le
    // champ `Vec<usize>` que le crate exige littéralement comme `value_range_provider` (juste
    // `0..week_type_range.len()`, calculé une fois côté binding PyO3) ; `week_type_choice_idx` est
    // la VRAIE variable. `week_type()` plus bas résout l'index en `&str` pour les ~60 sites de
    // `constraints.rs` qui le lisaient directement avant ce changement.
    pub week_type_range: Vec<String>,
    pub week_type_choices: Vec<usize>,
    pub teacher_ids: Vec<usize>,
    pub non_teaching_staff_ids: Vec<usize>,
    pub division_ids: Vec<usize>,
    // Champ DISTINCT de `division_ids` ci-dessus (comme `all_division_ids`/`divisions` le sont
    // déjà côté Python — deux champs séparés sur `PlanningCourse`, pas un raccourci de portage) :
    // `division_ids` miroir `course.divisions` (division_conflict), `all_division_ids` miroir
    // `course.all_division_ids` (student_group_subject_variety/division_time_efficiency,
    // constraints.rs), un agrégat distinct côté hiérarchie — à ne jamais confondre.
    pub all_division_ids: Vec<usize>,
    pub leaf_classroom_ids: Vec<usize>,
    pub class_part_ids: Vec<usize>,
    // Nécessaire pour `subject_group_course_order_*` (famille `subject_*`) — miroir exact de
    // `PlanningCourse.is_full_class` côté Python, jamais consommé avant cette famille.
    pub is_full_class: bool,
    pub forbid_break_overlap: bool,
    // `f64` côté Python (`pedagogic_weight_total: float`), impossible ici pour la même raison que
    // `Division::max_pedagogic_weight_per_day_x10` ci-dessus (`#[planning_entity]` dérive `Eq` sur
    // tout `Course`, requis pour `#[planning_id]`/comparaisons internes du crate, non implémenté
    // par `f64`) — pré-converti en entier "x10" côté binding PyO3, consommé par
    // `division_max_pedagogic_weight_per_day/am/pm` (constraints.rs).
    pub pedagogic_weight_total_x10: i64,
    // INDEX dans `Schedule::timeslots` (même convention que `timeslot_idx`/`Preference::
    // timeslot_idx`), PAS le `original_timeslot_id` BDD réel de l'original Python — même
    // raisonnement que `Preference::timeslot_idx` (voir plus haut) : le mapping id BDD -> index
    // reste un détail du futur `build_problem` réel (§2.1.b, pas encore écrit).
    pub original_timeslot_idx: Option<usize>,

    #[planning_variable(value_range_provider = "timeslots", allows_unassigned = true)]
    pub timeslot_idx: Option<usize>,

    // `allows_unassigned = true` (plan_migration_multi_solver.md §3.1, "Diagnostic approfondi") :
    // pour un cours "Q" sans conflit actif, A et B scorent à égalité avec "non assigné", donc sous
    // `ConstructionObligation::PreserveUnassigned` (défaut du crate) la construction peut
    // légitimement se terminer sans jamais toucher cette variable — et `best_score_feasible` (qui
    // traduit `TerminationPolicy.best_score_feasible` en `best_score_limit`, voir plus bas) peut
    // alors arrêter la construction avant que ça n'arrive, laissant la variable non assignée. SANS
    // `allows_unassigned`, le solveur exige un état final résolu et panique («mandatory planning
    // work incomplete»). Avec `allows_unassigned`, `None` en sortie est légal, et `week_type()`
    // ci-dessous lui substitue un repli sûr (`week_type_range[0]`, jamais une valeur fixe) — même
    // convention que `is_pinned` côté `course_placement_common.py` (~ligne 429).
    #[planning_variable(value_range_provider = "week_type_choices", allows_unassigned = true)]
    pub week_type_choice_idx: Option<usize>,
}

impl Course {
    /// Résout `week_type_choice_idx` en la vraie valeur `&str` ("W"/"A"/"B") — voir le commentaire
    /// sur `week_type_range`/`week_type_choices` ci-dessus. Repli sur `week_type_range[0]` (JAMAIS
    /// une valeur fixe type `"W"` : pour un cours "Q", `week_type_range = ["A","B"]`, `"W"` n'y
    /// figure même pas — un ancien repli `"W"` codé en dur ici changeait silencieusement la
    /// périodicité d'un cours "Q" non résolu) pour un index `None`, que ce soit l'état transitoire
    /// avant construction ou — depuis `allows_unassigned` ci-dessus — un état final légitimement
    /// resté non assigné. `"W"` en toute dernière extrémité seulement, si `week_type_range` est
    /// vide (ne devrait jamais arriver, chaque cours a au moins une valeur légale).
    pub fn week_type(&self) -> &str {
        self.week_type_choice_idx
            .and_then(|idx| self.week_type_range.get(idx))
            .or_else(|| self.week_type_range.first())
            .map(String::as_str)
            .unwrap_or("W")
    }
}

// §2.1.b (plan_migration_multi_solver.md) : `run_solve` a besoin d'une vraie résolution, pas
// seulement de `analyze()` (score pur, utilisé jusqu'ici). `config = "course_placement_solver_
// config"` ci-dessous est la traduction dynamique de `engine_protocol.TerminationPolicy` ->
// `SolverConfig` annoncée dans le commentaire précédent de ce fichier (motif du dépôt `solverforge`
// lui-même, voir `tests/readme_examples/nurses/schedule.rs` : `spent_limit_seconds`/`best_score_
// feasible`/`unimproved_spent_limit_seconds` vivent directement sur la solution, PAS dans un
// fichier `solver.toml` figé — le budget de résolution n'est pas une constante de compilation.
#[derive(serde::Serialize, serde::Deserialize)]
#[planning_solution(constraints = "define_constraints", config = "course_placement_solver_config")]
pub struct Schedule {
    #[problem_fact_collection]
    pub timeslots: Vec<Timeslot>,

    #[problem_fact_collection]
    pub preferences: Vec<Preference>,

    #[problem_fact_collection]
    pub class_part_links: Vec<ClassPartLink>,

    #[problem_fact_collection]
    pub teachers: Vec<Teacher>,

    #[problem_fact_collection]
    pub divisions: Vec<Division>,

    #[problem_fact_collection]
    pub resource_constraints: Vec<ResourceConstraint>,

    #[problem_fact_collection]
    pub course_to_course_constraints: Vec<CourseToCourseConstraint>,

    #[problem_fact_collection]
    pub group_demands: Vec<GroupDemand>,

    #[planning_entity_collection]
    pub courses: Vec<Course>,

    // Les 3 champs de `engine_protocol.TerminationPolicy` (Python), MÉCANIQUEMENT recopiés sur la
    // solution par le binding PyO3 (`klepsydrix_solver_py/src/course_placement.rs`) — zéro rapport
    // avec le domaine métier COURSE_PLACEMENT, juste le véhicule que `solverforge` impose pour
    // configurer dynamiquement la terminaison (voir `course_placement_solver_config` ci-dessous).
    // Non consommés par `score_course_placement` (scoring pur, `analyze()` ne regarde jamais
    // `config`) — `0`/`false`/`None` y suffisent, voir son commentaire dans `course_placement.rs`.
    pub spent_limit_seconds: u64,
    pub best_score_feasible: bool,
    pub unimproved_spent_limit_seconds: Option<u64>,

    #[planning_score]
    pub score: Option<HardSoftScore>,
}

/// Traduit les 3 champs ci-dessus en `TerminationConfig` — attribut `config` de `#[planning_
/// solution]`, résolu par le crate EXACTEMENT comme `constraints = "define_constraints"`
/// (`tests/readme_examples/nurses/schedule.rs` : `fn(solution: &Schedule, config: SolverConfig) ->
/// SolverConfig`, appelé à chaque solve, PAS une seule fois à la compilation). `best_score_feasible`
/// miroir du booléen Python — PAS un wildcard `"0hard/*soft"` (pas supporté : `impl_score_parse!`
/// dans `solverforge-core` parse chaque niveau comme un `i64` strict, aucune syntaxe wildcard) :
/// `i64::MIN` au niveau soft produit le MÊME effet par construction, puisque la comparaison
/// d'arrêt (`scope_termination.rs::inphase_best_score_limit_reached`, `best >= target`) compare
/// `HardSoftScore` lexicographiquement (hard d'abord) — `best.hard >= 0` suffit alors à satisfaire
/// la cible dès que le hard atteint 0, quel que soit le soft (toujours `>= i64::MIN`).
///
/// `unimproved_spent_limit_seconds` — même constat que `classroom_assignment_solver_config`
/// (plan_migration_multi_solver.md §3.1) : posé sur `config.termination` (solveur-global), il est
/// ignoré par `lower_default_runtime` (`lowering.rs`) tant que `config.phases` reste vide (le
/// profil "model-aware" par défaut). CETTE fonction avait été initialement laissée INTACTE sur ce
/// point, car COURSE_PLACEMENT a DEUX variables scalaires (`timeslot_idx` puis
/// `week_type_choice_idx`, dans l'ordre de déclaration du struct `Course` ci-dessus — c'est aussi
/// l'ordre que `model.variables()` expose, voir `defaults.rs::compile_default_runtime_bindings`)
/// que le profil par défaut résout en DEUX étapes `ScalarFirstFit` séparées (`stages.rs::
/// scalar_first_fit_step`, une par variable NON couverte par un groupe d'affectation) — une
/// construction explicite À UNE SEULE étape (comme pour CLASSROOM_ASSIGNMENT) avait déjà, plus
/// haut dans cette session, mesuré une régression de convergence (les deux variables résolues
/// ensemble par cours plutôt qu'en deux passes successives sur tous les cours).
///
/// Correctif : reproduire fidèlement les DEUX étapes séparées, chacune explicitement CIBLÉE sur
/// sa variable (`ConstructionHeuristicConfig.target`, exactement ce que fait
/// `stages.rs::scalar_first_fit_config` en interne — `construction_heuristic_type: FirstFit` est
/// déjà la valeur par défaut, `ConstructionHeuristicType::default()`), dans le MÊME ordre
/// (`timeslot_idx` avant `week_type_choice_idx`), puis une phase de recherche locale explicite
/// portant la limite `unimproved_seconds_spent_limit` — même motif que CLASSROOM_ASSIGNMENT.
/// `entity_class: None` (plutôt que `Some("Course")`) : suffisant et plus sûr, `variable_name`
/// seul désambiguïse déjà (aucune autre entité du modèle ne déclare `timeslot_idx`/
/// `week_type_choice_idx`), sans dépendre du format exact que la macro `#[planning_entity]` donne
/// au nom de classe en interne. Validé par `solve_tests::solve_resolves_a_course_placement_
/// problem_without_a_quality_regression_from_explicit_construction_staging` (ci-dessous) ET par
/// une comparaison empirique (script `verify_unimproved_course_placement_quality.py`, scratchpad) :
/// score moyen inchangé entre l'ancien profil implicite et ce profil explicite sur un jeu
/// représentatif, à plusieurs budgets.
fn course_placement_solver_config(solution: &Schedule, mut config: SolverConfig) -> SolverConfig {
    config.termination = Some(solverforge::config::TerminationConfig {
        seconds_spent_limit: Some(solution.spent_limit_seconds),
        best_score_limit: solution
            .best_score_feasible
            .then(|| format!("0hard/{}soft", i64::MIN)),
        ..Default::default()
    });
    if let Some(unimproved_seconds) = solution.unimproved_spent_limit_seconds {
        let staged_scalar = |variable_name: &str| solverforge::config::ConstructionHeuristicConfig {
            target: solverforge::config::VariableTargetConfig {
                entity_class: None,
                variable_name: Some(variable_name.to_string()),
            },
            ..Default::default()
        };
        config.phases = vec![
            solverforge::config::PhaseConfig::ConstructionHeuristic(staged_scalar("timeslot_idx")),
            solverforge::config::PhaseConfig::ConstructionHeuristic(staged_scalar(
                "week_type_choice_idx",
            )),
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
