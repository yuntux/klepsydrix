//! Test autonome de la vraie résolution (plan_migration_multi_solver.md §2.1.b) — AVANT tout
//! câblage PyO3/Python, pour isoler les deux risques indépendamment : d'abord l'API `SolverManager`
//! elle-même (jamais utilisée ailleurs dans ce portage, seul `analyze()` l'était), PUIS le pont
//! GIL/callbacks côté `klepsydrix_solver_py` (§2.1.b, étape suivante).
//!
//! **`cargo test` SANS `--release` fait planter ce test par stack overflow** (`thread '<unknown>'
//! has overflowed its stack`) — pas un bug de ce test ni du portage : le crate `solverforge` lance
//! la résolution réelle sur un thread `rayon::spawn` (voir `SolverManager::submit`), et le code
//! fortement générique des flux de contraintes (types `Pair<Pair<...>>` imbriqués, voir `constraints
//! .rs`) génère des frames de pile énormes en mode NON optimisé — `analyze()` (scoring pur, utilisé
//! jusqu'ici par tous les tests `*_matches_rust_port`) ne les traverse qu'une fois par appel, jamais
//! assez pour dépasser la pile par défaut, mais une VRAIE résolution locale-search en fait des
//! milliers d'itérations. Confirmé empiriquement : `cargo test --release` passe sans ajuster quoi
//! que ce soit (`CARGO_PROFILE_DEV_DEBUG=0` seul, qui ne retire que les SYMBOLES de debug, ne suffit
//! PAS — il faut l'optimisation elle-même). Implication pour la suite : `klepsydrix_solver_py` devra
//! être installé via `maturin develop --release` (pas l'invocation debug habituelle, voir la mémoire
//! `feedback_rust_build_invocation.md`) dès que `solve_course_placement` existe, et c'est d'ailleurs
//! ce qu'on veut de toute façon pour les performances réelles d'une résolution (pas pour le scoring
//! ponctuel de `score_course_placement`, qui peut rester construit en debug).

use solverforge::SolverEvent;

use crate::course_placement::{Course, Schedule, Teacher, Timeslot, MANAGER};

fn minimal_timeslot(index: usize, day_of_week: i64, minutes_from_midnight: i64) -> Timeslot {
    Timeslot {
        index, day_of_week, minutes_from_midnight,
        absolute_end_of_day: 1440, noon_boundary_minutes: 720,
        morning_break_minutes: None, afternoon_break_minutes: None,
    }
}

fn minimal_course(id: usize, timeslot_idx: Option<usize>) -> Course {
    Course {
        id, parent_id: None, subject_id: None, duration_minutes: 60, period_mask: 0,
        // Plage à une seule valeur ("W") — rien à résoudre ici, ce test porte sur `timeslot_idx`
        // (voir `domain.rs::Course::week_type_range` pour la convention complète).
        week_type_range: vec!["W".to_string()], week_type_choices: vec![0], week_type_choice_idx: Some(0),
        teacher_ids: vec![], non_teaching_staff_ids: vec![],
        division_ids: vec![], all_division_ids: vec![], leaf_classroom_ids: vec![],
        class_part_ids: vec![], is_full_class: false, forbid_break_overlap: false,
        pedagogic_weight_total_x10: 0, original_timeslot_idx: timeslot_idx, timeslot_idx,
    }
}

/// Vérifie que `MANAGER.solve(...)` résout réellement un problème trivial (un seul cours non
/// placé, deux créneaux candidats, aucune contrainte dure active) jusqu'à une solution FAISABLE —
/// `best_score_feasible = true` doit donc arrêter la résolution dès que `penalize_unassigned_
/// course` cesse de s'appliquer (le cours est placé), sans attendre `spent_limit_seconds`.
#[test]
fn solve_assigns_an_unplaced_course_to_a_feasible_timeslot() {
    crate::ensure_large_stack_rayon_pool();
    let schedule = Schedule {
        timeslots: vec![minimal_timeslot(0, 1, 480), minimal_timeslot(1, 2, 480)],
        preferences: vec![],
        class_part_links: vec![],
        teachers: vec![],
        divisions: vec![],
        resource_constraints: vec![],
        course_to_course_constraints: vec![],
        group_demands: vec![],
        courses: vec![minimal_course(1, None)],
        spent_limit_seconds: 5,
        best_score_feasible: true,
        unimproved_spent_limit_seconds: None,
        score: None,
    };

    let (job_id, mut receiver) = MANAGER.solve(schedule).expect("le job de résolution devrait démarrer");
    let solution = loop {
        match receiver.blocking_recv().expect("le solveur devrait émettre un événement terminal") {
            SolverEvent::Completed { solution, .. } => break solution,
            SolverEvent::Failed { error, .. } => panic!("la résolution a échoué : {error}"),
            _ => continue,
        }
    };
    MANAGER.delete(job_id).expect("un job terminal devrait pouvoir être supprimé");

    assert_eq!(solution.courses.len(), 1);
    assert!(
        solution.courses[0].timeslot_idx.is_some(),
        "le cours devrait être placé — aucune contrainte dure ne s'y oppose dans ce problème trivial"
    );
    assert_eq!(solution.score.expect("la solution finale devrait être scorée").hard(), 0);
}

/// Vérifie que `week_type_choice_idx` (plan_migration_multi_solver.md §2.1.b, découvert manquant
/// en préparant cette même étape — voir le commentaire de `domain.rs::Course::week_type_range`)
/// est une VRAIE variable de décision, pas une donnée figée : deux cours partagent le même
/// professeur et le même créneau — l'un fixé en semaine "A", l'autre "Q" (`week_type_choice_idx:
/// None`, plage `["A", "B"]`) doit être résolu par le solveur vers "B" pour éviter `teacher_
/// conflict` (A et B ne se chevauchent jamais, voir `weeks_overlap`). Si `week_type` était encore
/// traité comme figé (régression de ce changement), cette résolution resterait infaisable.
#[test]
fn solve_resolves_a_quinzaine_course_to_avoid_a_teacher_conflict() {
    crate::ensure_large_stack_rayon_pool();
    let fixed_on_a = Course {
        week_type_range: vec!["A".to_string()], week_type_choices: vec![0], week_type_choice_idx: Some(0),
        teacher_ids: vec![42],
        ..minimal_course(1, Some(0))
    };
    let quinzaine = Course {
        week_type_range: vec!["A".to_string(), "B".to_string()], week_type_choices: vec![0, 1], week_type_choice_idx: None,
        teacher_ids: vec![42],
        ..minimal_course(2, Some(0))
    };

    let schedule = Schedule {
        timeslots: vec![minimal_timeslot(0, 1, 480)],
        preferences: vec![],
        class_part_links: vec![],
        teachers: vec![],
        divisions: vec![],
        resource_constraints: vec![],
        course_to_course_constraints: vec![],
        group_demands: vec![],
        courses: vec![fixed_on_a, quinzaine],
        spent_limit_seconds: 5,
        best_score_feasible: true,
        unimproved_spent_limit_seconds: None,
        score: None,
    };

    let (job_id, mut receiver) = MANAGER.solve(schedule).expect("le job de résolution devrait démarrer");
    let solution = loop {
        match receiver.blocking_recv().expect("le solveur devrait émettre un événement terminal") {
            SolverEvent::Completed { solution, .. } => break solution,
            SolverEvent::Failed { error, .. } => panic!("la résolution a échoué : {error}"),
            _ => continue,
        }
    };
    MANAGER.delete(job_id).expect("un job terminal devrait pouvoir être supprimé");

    assert_eq!(
        solution.score.expect("la solution finale devrait être scorée").hard(), 0,
        "le cours Q aurait dû être résolu vers \"B\" pour rester faisable (même professeur, même créneau que le cours fixé en \"A\")"
    );
    let resolved = solution.courses.iter().find(|c| c.id == 2).unwrap();
    assert_eq!(resolved.week_type(), "B");
}

/// **DIAGNOSTIC** (plan_migration_multi_solver.md §2.1.b) — reproduction minimale, isolée par
/// bissection côté Python, d'un crash (`Segmentation fault`) rencontré en préparant l'adaptateur
/// `course_placement_adapter.py` : UN SEUL fait `Teacher`, UN SEUL cours non placé qui ne le
/// référence même pas (`teacher_ids: vec![]`), UN SEUL créneau — `MANAGER.solve(...)` plante,
/// alors que `analyze()` sur les MÊMES données calcule le score correctement (confirmé côté
/// Python). Commun aux 10 contraintes `teacher_max_hours_per_day/am/pm`/`teacher_only_one_half_
/// day_per_day`/`teacher_late_start_limit`/`teacher_early_end_limit`/`teacher_max_presence_days`/
/// `teacher_min_free_days`/`teacher_max_worked_am/pm` : `for_each(Schedule::teachers()).join(cours,
/// filtrage).join(créneaux, equal_on).join(ResourceConstraint, filtrage).group_by(...)` — jamais
/// exercé sous résolution incrémentale réelle avant maintenant (seulement `analyze()`, un calcul
/// figé, par les 62 tests différentiels).
///
/// Ce test vérifie l'hypothèse "pile par défaut du pool `rayon` global encore trop petite POUR CE
/// motif précis de jointures imbriquées, même en `--release`" — en pré-initialisant CE MÊME pool
/// global (celui que `SolverManager::submit` utilise paresseusement via `rayon::spawn`, voir son
/// commentaire de module plus haut) avec une pile nettement plus grande AVANT le `MANAGER.solve`.
/// Si ce test passe alors que le crash est confirmé reproductible sans cette pré-initialisation
/// (vérifié manuellement, pas automatisable ici puisqu'un crash de pile ABAT le process entier,
/// `catch_unwind` ne l'intercepte jamais), l'hypothèse est confirmée.
#[test]
fn solve_with_a_teacher_fact_and_unrelated_course_does_not_crash_with_a_larger_rayon_stack() {
    crate::ensure_large_stack_rayon_pool();

    let teacher_fact = Teacher { id: 1 };
    let unrelated_course = minimal_course(1, None); // `teacher_ids: vec![]` par défaut, voir plus haut.

    let schedule = Schedule {
        timeslots: vec![minimal_timeslot(0, 1, 480)],
        preferences: vec![],
        class_part_links: vec![],
        teachers: vec![teacher_fact],
        divisions: vec![],
        resource_constraints: vec![],
        course_to_course_constraints: vec![],
        group_demands: vec![],
        courses: vec![unrelated_course],
        spent_limit_seconds: 5,
        best_score_feasible: true,
        unimproved_spent_limit_seconds: None,
        score: None,
    };

    let (job_id, mut receiver) = MANAGER.solve(schedule).expect("le job de résolution devrait démarrer");
    let solution = loop {
        match receiver.blocking_recv().expect("le solveur devrait émettre un événement terminal") {
            SolverEvent::Completed { solution, .. } => break solution,
            SolverEvent::Failed { error, .. } => panic!("la résolution a échoué : {error}"),
            _ => continue,
        }
    };
    MANAGER.delete(job_id).expect("un job terminal devrait pouvoir être supprimé");
    assert_eq!(solution.courses.len(), 1);
}

/// **DIAGNOSTIC** (plan_migration_multi_solver.md §3.1, "Diagnostic approfondi") — reproduction
/// minimale du crash `best_score_feasible` : UN SEUL cours "Q" (`week_type_range = ["A", "B"]`,
/// `week_type_choice_idx: None`), AUCUN conflit actif (aucun autre cours, `teacher_ids: vec![]`) —
/// A et B scorent alors à égalité avec "non assigné", donc sous `ConstructionObligation::
/// PreserveUnassigned` (défaut du crate) la construction peut légitimement se terminer sans jamais
/// toucher cette variable, et `best_score_feasible` (`0hard/{i64::MIN}soft`) l'arrête dès que le
/// hard atteint 0 par ce biais — laissant `week_type_choice_idx` non assigné. AVANT le correctif
/// `allows_unassigned` sur `domain.rs::Course::week_type_choice_idx`, ceci faisait paniquer le
/// solveur («mandatory planning work incomplete»). Ce test vérifie que la résolution se termine
/// maintenant normalement, et que `week_type()` renvoie malgré tout une vraie valeur de la plage
/// légale (repli `week_type_range[0]`, jamais une valeur hors plage comme l'ancien `"W"` codé en
/// dur — invalide ici puisque `"W"` n'appartient pas à `week_type_range`).
#[test]
fn solve_resolves_an_unconflicted_quinzaine_course_without_crashing() {
    crate::ensure_large_stack_rayon_pool();
    let lone_quinzaine = Course {
        week_type_range: vec!["A".to_string(), "B".to_string()], week_type_choices: vec![0, 1], week_type_choice_idx: None,
        ..minimal_course(1, None)
    };

    let schedule = Schedule {
        timeslots: vec![minimal_timeslot(0, 1, 480)],
        preferences: vec![],
        class_part_links: vec![],
        teachers: vec![],
        divisions: vec![],
        resource_constraints: vec![],
        course_to_course_constraints: vec![],
        group_demands: vec![],
        courses: vec![lone_quinzaine],
        spent_limit_seconds: 5,
        best_score_feasible: true,
        unimproved_spent_limit_seconds: None,
        score: None,
    };

    let (job_id, mut receiver) = MANAGER.solve(schedule).expect("le job de résolution devrait démarrer");
    let solution = loop {
        match receiver.blocking_recv().expect("le solveur devrait émettre un événement terminal") {
            SolverEvent::Completed { solution, .. } => break solution,
            SolverEvent::Failed { error, .. } => panic!("la résolution a échoué : {error}"),
            _ => continue,
        }
    };
    MANAGER.delete(job_id).expect("un job terminal devrait pouvoir être supprimé");

    let resolved = solution.courses.iter().find(|c| c.id == 1).unwrap();
    assert!(
        resolved.week_type() == "A" || resolved.week_type() == "B",
        "week_type() devrait rester dans la plage légale du cours même si la variable est restée non assignée, trouvé {:?}",
        resolved.week_type()
    );
}

/// **DIAGNOSTIC** (plan_migration_multi_solver.md §3.1) — même motif que l'homologue
/// `classroom_assignment::solve_tests::solve_stops_early_on_unimproved_time_limit_instead_of_
/// running_the_full_budget`, mais pour COURSE_PLACEMENT, qui a DEUX variables scalaires
/// (`timeslot_idx` puis `week_type_choice_idx`) — voir le commentaire de `domain.rs::
/// course_placement_solver_config` pour le détail du correctif (deux phases de construction
/// explicitement ciblées, au lieu d'une seule implicite). Un seul cours déjà trivialement
/// résolvable (aucun conflit, `week_type_range` à une seule valeur donc rien à choisir sur cette
/// variable) : le score plafonne dès la construction, la résolution doit donc s'arrêter bien avant
/// le budget complet grâce à `unimproved_spent_limit_seconds`.
#[test]
fn solve_stops_early_on_unimproved_time_limit_for_course_placement() {
    crate::ensure_large_stack_rayon_pool();
    let schedule = Schedule {
        timeslots: vec![minimal_timeslot(0, 1, 480), minimal_timeslot(1, 2, 480)],
        preferences: vec![],
        class_part_links: vec![],
        teachers: vec![],
        divisions: vec![],
        resource_constraints: vec![],
        course_to_course_constraints: vec![],
        group_demands: vec![],
        courses: vec![minimal_course(1, None)],
        spent_limit_seconds: 20,
        best_score_feasible: false,
        unimproved_spent_limit_seconds: Some(1),
        score: None,
    };

    let start = std::time::Instant::now();
    let (job_id, mut receiver) = MANAGER.solve(schedule).expect("le job de résolution devrait démarrer");
    let solution = loop {
        match receiver.blocking_recv().expect("le solveur devrait émettre un événement terminal") {
            SolverEvent::Completed { solution, .. } => break solution,
            SolverEvent::Failed { error, .. } => panic!("la résolution a échoué : {error}"),
            _ => continue,
        }
    };
    let elapsed = start.elapsed();
    MANAGER.delete(job_id).expect("un job terminal devrait pouvoir être supprimé");

    assert_eq!(solution.score.expect("la solution finale devrait être scorée").hard(), 0);
    assert!(
        solution.courses[0].timeslot_idx.is_some(),
        "les deux phases de construction explicitement ciblées devraient quand même placer le cours"
    );
    assert!(
        elapsed < std::time::Duration::from_secs(10),
        "unimproved_spent_limit_seconds=1 aurait dû arrêter la résolution bien avant le budget \
         de 20s (régression : les phases explicites de course_placement_solver_config n'honorent \
         plus cette limite) — temps mesuré : {elapsed:?}"
    );
}
