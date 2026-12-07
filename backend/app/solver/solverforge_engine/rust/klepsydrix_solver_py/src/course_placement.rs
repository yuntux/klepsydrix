//! `#[pyfunction]` appelées par `solverforge_engine/course_placement_adapter.py` (futur) et, pour
//! l'instant, directement par les tests paramétrés de `test_solver.py` (plan_migration_multi_solver.md
//! §2.2 point 2, "cas particulier" des fonctions pures sans DB) — zéro logique ici, relais direct
//! vers `klepsydrix_solver_core::course_placement`.

use std::collections::HashMap;

use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;

use klepsydrix_solver_core::course_placement::{
    ClassPartLink, Course, CourseToCourseConstraint, Division, GroupDemand, Preference,
    ResourceConstraint, Schedule, Teacher, Timeslot, MANAGER,
};
use solverforge::{analyze, SolverEvent};

/// Miroirs PyO3 de `Timeslot`/`Preference`/`Course` (`klepsydrix_solver_core::course_placement`)
/// — mêmes champs, mêmes noms, mêmes types : `#[derive(FromPyObject)]` les extrait PAR ATTRIBUT
/// (comportement par défaut, pas de `#[pyo3(item)]`), donc l'objet Python appelant doit exposer
/// chaque champ comme ATTRIBUT (ex: `types.SimpleNamespace`), pas comme clé de dict. Un simple
/// `From` convertit vers le vrai type du domaine (voir `score_course_placement` ci-dessus).
#[derive(FromPyObject)]
struct PyTimeslot {
    index: usize,
    day_of_week: i64,
    minutes_from_midnight: i64,
    absolute_end_of_day: i64,
    noon_boundary_minutes: i64,
    morning_break_minutes: Option<i64>,
    afternoon_break_minutes: Option<i64>,
}

impl From<PyTimeslot> for Timeslot {
    fn from(ts: PyTimeslot) -> Self {
        Timeslot {
            index: ts.index,
            day_of_week: ts.day_of_week,
            minutes_from_midnight: ts.minutes_from_midnight,
            absolute_end_of_day: ts.absolute_end_of_day,
            noon_boundary_minutes: ts.noon_boundary_minutes,
            morning_break_minutes: ts.morning_break_minutes,
            afternoon_break_minutes: ts.afternoon_break_minutes,
        }
    }
}

#[derive(FromPyObject)]
struct PyPreference {
    id: usize,
    resource_type: String,
    // `i64`, PAS `usize` — voir le commentaire de `Preference::resource_id` dans `domain.rs`
    // (sentinelle `-1` de `classroom_group_capacity`).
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

/// Miroir PyO3 de la vraie `PlanningGroupDemand` — voir `domain.rs::GroupDemand`.
#[derive(FromPyObject)]
struct PyGroupDemand {
    id: usize,
    course_id: usize,
    demand_key: String,
    group_id: usize,
    needed_count: i64,
    group_leaf_ids: Vec<usize>,
}

impl From<PyGroupDemand> for GroupDemand {
    fn from(d: PyGroupDemand) -> Self {
        GroupDemand {
            id: d.id,
            course_id: d.course_id,
            demand_key: d.demand_key,
            group_id: d.group_id,
            needed_count: d.needed_count,
            group_leaf_ids: d.group_leaf_ids,
        }
    }
}

#[derive(FromPyObject)]
struct PyCourse {
    id: usize,
    parent_id: Option<usize>,
    subject_id: Option<usize>,
    duration_minutes: i64,
    period_mask: i64,
    // `week_type` : la valeur de DÉPART (`None` pour un cours "Q" pas encore résolu — voir le
    // commentaire de `domain.rs::Course::week_type_range`) ; `week_type_range` : la plage légale
    // (`["W"]` ou `["A","B"]`, miroir de `PlanningCourse.week_type_range` côté Python). Toujours
    // fournis explicitement par l'appelant Python (test ou futur adaptateur), comme
    // `pedagogic_weight_total` ci-dessous — aucun défaut implicite possible à cette frontière
    // PyO3 (voir son commentaire).
    week_type: Option<String>,
    week_type_range: Vec<String>,
    teacher_ids: Vec<usize>,
    non_teaching_staff_ids: Vec<usize>,
    division_ids: Vec<usize>,
    all_division_ids: Vec<usize>,
    leaf_classroom_ids: Vec<usize>,
    class_part_ids: Vec<usize>,
    is_full_class: bool,
    forbid_break_overlap: bool,
    original_timeslot_idx: Option<usize>,
    timeslot_idx: Option<usize>,
    // `float` côté Python (`pedagogic_weight_total`), converti en entier "x10" ici — PAS stocké
    // comme `f64` sur `Course` (voir `domain.rs` : `#[planning_entity]` dérive `Eq`, non
    // implémenté par `f64`). Cette version de `#[derive(FromPyObject)]` (pyo3 0.22.6,
    // `frompyobject.rs` vérifié dans le crate téléchargé) n'a PAS d'attribut `default` — contrairement
    // au défaut Python `PlanningCourse.pedagogic_weight_total: float = 0.0`, l'attribut DOIT être
    // présent sur l'objet passé par `score_course_placement` ; `_rust_course` (test_solver.py) lui
    // donne un défaut Python explicite `0.0` pour ne pas casser les appels existants.
    pedagogic_weight_total: f64,
}

impl From<PyCourse> for Course {
    fn from(c: PyCourse) -> Self {
        // Voir `domain.rs::Course::week_type_range` — `week_type_choices` est le `Vec<usize>` que
        // le crate exige littéralement pour `value_range_provider` (0..len, jamais autre chose) ;
        // `week_type_choice_idx` est la position de la valeur de DÉPART dans la plage légale,
        // `None` si elle n'y figure pas (cours "Q" pas encore résolu, `c.week_type == None`, ou —
        // ne devrait jamais arriver avec des données réelles — une valeur hors plage).
        let week_type_choices: Vec<usize> = (0..c.week_type_range.len()).collect();
        let week_type_choice_idx = c.week_type.as_ref().and_then(|wt| c.week_type_range.iter().position(|r| r == wt));
        Course {
            id: c.id,
            parent_id: c.parent_id,
            subject_id: c.subject_id,
            duration_minutes: c.duration_minutes,
            period_mask: c.period_mask,
            week_type_range: c.week_type_range,
            week_type_choices,
            teacher_ids: c.teacher_ids,
            non_teaching_staff_ids: c.non_teaching_staff_ids,
            division_ids: c.division_ids,
            all_division_ids: c.all_division_ids,
            leaf_classroom_ids: c.leaf_classroom_ids,
            class_part_ids: c.class_part_ids,
            is_full_class: c.is_full_class,
            forbid_break_overlap: c.forbid_break_overlap,
            original_timeslot_idx: c.original_timeslot_idx,
            timeslot_idx: c.timeslot_idx,
            pedagogic_weight_total_x10: (c.pedagogic_weight_total * 10.0).round() as i64,
            week_type_choice_idx,
        }
    }
}

#[derive(FromPyObject)]
struct PyClassPartLink {
    id: usize,
    class_part_a_id: usize,
    class_part_b_id: usize,
}

impl From<PyClassPartLink> for ClassPartLink {
    fn from(l: PyClassPartLink) -> Self {
        ClassPartLink {
            id: l.id,
            class_part_a_id: l.class_part_a_id,
            class_part_b_id: l.class_part_b_id,
        }
    }
}

/// `Teacher` n'a qu'un `id` (voir domain.rs) — pas de struct `PyTeacher` dédiée, `teacher_ids:
/// Vec<usize>` du côté Python se transforme directement en `Vec<Teacher>`.
#[derive(FromPyObject)]
struct PyResourceConstraint {
    // `i64`, PAS `usize` — voir le commentaire de `domain.rs::ResourceConstraint::id` (ids
    // NÉGATIFS délibérés pour les lignes synthétisées depuis `SubjectToSubjectConstraint`).
    id: i64,
    resource_type: String,
    resource_id: usize,
    // `f64`, PAS `i64` : la colonne BDD (`ResourceConstraint.max_hours_per_day/am/pm`,
    // `backend/app/models/constraint.py`) est un vrai `Float` SQLAlchemy — `#[derive(FromPyObject)]`
    // en `i64` rejette STRICTEMENT tout `float` Python, même une valeur entière comme `2.0`
    // (pyo3 ne coerce jamais implicitement). Jamais détecté avant que ce champ traverse cette
    // frontière avec une VRAIE valeur issue de la colonne Float (tous les tests différentiels
    // passent un `int` littéral codé en dur, `max_hours_per_day=2`, jamais un `float`) — converti
    // en `i64` ci-dessous (`.round()`), même convention que `PyDivision` plus bas pour ses propres
    // champs `float`. `teacher_max_hours_per_day/am/pm` (constraints.rs) comparent ce seuil à un
    // COMPTE de cours (toujours entier), donc l'arrondi ne change rien en pratique (aucun seuil
    // réaliste n'est fractionnaire — un seuil "2.5 cours" n'a pas de sens métier).
    max_hours_per_day: Option<f64>,
    max_hours_per_am: Option<f64>,
    max_hours_per_pm: Option<f64>,
    only_one_half_day_per_day: bool,
    late_start_time: Option<String>,
    late_start_days_per_week: Option<i64>,
    early_end_time: Option<String>,
    early_end_days_per_week: Option<i64>,
    max_presence_days_per_week: Option<i64>,
    min_free_days_per_week: Option<i64>,
    max_worked_am_per_week: Option<i64>,
    max_worked_pm_per_week: Option<i64>,
    target_subject_b_id: Option<usize>,
    incompatible_same_half_day: bool,
    incompatible_same_day: bool,
    incompatible_two_consecutive_days: bool,
    prevent_consecutive_a_then_b: bool,
    prevent_consecutive_b_then_a: bool,
    weekly_order: String,
    group_course_order: String,
    max_separation: String,
    division_ids: Vec<usize>,
    is_optional: bool,
}

impl From<PyResourceConstraint> for ResourceConstraint {
    fn from(rc: PyResourceConstraint) -> Self {
        ResourceConstraint {
            id: rc.id,
            resource_type: rc.resource_type,
            resource_id: rc.resource_id,
            max_hours_per_day: rc.max_hours_per_day.map(|v| v.round() as i64),
            max_hours_per_am: rc.max_hours_per_am.map(|v| v.round() as i64),
            max_hours_per_pm: rc.max_hours_per_pm.map(|v| v.round() as i64),
            only_one_half_day_per_day: rc.only_one_half_day_per_day,
            late_start_time: rc.late_start_time,
            late_start_days_per_week: rc.late_start_days_per_week,
            early_end_time: rc.early_end_time,
            early_end_days_per_week: rc.early_end_days_per_week,
            max_presence_days_per_week: rc.max_presence_days_per_week,
            min_free_days_per_week: rc.min_free_days_per_week,
            max_worked_am_per_week: rc.max_worked_am_per_week,
            max_worked_pm_per_week: rc.max_worked_pm_per_week,
            target_subject_b_id: rc.target_subject_b_id,
            incompatible_same_half_day: rc.incompatible_same_half_day,
            incompatible_same_day: rc.incompatible_same_day,
            incompatible_two_consecutive_days: rc.incompatible_two_consecutive_days,
            prevent_consecutive_a_then_b: rc.prevent_consecutive_a_then_b,
            prevent_consecutive_b_then_a: rc.prevent_consecutive_b_then_a,
            weekly_order: rc.weekly_order,
            group_course_order: rc.group_course_order,
            max_separation: rc.max_separation,
            division_ids: rc.division_ids,
            is_optional: rc.is_optional,
        }
    }
}

/// Miroir PyO3 de la vraie `PlanningDivision` — `max_pedagogic_weight_per_day/morning/afternoon`
/// restent des `float` Python ici (comme l'original), convertis en entier "x10" dans `From<PyDivision>
/// for Division` (voir `domain.rs` : le struct Rust les stocke PRÉ-CONVERTIS, `f64` n'implémentant
/// pas `Eq`).
#[derive(FromPyObject)]
struct PyDivision {
    id: usize,
    max_pedagogic_weight_per_day: Option<f64>,
    max_pedagogic_weight_per_morning: Option<f64>,
    max_pedagogic_weight_per_afternoon: Option<f64>,
}

impl From<PyDivision> for Division {
    fn from(d: PyDivision) -> Self {
        Division {
            id: d.id,
            max_pedagogic_weight_per_day_x10: d.max_pedagogic_weight_per_day.map(|w| (w * 10.0).round() as i64),
            max_pedagogic_weight_per_morning_x10: d.max_pedagogic_weight_per_morning.map(|w| (w * 10.0).round() as i64),
            max_pedagogic_weight_per_afternoon_x10: d.max_pedagogic_weight_per_afternoon.map(|w| (w * 10.0).round() as i64),
        }
    }
}

/// Miroir PyO3 de la vraie `PlanningCourseToCourseConstraint` — `type` est un mot-clé réservé en
/// Rust : le champ Python `type` est remappé vers le champ Rust `kind` via `#[pyo3(attribute(
/// "type"))]` (seule forme d'attribut supportée par `#[derive(FromPyObject)]` en pyo3 0.22.6,
/// voir `frompyobject.rs` du crate téléchargé — pas de renommage implicite sans elle).
#[derive(FromPyObject)]
struct PyCourseToCourseConstraint {
    id: usize,
    #[pyo3(attribute("type"))]
    kind: String,
    // `Option`, pas `String` — voir le commentaire de `CourseToCourseConstraint::scope` dans
    // `domain.rs` (None pour ORDER/FORBID_CONSECUTIVE).
    scope: Option<String>,
    custom_half_days: Option<i64>,
    course_ids: Vec<usize>,
    is_optional: bool,
}

impl From<PyCourseToCourseConstraint> for CourseToCourseConstraint {
    fn from(c: PyCourseToCourseConstraint) -> Self {
        CourseToCourseConstraint {
            id: c.id,
            kind: c.kind,
            scope: c.scope,
            custom_half_days: c.custom_half_days,
            course_ids: c.course_ids,
            is_optional: c.is_optional,
        }
    }
}

/// Score un `Schedule` (toutes les contraintes réelles portées à date, voir
/// `klepsydrix_solver_core::course_placement::define_constraints`) à partir de tuples scalaires
/// `Timeslot`/`Course` — PAS encore le vrai `build_problem` (celui-ci viendra une fois
/// `course_placement_common.gather_course_placement_data` câblé sur ce crate, §2.1.b). Appelée
/// pour l'instant directement par les tests différentiels de `test_solver.py` (plan_migration_
/// multi_solver.md §2.2 point 2/3), qui comparent chaque contrainte au score Timefold équivalent
/// (`calculate_course_heatmap`/`explain_timetable_score`).
///
/// Retourne `(hard_total, soft_total, par_contrainte)`, `par_contrainte` étant un dict Python
/// `{nom_contrainte: (hard, soft, nombre_de_matches)}` — même structure que les `reasons`/
/// `matches` déjà exposés côté Python (`calculate_course_heatmap`/`explain_timetable_score`), pour
/// qu'un test puisse aller chercher directement la contrainte qu'il vérifie sans que les autres
/// contraintes actives n'interfèrent dans l'assertion.
///
/// `timeslots`/`courses`/`preferences` sont des objets Python quelconques à attributs nommés
/// (`types.SimpleNamespace` côté test, voir `_rust_ts`/`_rust_course`/`_rust_pref` de
/// `test_solver.py`) extraits via `#[derive(FromPyObject)]` PAR ATTRIBUT (`obj.getattr(nom_du_
/// champ)`, voir `PyCourse`/`PyTimeslot`/`PyPreference` plus bas) — PAS des tuples positionnels
/// comme l'ancienne version de cette fonction (`score_teacher_conflict`) : `pyo3` 0.22 plafonne
/// les tuples à 12 éléments (`src/types/tuple.rs::tuple_conversion!`, vérifié directement dans le
/// crate téléchargé), et `Course` en a déjà dépassé largement ce nombre. Une struct nommée n'a pas
/// cette limite et reste lisible/maintenable au fil des contraintes futures (chaque nouveau champ
/// = un ajout nommé, jamais un décalage de position à répercuter partout).
/// Construit un `Schedule` à partir des mêmes `PyXxx` que `score_course_placement`/
/// `solve_course_placement` — factorisé ici pour ne pas dupliquer cette conversion champ à champ
/// (zéro règle métier) entre les deux fonctions, qui ne diffèrent qu'après (scorer vs résoudre).
#[allow(clippy::too_many_arguments)]
fn build_schedule(
    timeslots: Vec<PyTimeslot>,
    courses: Vec<PyCourse>,
    preferences: Vec<PyPreference>,
    class_part_links: Vec<PyClassPartLink>,
    teacher_ids: Vec<usize>,
    resource_constraints: Vec<PyResourceConstraint>,
    divisions: Vec<PyDivision>,
    course_to_course_constraints: Vec<PyCourseToCourseConstraint>,
    group_demands: Vec<PyGroupDemand>,
    spent_limit_seconds: u64,
    best_score_feasible: bool,
    unimproved_spent_limit_seconds: Option<u64>,
) -> Schedule {
    let timeslots = timeslots.into_iter().map(Timeslot::from).collect();
    let preferences = preferences.into_iter().map(Preference::from).collect();
    let class_part_links = class_part_links.into_iter().map(ClassPartLink::from).collect();
    let teachers = teacher_ids.into_iter().map(|id| Teacher { id }).collect();
    let resource_constraints = resource_constraints.into_iter().map(ResourceConstraint::from).collect();
    let divisions = divisions.into_iter().map(Division::from).collect();
    let course_to_course_constraints = course_to_course_constraints
        .into_iter()
        .map(CourseToCourseConstraint::from)
        .collect();
    let group_demands = group_demands.into_iter().map(GroupDemand::from).collect();
    let courses = courses.into_iter().map(Course::from).collect();
    Schedule {
        timeslots, preferences, class_part_links, teachers, divisions, resource_constraints,
        course_to_course_constraints, group_demands, courses,
        spent_limit_seconds, best_score_feasible, unimproved_spent_limit_seconds,
        score: None,
    }
}

#[pyfunction]
#[pyo3(signature = (timeslots, courses, preferences=Vec::new(), class_part_links=Vec::new(), teacher_ids=Vec::new(), resource_constraints=Vec::new(), divisions=Vec::new(), course_to_course_constraints=Vec::new(), group_demands=Vec::new()))]
fn score_course_placement(
    timeslots: Vec<PyTimeslot>,
    courses: Vec<PyCourse>,
    preferences: Vec<PyPreference>,
    class_part_links: Vec<PyClassPartLink>,
    teacher_ids: Vec<usize>,
    resource_constraints: Vec<PyResourceConstraint>,
    divisions: Vec<PyDivision>,
    course_to_course_constraints: Vec<PyCourseToCourseConstraint>,
    group_demands: Vec<PyGroupDemand>,
) -> (i64, i64, HashMap<String, (i64, i64, usize)>) {
    // `analyze()` (scoring pur, ci-dessous) ne regarde jamais `config` — les 3 derniers paramètres
    // de `build_schedule` n'existent sur `Schedule` que pour `solve_course_placement` (véhicule de
    // `course_placement_solver_config`, voir domain.rs) ; des valeurs quelconques suffisent ici.
    let schedule = build_schedule(
        timeslots, courses, preferences, class_part_links, teacher_ids, resource_constraints,
        divisions, course_to_course_constraints, group_demands, 0, false, None,
    );
    let analysis = analyze(&schedule);
    // `fold`, PAS `.collect()` direct : `subject_default_incompatible_same_day` (constraints.rs)
    // est portée comme DEUX `IncrementalConstraint` Rust distincts partageant le MÊME `.named()`
    // (une pénalité "de base" + une récompense d'annulation en cas d'override — voir son docstring
    // pour la justification complète). Un `.collect()` naïf vers `HashMap` écraserait silencieusement
    // la première entrée par la seconde (clé dupliquée) au lieu de sommer leurs scores — jamais un
    // souci pour les 55 autres contraintes (noms tous uniques), mais une vraie régression pour
    // celle-ci spécifiquement si on n'y prend pas garde.
    let mut breakdown: HashMap<String, (i64, i64, usize)> = HashMap::new();
    for c in analysis.constraints {
        let entry = breakdown.entry(c.name).or_insert((0, 0, 0));
        entry.0 += c.score.hard();
        entry.1 += c.score.soft();
        entry.2 += c.match_count;
    }
    (analysis.score.hard(), analysis.score.soft(), breakdown)
}

/// Handle annulable remonté à `on_started` (plan_migration_multi_solver.md §2.1.b,
/// `engine_protocol.SolverEngine.run_solve` : « `on_started(handle)` ... `handle` doit exposer une
/// méthode `terminate_early()` » — même convention que le `Solver` Timefold remonté tel quel par
/// `course_placement_adapter.py::_run_solve`). `terminate_early` avale toute erreur de `MANAGER.
/// cancel` (job déjà terminal, le plus souvent) : côté Timefold, `Solver.terminate_early()` est
/// déjà un no-op silencieux dans ce cas, pas une raison de lever côté Python.
#[pyclass]
struct SolveHandle {
    job_id: usize,
}

#[pymethods]
impl SolveHandle {
    fn terminate_early(&self) {
        let _ = MANAGER.cancel(self.job_id);
    }
}

/// Résout RÉELLEMENT un `Schedule` COURSE_PLACEMENT (`solverforge::SolverManager`, PREMIÈRE vraie
/// résolution de tout ce portage — `score_course_placement` ci-dessus ne fait qu'`analyze()`, un
/// calcul de score ponctuel) — implémentation de `engine_protocol.SolverEngine.run_solve` côté
/// SolverForge (plan_migration_multi_solver.md §2.1.b).
///
/// `on_progress`/`on_started` sont de simples `PyObject` appelables (`None` accepté, pour les
/// appels directs hors adaptateur — tests, `klepsydrix_solver_core::course_placement::solve_tests`
/// pour l'équivalent sans PyO3) : `on_started(handle)` est appelé une seule fois, juste après le
/// démarrage du job et AVANT le blocage (même contrat que `_run_solve` côté Timefold) ;
/// `on_progress(hard, soft)` à chaque nouvelle meilleure solution (`SolverEvent::BestSolution`).
///
/// Retourne `(hard, soft, {course_id: (timeslot_idx, week_type)})` — PAS le `Schedule` entier
/// réassemblé : les seules données que l'appelant Python n'a pas déjà (il a construit
/// `timeslots`/`courses` lui-même) sont les DEUX variables de décision que le solveur a choisies
/// pour chaque cours — `timeslot_idx` (index dans la liste `timeslots` d'origine, même espace que
/// `PyCourse.timeslot_idx`, `None` si resté non placé) et `week_type` (toujours une `String`, PAS
/// un `Option` — voir `domain.rs::Course::week_type_choice_idx`/`week_type()` : la variable de
/// décision peut rester légitimement non assignée depuis `allows_unassigned`, mais `week_type()`
/// lui substitue alors un repli sûr côté Rust, donc l'appelant Python ne voit jamais `None` ici,
/// contrairement à `timeslot_idx`).
///
/// `py.allow_threads` libère le GIL pendant `blocking_recv()` (le job tourne sur un thread `rayon`
/// séparé, voir `SolverManager::submit`) — sans ça, tout appel Python concurrent (y compris
/// `SolverState.stop_solving` qui doit pouvoir appeler `handle.terminate_early()` PENDANT que ce
/// thread bloque ici) resterait figé derrière le GIL jusqu'à la fin de cette résolution.
#[pyfunction]
#[pyo3(signature = (
    timeslots, courses, spent_limit_seconds, best_score_feasible=false, unimproved_spent_limit_seconds=None,
    preferences=Vec::new(), class_part_links=Vec::new(), teacher_ids=Vec::new(),
    resource_constraints=Vec::new(), divisions=Vec::new(), course_to_course_constraints=Vec::new(),
    group_demands=Vec::new(), on_progress=None, on_started=None,
))]
#[allow(clippy::too_many_arguments)]
fn solve_course_placement(
    py: Python<'_>,
    timeslots: Vec<PyTimeslot>,
    courses: Vec<PyCourse>,
    spent_limit_seconds: u64,
    best_score_feasible: bool,
    unimproved_spent_limit_seconds: Option<u64>,
    preferences: Vec<PyPreference>,
    class_part_links: Vec<PyClassPartLink>,
    teacher_ids: Vec<usize>,
    resource_constraints: Vec<PyResourceConstraint>,
    divisions: Vec<PyDivision>,
    course_to_course_constraints: Vec<PyCourseToCourseConstraint>,
    group_demands: Vec<PyGroupDemand>,
    on_progress: Option<PyObject>,
    on_started: Option<PyObject>,
) -> PyResult<(i64, i64, HashMap<usize, (Option<usize>, String)>)> {
    // Avant TOUT `MANAGER.solve(...)` — voir son commentaire (plan_migration_multi_solver.md
    // §2.1.b) : crash en stack overflow confirmé sous résolution incrémentale réelle pour la
    // famille `teacher_max_hours_*`/`teacher_*_limit` avec la pile par défaut du pool `rayon`
    // global, même en `--release`.
    klepsydrix_solver_core::ensure_large_stack_rayon_pool();

    let schedule = build_schedule(
        timeslots, courses, preferences, class_part_links, teacher_ids, resource_constraints,
        divisions, course_to_course_constraints, group_demands,
        spent_limit_seconds, best_score_feasible, unimproved_spent_limit_seconds,
    );

    let (job_id, mut receiver) = MANAGER
        .solve(schedule)
        .map_err(|e| PyRuntimeError::new_err(e.to_string()))?;

    if let Some(on_started) = &on_started {
        on_started.call1(py, (SolveHandle { job_id },))?;
    }

    let mut last_best: Option<Schedule> = None;
    let solution = loop {
        let event = py.allow_threads(|| receiver.blocking_recv());
        match event {
            Some(SolverEvent::BestSolution { metadata, solution }) => {
                if let Some(on_progress) = &on_progress {
                    let score = metadata.best_score.unwrap_or(solverforge::HardSoftScore::ZERO);
                    on_progress.call1(py, (score.hard(), score.soft()))?;
                }
                last_best = Some(solution);
            }
            Some(SolverEvent::Completed { solution, .. }) => break solution,
            // Annulée/en échec SANS solution portée par l'événement (voir `SolverEvent` du crate) :
            // on retombe sur la dernière meilleure solution connue — même comportement que Timefold
            // (`solver.solve()` renvoie toujours la meilleure solution trouvée, même interrompue).
            Some(SolverEvent::Cancelled { .. }) => {
                break last_best.ok_or_else(|| PyRuntimeError::new_err(
                    "résolution annulée avant la moindre solution connue",
                ))?;
            }
            Some(SolverEvent::Failed { error, .. }) => return Err(PyRuntimeError::new_err(error)),
            Some(_) => continue,
            None => break last_best.ok_or_else(|| PyRuntimeError::new_err(
                "le canal d'événements du solveur s'est fermé sans événement terminal",
            ))?,
        }
    };
    let _ = MANAGER.delete(job_id);

    let assignments = solution.courses.into_iter()
        .map(|c| (c.id, (c.timeslot_idx, c.week_type().to_string())))
        .collect();
    let score = solution.score.unwrap_or(solverforge::HardSoftScore::ZERO);
    Ok((score.hard(), score.soft(), assignments))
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
    m.add_function(wrap_pyfunction!(score_course_placement, m)?)?;
    m.add_function(wrap_pyfunction!(solve_course_placement, m)?)?;
    m.add_class::<SolveHandle>()?;
    Ok(())
}
