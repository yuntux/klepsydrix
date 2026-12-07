//! Test autonome de la vraie résolution CLASSROOM_ASSIGNMENT (plan_migration_multi_solver.md
//! §2.1.b) — voir `course_placement::solve_tests` pour la démarche complète (même motif : isoler
//! l'API `SolverManager` elle-même avant le pont PyO3/Python). `cargo test` SANS `--release` fait
//! planter ce test par stack overflow pour la MÊME raison que côté COURSE_PLACEMENT (voir son
//! commentaire) — ce domaine n'a pas la famille `teacher_max_hours_*` elle-même, mais le même
//! risque générique (jointures de flux de contraintes fortement génériques, non optimisées) ;
//! `ensure_large_stack_rayon_pool` (appelée ci-dessous) couvre les deux domaines via le MÊME pool
//! `rayon` global process-wide.

use solverforge::SolverEvent;

use crate::classroom_assignment::{Classroom, RoomAssignment, Schedule, MANAGER};

fn minimal_classroom(id: usize) -> Classroom {
    Classroom { id, capacity: None }
}

fn minimal_unplaced_assignment(id: usize, candidate_classroom_idxs: Vec<usize>) -> RoomAssignment {
    RoomAssignment {
        id,
        day_of_week: 1,
        minutes_from_midnight: 480,
        duration_minutes: 60,
        week_type: "W".to_string(),
        period_mask: 0,
        timeslot_idx: 0,
        teacher_preferred_classroom_ids: vec![],
        division_preferred_classroom_ids: vec![],
        effective_headcount: None,
        teacher_ids: vec![],
        division_ids: vec![],
        candidate_classroom_idxs,
        classroom_idx: None,
    }
}

/// Vérifie que `MANAGER.solve(...)` résout réellement un problème trivial (une seule affectation
/// de salle non résolue, une seule salle candidate, aucune contrainte dure active) jusqu'à une
/// solution FAISABLE — `best_score_feasible = true` doit arrêter la résolution dès que
/// `unassigned_room_assignment_penalty` cesse de s'appliquer.
#[test]
fn solve_assigns_an_unplaced_room_assignment_to_a_feasible_classroom() {
    crate::ensure_large_stack_rayon_pool();

    let schedule = Schedule {
        classrooms: vec![minimal_classroom(0)],
        fixed_bookings: vec![],
        preferences: vec![],
        optimization_settings: vec![],
        assignments: vec![minimal_unplaced_assignment(1, vec![0])],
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

    assert_eq!(solution.assignments.len(), 1);
    assert!(
        solution.assignments[0].classroom_idx.is_some(),
        "l'affectation devrait être résolue — aucune contrainte dure ne s'y oppose dans ce problème trivial"
    );
    assert_eq!(solution.score.expect("la solution finale devrait être scorée").hard(), 0);
}

/// Vérifie que `room_conflict_between_assignments` est réellement appliquée par une vraie
/// résolution (pas seulement scorée) : deux affectations au MÊME créneau/jour/semaine, UNE SEULE
/// salle candidate pour chacune — le solveur ne peut pas les placer toutes les deux sans
/// conflit ; `unassigned_room_assignment_penalty` (ONE_HARD) coûte moins cher que le conflit
/// (`of_hard(1000)`), donc le meilleur score atteignable est de laisser l'une des deux non
/// résolue, jamais les deux en conflit sur la même salle.
#[test]
fn solve_prefers_leaving_one_assignment_unplaced_over_a_room_conflict() {
    crate::ensure_large_stack_rayon_pool();

    let a1 = minimal_unplaced_assignment(1, vec![0]);
    let a2 = minimal_unplaced_assignment(2, vec![0]);

    let schedule = Schedule {
        classrooms: vec![minimal_classroom(0)],
        fixed_bookings: vec![],
        preferences: vec![],
        optimization_settings: vec![],
        assignments: vec![a1, a2],
        spent_limit_seconds: 5,
        best_score_feasible: false,
        unimproved_spent_limit_seconds: Some(2),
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

    let hard = solution.score.expect("la solution finale devrait être scorée").hard();
    assert_eq!(hard, -1, "une seule affectation non résolue (ONE_HARD) devrait rester le meilleur score atteignable");
    let resolved_count = solution.assignments.iter().filter(|a| a.classroom_idx.is_some()).count();
    assert_eq!(resolved_count, 1);
}

/// **DIAGNOSTIC** (plan_migration_multi_solver.md §3.1) — `unimproved_spent_limit_seconds` posé
/// au niveau solveur (`classroom_assignment_solver_config`) n'avait AUCUN effet avant le correctif
/// `config.phases` explicite ci-dessus : le profil "model-aware" par défaut (déclenché par
/// `config.phases` vide) pose toujours `phase_termination: None` sur sa phase de recherche locale
/// implicite (`runtime/compiler/executor/runner/lowering.rs::lower_default_runtime`), donc le
/// `TerminationConfig` solveur-global n'est jamais relu pour ce champ précis. Confirmé
/// empiriquement avant correctif : `unimproved_spent_limit_seconds=1` avec `spent_limit_seconds=5`
/// consommait TOUJOURS les 5s pleines. Ce test fixe cette régression : un seul cours déjà
/// trivialement résolvable (aucun conflit), donc le score plafonne dès la construction — la
/// résolution doit s'arrêter bien avant le budget complet grâce à `unimproved_spent_limit_seconds`,
/// pas y passer tout le temps alloué (marge large : `spent_limit_seconds=20` vs un seuil de
/// non-amélioration de 1s, le test échouerait si la résolution consommait plus que quelques
/// secondes).
#[test]
fn solve_stops_early_on_unimproved_time_limit_instead_of_running_the_full_budget() {
    crate::ensure_large_stack_rayon_pool();

    let schedule = Schedule {
        classrooms: vec![minimal_classroom(0)],
        fixed_bookings: vec![],
        preferences: vec![],
        optimization_settings: vec![],
        assignments: vec![minimal_unplaced_assignment(1, vec![0])],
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
        elapsed < std::time::Duration::from_secs(10),
        "unimproved_spent_limit_seconds=1 aurait dû arrêter la résolution bien avant le budget \
         de 20s (régression : le profil par défaut ignore cette limite, voir le commentaire de ce \
         test) — temps mesuré : {elapsed:?}"
    );
}
