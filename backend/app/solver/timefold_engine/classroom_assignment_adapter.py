"""
Construction du problème, write-back, cache de SolverFactory et SolverEngine Timefold
(engine_protocol.py) pour le domaine CLASSROOM_ASSIGNMENT (voir plan salles §3.4). Séparé de
course_placement_adapter.py (COURSE_PLACEMENT) — même raisonnement de séparation que
constraints.py/room_constraints.py.
"""
import threading
from typing import Optional
from sqlalchemy.orm import Session
from timefold.solver import SolverFactory
from timefold.solver.config import SolverConfig, SolverConfigOverride, ScoreDirectorFactoryConfig, EnvironmentMode

from backend.app.models.course_classroom_requirement import CourseClassroomRequirement
from backend.app.solver.classroom_assignment_common import gather_classroom_assignment_data
from backend.app.solver.engine_protocol import SolverEngine, TerminationPolicy
from backend.app.solver.timefold_engine._termination import to_timefold_termination_config
from backend.app.solver.timefold_engine.constraints import PlanningClassroom, PlanningPreference
from backend.app.solver.timefold_engine.room_constraints import (
    PlanningRoomAssignment,
    PlanningFixedRoomBooking,
    PlanningRoomOptimizationSettings,
    PlanningRoomTimetable,
    define_room_constraints,
)

_ROOM_SOLVER_FACTORY_CACHE = None
_ROOM_SOLVER_FACTORY_LOCK = threading.Lock()


def _get_classroom_assignment_solver_factory():
    global _ROOM_SOLVER_FACTORY_CACHE
    if _ROOM_SOLVER_FACTORY_CACHE is None:
        with _ROOM_SOLVER_FACTORY_LOCK:
            if _ROOM_SOLVER_FACTORY_CACHE is None:
                solver_config = SolverConfig(
                    environment_mode=EnvironmentMode.NO_ASSERT,
                    solution_class=PlanningRoomTimetable,
                    entity_class_list=[PlanningRoomAssignment],
                    score_director_factory_config=ScoreDirectorFactoryConfig(
                        constraint_provider_function=define_room_constraints
                    ),
                )
                _ROOM_SOLVER_FACTORY_CACHE = SolverFactory.create(solver_config)
    return _ROOM_SOLVER_FACTORY_CACHE


def _build_classroom_assignment_problem(
    db: Session, school_id: Optional[int] = None, optimize_target: str = "TEACHER"
) -> PlanningRoomTimetable:
    """
    Construit le problème CLASSROOM_ASSIGNMENT. Toute la lecture SQLAlchemy et les règles métier
    vivent dans `gather_classroom_assignment_data` (classroom_assignment_common.py, zéro import
    Timefold — plan_migration_multi_solver.md §2.1.a) ; cette fonction ne fait plus qu'une
    conversion champ à champ, strictement mécanique, des DTOs neutres vers les types Timefold —
    aucune règle métier nouvelle ici.

    optimize_target ("TEACHER" ou "DIVISION") : axe choisi par l'utilisateur dans le wizard
    "Attribuer les salles" pour la continuité de salle (voir room_constraints.py) — reçoit un
    poids ×10 par rapport à l'autre axe.
    """
    data = gather_classroom_assignment_data(db, school_id, optimize_target)

    classrooms_map = {c.id: PlanningClassroom(id=c.id, name=c.name, capacity=c.capacity) for c in data.classrooms}

    assignments = [
        PlanningRoomAssignment(
            id=a.id,
            course_id=a.course_id,
            day_of_week=a.day_of_week,
            minutes_from_midnight=a.minutes_from_midnight,
            duration_minutes=a.duration_minutes,
            week_type=a.week_type,
            period_mask=a.period_mask,
            timeslot_id=a.timeslot_id,
            teacher_ids=a.teacher_ids,
            division_ids=a.division_ids,
            teacher_preferred_classroom_ids=a.teacher_preferred_classroom_ids,
            division_preferred_classroom_ids=a.division_preferred_classroom_ids,
            effective_headcount=a.effective_headcount,
            candidate_classrooms=[classrooms_map[cid] for cid in a.candidate_classroom_ids],
        )
        for a in data.assignments
    ]

    fixed_bookings = [
        PlanningFixedRoomBooking(
            classroom_id=b.classroom_id,
            day_of_week=b.day_of_week,
            minutes_from_midnight=b.minutes_from_midnight,
            duration_minutes=b.duration_minutes,
            week_type=b.week_type,
            period_mask=b.period_mask,
            teacher_ids=b.teacher_ids,
            division_ids=b.division_ids,
        )
        for b in data.fixed_bookings
    ]

    preferences_list = [
        PlanningPreference(
            id=p.id,
            resource_type=p.resource_type,
            resource_id=p.resource_id,
            timeslot_id=p.timeslot_id,
            preference_level=p.preference_level,
            week_type=p.week_type,
            period_ids=p.period_ids,
            period_mask=p.period_mask,
        )
        for p in data.preferences
    ]

    optimization_settings = [PlanningRoomOptimizationSettings(optimize_target=data.optimize_target)]
    assert len(optimization_settings) == 1

    return PlanningRoomTimetable(
        classrooms=list(classrooms_map.values()),
        fixed_bookings=fixed_bookings,
        preferences=preferences_list,
        optimization_settings=optimization_settings,
        assignments=assignments,
        score=None,
    )


def _write_back_classroom_assignment(db, solution):
    """Écrit le résultat d'un solve CLASSROOM_ASSIGNMENT en base — mécanisme de sortie de domaine
    (Option 1, décidée en amont) : chaque PlanningRoomAssignment résolue passe par
    CourseClassroomRequirement.create()/update() (CRUDMixin normal, PAS une écriture directe) pour
    que la cascade de décrémentation (§1.5) se déclenche naturellement. Ne fait PAS le commit — à
    la charge de l'appelant.

    Toujours une scission (jamais de transformation en place) : classroom_id est immuable après
    création (voir CourseClassroomRequirement._validate_classroom_id_immutable) — une ligne de
    groupe résolue devient donc systématiquement une NOUVELLE ligne précise à quantity=1, la ligne
    d'origine étant décrémentée (ou supprimée si elle tombe à 0). `_skip_ancestor_decrement=True`
    sur la nouvelle ligne : cette unité de besoin a déjà été décomptée auprès d'un éventuel ancêtre
    au moment de la création de la ligne d'origine (voir _cascade_decrement_parent_group_line) —
    la recompter ici la compterait deux fois pour un seul besoin réel (bug confirmé, corrigé ici)."""
    for assignment in solution.assignments:
        if assignment.classroom is None:
            continue
        req_id = assignment.id // 100
        req = db.get(CourseClassroomRequirement, req_id)
        if req is None:
            continue  # ligne déjà transformée lors d'une itération précédente
        CourseClassroomRequirement.create(db, {
            "course_id": req.course_id,
            "classroom_id": assignment.classroom.id,
            "quantity": 1,
            "_skip_ancestor_decrement": True,
        })
        if req.quantity > 1:
            req.update(db, {"quantity": req.quantity - 1})
        else:
            req.delete(db)


def solve_classroom_assignment(
    db: Session,
    school_id: Optional[int] = None,
    termination_config_override=None,
    optimize_target: str = "TEACHER",
):
    """
    Résout CLASSROOM_ASSIGNMENT et écrit le résultat en base. Write-back = mécanisme de sortie de
    domaine (Option 1, décidée en amont) : chaque PlanningRoomAssignment résolue passe par
    CourseClassroomRequirement.create() (CRUDMixin normal, PAS une écriture directe) pour que la
    cascade de décrémentation (§1.5) se déclenche naturellement — le volume ici est celui des
    cours porteurs d'une exigence de groupe, pas la totalité des cours de l'établissement comme
    pour le write-back COURSE_PLACEMENT, d'où ce choix (voir plan salles §1.5, point de
    vigilance).

    NOTE D'ORCHESTRATION : cette fonction ne gère ni le sémaphore/la file (SolverState), ni le
    mode exclusif, ni le threading arrière-plan — l'orchestration de production
    (classroom_assignment_solver.start_classroom_assignment_async,
    optimize_pipeline_solver.start_optimize_pipeline_async) réutilise ses briques séparément
    (_build_classroom_assignment_problem/TIMEFOLD_CLASSROOM_ASSIGNMENT.run_solve/
    _write_back_classroom_assignment) via solver_orchestration._run_job_phases, pas cette
    fonction telle quelle. Reste le point d'entrée le plus direct pour tester ce domaine
    indépendamment de l'orchestration (voir test_solver.py).
    """
    from timefold.solver.config import SolverConfigOverride, TerminationConfig, Duration
    from backend.app.core.config import settings

    problem = _build_classroom_assignment_problem(db, school_id, optimize_target)
    solver_factory = _get_classroom_assignment_solver_factory()

    override = termination_config_override or SolverConfigOverride(
        termination_config=TerminationConfig(
            spent_limit=Duration(seconds=settings.SOLVER_TIME_LIMIT_SECONDS),
            unimproved_spent_limit=Duration(seconds=settings.SOLVER_UNIMPROVED_TIME_LIMIT_SECONDS),
        )
    )
    solver = solver_factory.build_solver(solver_config_override=override)
    solution = solver.solve(problem)

    _write_back_classroom_assignment(db, solution)

    return solution


def _run_solve(problem, policy: TerminationPolicy, on_progress, on_started):
    """
    Implémentation Timefold du contrat `SolverEngine.run_solve` (engine_protocol.py) pour le
    domaine CLASSROOM_ASSIGNMENT — même structure que
    course_placement_adapter._run_solve (handle remonté via `on_started` avant l'appel bloquant,
    listener de progression, puis résolution). `best_score_feasible` n'est jamais utilisé pour ce
    domaine aujourd'hui (voir classroom_assignment_solver.py/optimize_pipeline_solver.py), mais la
    traduction (to_timefold_termination_config) reste générique au cas où."""
    solver_factory = _get_classroom_assignment_solver_factory()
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


# SolverEngine (engine_protocol.py) pour le domaine CLASSROOM_ASSIGNMENT, implémentation Timefold
# — consommé par classroom_assignment_solver.py et optimize_pipeline_solver.py via leur propre
# registre {"timefold": TIMEFOLD_CLASSROOM_ASSIGNMENT, "solverforge": ...}. Ni explain ni
# compute_heatmap : CLASSROOM_ASSIGNMENT n'a aucun des deux (voir engine_protocol.py).
TIMEFOLD_CLASSROOM_ASSIGNMENT = SolverEngine(
    build_problem=_build_classroom_assignment_problem,
    run_solve=_run_solve,
    write_back=lambda db, school_id, solution: _write_back_classroom_assignment(db, solution),
)
