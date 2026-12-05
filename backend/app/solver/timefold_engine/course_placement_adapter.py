import threading
from dataclasses import asdict
from typing import Optional

from sqlalchemy.orm import Session
from timefold.solver import SolverFactory, SolutionManager
from timefold.solver.config import SolverConfig, SolverConfigOverride, ScoreDirectorFactoryConfig, EnvironmentMode

from backend.app.models.timeslot import Timeslot
from backend.app.models.course import Course
from backend.app.solver.course_placement_common import gather_course_placement_data
from backend.app.solver.engine_protocol import SolverEngine, TerminationPolicy
from backend.app.solver.timefold_engine._termination import to_timefold_termination_config
from backend.app.solver.timefold_engine.constraints import (
    PlanningTeacher,
    PlanningNonTeachingStaff,
    PlanningDivision,
    PlanningTimeslot,
    PlanningCourse,
    PlanningClassPartLink,
    PlanningPreference,
    PlanningResourceConstraint,
    PlanningCourseToCourseConstraint,
    PlanningGroupDemand,
    PlanningTimetable,
    define_constraints,
)


def _build_course_placement_problem(db: Session, school_id: Optional[int] = None) -> PlanningTimetable:
    """
    Domaine COURSE_PLACEMENT (voir plan salles §2) : ne résout que timeslot/week_type. La salle
    n'est pas une PlanningVariable ; elle devient une ressource contrainte via
    PlanningCourse.leaf_classroom_ids (salle-feuille précise) et PlanningGroupDemand (besoin de
    groupe).

    Toute la lecture SQLAlchemy et les règles métier vivent dans `gather_course_placement_data`
    (course_placement_common.py, zéro import Timefold — plan_migration_multi_solver.md §2.1) ;
    cette fonction ne fait plus qu'une conversion champ à champ, strictement mécanique, des DTOs
    neutres vers les types Timefold — aucune règle métier nouvelle ici.
    """
    data = gather_course_placement_data(db, school_id)

    teachers_map = {t.id: PlanningTeacher(t.id, t.name) for t in data.teachers}
    non_teaching_staffs_map = {s.id: PlanningNonTeachingStaff(s.id, s.first_name, s.last_name) for s in data.non_teaching_staffs}
    divisions_map = {d.id: PlanningDivision(
        id=d.id,
        name=d.name,
        max_pedagogic_weight_per_day=d.max_pedagogic_weight_per_day,
        max_pedagogic_weight_per_morning=d.max_pedagogic_weight_per_morning,
        max_pedagogic_weight_per_afternoon=d.max_pedagogic_weight_per_afternoon,
    ) for d in data.divisions}
    timeslots_map = {t.id: PlanningTimeslot(
        t.id, t.day_of_week, t.minutes_from_midnight, t.absolute_end_of_day,
        t.noon_boundary_minutes, t.morning_break_minutes, t.afternoon_break_minutes,
    ) for t in data.timeslots}

    courses_list = [
        PlanningCourse(
            id=c.id,
            subject_id=c.subject_id,
            teachers=[teachers_map[tid] for tid in c.teacher_ids if tid in teachers_map],
            non_teaching_staffs=[non_teaching_staffs_map[sid] for sid in c.non_teaching_staff_ids if sid in non_teaching_staffs_map],
            divisions=[divisions_map[did] for did in c.division_ids if did in divisions_map],
            timeslot=timeslots_map.get(c.timeslot_id) if c.timeslot_id else None,
            leaf_classroom_ids=c.leaf_classroom_ids,
            is_pinned=c.is_pinned,
            forbid_break_overlap=c.forbid_break_overlap,
            original_timeslot_id=c.original_timeslot_id,
            parent_id=c.parent_id,
            pedagogic_weight_total=c.pedagogic_weight_total,
            week_type=c.week_type,
            week_type_range=c.week_type_range,
            class_part_ids=c.class_part_ids,
            all_division_ids=c.all_division_ids,
            is_full_class=c.is_full_class,
            period_ids=c.period_ids,
            period_mask=c.period_mask,
            duration_minutes=c.duration_minutes,
        )
        for c in data.courses
    ]

    return PlanningTimetable(
        teachers=list(teachers_map.values()),
        non_teaching_staffs=list(non_teaching_staffs_map.values()),
        divisions=list(divisions_map.values()),
        timeslots=list(timeslots_map.values()),
        courses=courses_list,
        class_part_links=[PlanningClassPartLink(l.class_part_a_id, l.class_part_b_id) for l in data.class_part_links],
        preferences=[PlanningPreference(
            id=p.id, resource_type=p.resource_type, resource_id=p.resource_id,
            timeslot_id=p.timeslot_id, preference_level=p.preference_level,
            week_type=p.week_type, period_ids=p.period_ids, period_mask=p.period_mask,
        ) for p in data.preferences],
        resource_constraints=[PlanningResourceConstraint(**asdict(rc)) for rc in data.resource_constraints],
        course_to_course_constraints=[PlanningCourseToCourseConstraint(**asdict(cc)) for cc in data.course_to_course_constraints],
        group_demands=[PlanningGroupDemand(
            course_id=g.course_id, demand_key=g.demand_key, group_id=g.group_id,
            needed_count=g.needed_count, group_leaf_ids=g.group_leaf_ids,
        ) for g in data.group_demands],
        score=None,
    )

# Cache process-vie du SolverFactory (voir java_heatmap_hook/README.md § 5.1) : SolverFactory.
# create() traduit le bytecode Python de constraints.py/PlanningCourse en classes JVM — un coût
# mesuré ~0.6-0.9s, indépendant des données, qui ne dépend QUE du code source (constraints.py,
# domain.py), jamais rebuilt tant que le process tourne. Aucun termination_config n'est baké ici :
# les limites de temps du solveur (settings.SOLVER_*, y compris les overrides de test) doivent
# rester dynamiques — passées via solver_config_override à build_solver() (voir _run_solve
# ci-dessous), sans jamais retraduire le bytecode. Double-checked locking : plusieurs threads
# peuvent appeler _get_solver_factory() concurremment (solve async + heatmap), on ne veut
# construire qu'une seule fois.
#
# Volontairement privé à ce fichier — PAS exposé dans le SolverEngine (voir engine_protocol.py) :
# SolverForge, en Rust compilé nativement, n'a probablement aucun équivalent à cacher (voir
# plan_migration_multi_solver.md, annexe) — sa liaison aux contraintes se fait par monomorphisation
# à la compilation du crate, jamais à l'exécution.
_SOLVER_FACTORY_CACHE = None
_SOLVER_FACTORY_LOCK = threading.Lock()


def _get_solver_factory():
    global _SOLVER_FACTORY_CACHE
    if _SOLVER_FACTORY_CACHE is None:
        with _SOLVER_FACTORY_LOCK:
            if _SOLVER_FACTORY_CACHE is None:
                solver_config = SolverConfig(
                    environment_mode=EnvironmentMode.NO_ASSERT,
                    solution_class=PlanningTimetable,
                    entity_class_list=[PlanningCourse],
                    score_director_factory_config=ScoreDirectorFactoryConfig(
                        constraint_provider_function=define_constraints
                    ),
                )
                _SOLVER_FACTORY_CACHE = SolverFactory.create(solver_config)
    return _SOLVER_FACTORY_CACHE


def _write_back_course_placement(db, school_id, solution):
    """Écrit le résultat d'un solve COURSE_PLACEMENT (timeslot + week_type) en base.

    ATTENTION ARCHITECTURE : Le solveur n'appelle JAMAIS la méthode Course.update() du CRUDMixin
    pour des raisons de performances (éviter de déclencher des milliers de validations Pydantic/
    Python). Il assigne directement les attributs (Direct Attribute Assignment) et laisse
    l'appelant faire le commit. CONSÉQUENCE : Toute règle métier vérifiée dans
    `Course.validate_placement_conflicts()` (ex: débordement de grille) DOIT obligatoirement être
    dupliquée en tant que contrainte Timefold dans `constraints.py`, sinon l'IA contournera la
    sécurité lors de la sauvegarde. Ne fait PAS le commit — à la charge de l'appelant.
    """
    for pc in solution.courses:
        db_course = db.get(Course, pc.id)
        if not db_course:
            continue
        # Filet de sécurité (US2, multi-établissement) : un cours d'une autre école que
        # celle demandée est déjà épinglé (donc jamais réellement déplacé, voir
        # _build_course_placement_problem) — mais on n'écrit quand même jamais son résultat en
        # retour, pour ne dépendre d'aucune garantie interne au solveur pour protéger les
        # données d'une école qu'on n'est pas censé modifier.
        if school_id is not None and db_course.school_id != school_id:
            continue
        db_course._via_crud_mixin_update = True
        db_course.timeslot_id = pc.timeslot.id if pc.timeslot else None
        # week_type_before : capturé AVANT l'écriture ci-dessous, pour pouvoir détecter
        # une résolution/permutation réelle (Q->A/B ou A<->B) et déclencher la cascade
        # aux enfants d'un cours composé (voir plus bas) — sans quoi on écraserait la
        # référence nécessaire à la comparaison. Pour un cours en W, pc.week_type_range
        # n'a jamais eu qu'une seule valeur légale (voir _build_course_placement_problem), donc
        # pc.week_type est structurellement resté égal à sa valeur d'entrée : l'écriture
        # est un no-op sans risque dans ce cas.
        week_type_before = db_course.week_type.value
        db_course.week_type = pc.week_type
        # Salle : plus écrite ici — COURSE_PLACEMENT ne résout plus que timeslot/
        # week_type (voir plan salles §2). L'attribution des salles précises est du
        # ressort du domaine CLASSROOM_ASSIGNMENT (classroom_assignment_adapter.py).
        if db_course.is_composed:
            # Synchroniser le timeslot de chaque cours enfant par rapport au parent
            from backend.app.models.timeslot import Timeslot
            parent_ts = db.get(Timeslot, db_course.timeslot_id) if db_course.timeslot_id else None
            # Cascade du week_type aux enfants : seulement si le solveur a réellement
            # changé le week_type du parent pendant le solving (Q->A, Q->B, ou A<->B —
            # peu importe lequel, il suffit de comparer à la valeur d'avant solve) — pas
            # à chaque solve, sinon un cours composé stable (resté sur sa lettre) verrait
            # ses enfants réécrits sans raison. Sûr car _sync_parent_week_type garantit
            # qu'un parent affichant une valeur singleton (A/B/Q) avant résolution la
            # partageait avec 100% de ses enfants (voir attribution_week_type_auto.md,
            # Échange 18/19/20) : reporter la même lettre à tous, sans distinction, est
            # donc toujours correct ici.
            week_type_changed = pc.week_type != week_type_before
            for child in db_course.children:
                child._via_crud_mixin_update = True
                if parent_ts:
                    child.timeslot_id = parent_ts.get_offset_timeslot(db, child.parent_timeslot_offset)
                else:
                    child.timeslot_id = None
                if week_type_changed:
                    child.week_type = pc.week_type
                child.recompute_status()

        db_course.recompute_status()


def _run_solve(problem, policy: TerminationPolicy, on_progress, on_started):
    """
    Implémentation Timefold du contrat `SolverEngine.run_solve` (engine_protocol.py) : construit
    le solveur avec le `TerminationConfig` traduit de `policy`, remonte le solveur lui-même comme
    handle annulable via `on_started` (expose déjà `.terminate_early()`, voir
    solver_orchestration.SolverState.stop_solving) AVANT l'appel bloquant, branche le listener de
    progression, puis résout.

    Même mise en garde que pour explain_timetable_score/calculate_course_heatmap ci-dessous : ne
    jamais lire les champs des entités de `event.new_best_solution`, seul `event.new_best_score`
    est sûr (limitation connue du paquet timefold 1.24.0b0 installé).
    """
    solver_factory = _get_solver_factory()
    solver = solver_factory.build_solver(solver_config_override=SolverConfigOverride(
        termination_config=to_timefold_termination_config(policy),
    ))
    on_started(solver)

    def _on_best_solution_changed(event):
        score = event.new_best_score
        on_progress(
            score.hard_score if hasattr(score, 'hard_score') else 0,
            score.soft_score if hasattr(score, 'soft_score') else 0,
        )

    solver.add_event_listener(_on_best_solution_changed)
    return solver.solve(problem)


def explain_timetable_score(db: Session, school_id: Optional[int] = None) -> dict:
    problem = _build_course_placement_problem(db, school_id)
    solver_factory = _get_solver_factory()
    solution_manager = SolutionManager.create(solver_factory)
    score_explanation = solution_manager.explain(problem)
    score = score_explanation.score

    matches_detail = {}
    for cmt in score_explanation.constraint_match_total_map.values():
        matches_detail[cmt.constraint_ref.constraint_name] = {
            "hard": cmt.score.hard_score if hasattr(cmt.score, 'hard_score') else 0,
            "soft": cmt.score.soft_score if hasattr(cmt.score, 'soft_score') else 0,
            "count": len(cmt.constraint_match_set)
        }

    # Calcul d'un score soft épuré de la pénalité artificielle d'Overconstrained Planning
    original_soft_score = score.soft_score if score else 0
    unassigned_constraint_name = "Pénaliser les cours non assignés (Overconstrained Planning)"
    unassigned_soft_impact = 0
    if unassigned_constraint_name in matches_detail:
        unassigned_soft_impact = matches_detail[unassigned_constraint_name]["soft"]

    clean_soft_score = original_soft_score - unassigned_soft_impact

    return {
        "hard_score": score.hard_score if score else 0,
        "soft_score": clean_soft_score,
        "summary": score_explanation.summary,
        "matches": matches_detail
    }


def calculate_course_heatmap(db: Session, course_id: int, school_id: Optional[int] = None) -> dict:
    """
    ⚠️ Ne passe JAMAIS par `_SOLVE_SEMAPHORE`/la file d'attente (voir architecture.md, "Concurrence
    des résolutions") — délibéré, pas un oubli. La heatmap n'exécute aucune résolution complète
    (jamais `solver.solve()`, jamais de phase de recherche locale) : elle appelle directement
    `HeatmapEvaluator.calculateIsofunctionalHeatmap` sur le `ScoreDirectorFactory`, un simple calcul
    de score répété sur chaque créneau candidat — nettement moins coûteux en CPU qu'une résolution
    complète, et surtout SYNCHRONE dans le thread de la requête HTTP elle-même (pas de thread
    d'arrière-plan comme les résolutions elles-mêmes) : la mettre derrière la même file d'attente
    qu'un solve de plusieurs minutes la ferait attendre potentiellement aussi longtemps, alors
    qu'elle doit rester réactive (l'IHM l'appelle en direct au survol/à la sélection d'un cours).
    Reste néanmoins soumise à la contention CPU RÉELLE d'un solve concurrent en cours sur une AUTRE
    base (même JVM partagée par tout le process, voir §9.F/G) — ralentie, jamais mise en attente.
    """
    problem = _build_course_placement_problem(db, school_id)
    solver_factory = _get_solver_factory()

    # --- EXPERIMENTAL JAVA HOOK ---
    import sys
    import os
    # 4 niveaux (backend/app/solver/timefold_engine/ -> racine du repo) : un de plus que l'ancien
    # emplacement (backend/app/solver/), suite au déplacement de ce fichier dans timefold_engine/
    # (voir plan_migration_multi_solver.md §1.B/1.E).
    sys.path.append(os.path.abspath(os.path.join(os.path.dirname(__file__), "../../../../")))

    try:
        from backend.app.solver.timefold_engine.java_heatmap_hook.heatmap_proxy import calculate_heatmap_java
        return calculate_heatmap_java(problem, solver_factory, course_id)
    except Exception as e:
        import traceback
        return {"error": str(e), "traceback": traceback.format_exc()}
    # ------------------------------


# SolverEngine (engine_protocol.py) pour le domaine COURSE_PLACEMENT, implémentation Timefold —
# consommé par course_placement_solver.py et optimize_pipeline_solver.py via leur propre registre
# {"timefold": TIMEFOLD_COURSE_PLACEMENT, "solverforge": ...} (voir solver_orchestration.py,
# principe d'injection de dépendance : ni ce fichier ni l'orchestrateur générique ne choisissent
# le moteur, seuls les fichiers d'entrée le font).
TIMEFOLD_COURSE_PLACEMENT = SolverEngine(
    build_problem=_build_course_placement_problem,
    run_solve=_run_solve,
    write_back=_write_back_course_placement,
    explain=explain_timetable_score,
    compute_heatmap=calculate_course_heatmap,
)
