import threading
from typing import Optional

from sqlalchemy import select

from backend.app.core.config import settings
from backend.app.core.database import DEFAULT_DB_NAME
from backend.app.models.course_classroom_requirement import CourseClassroomRequirement
from backend.app.solver.engine_protocol import TerminationPolicy, resolve_engine
from backend.app.solver.solver_orchestration import SOLVER_ENGINE, SolverState, _run_job
from backend.app.solver.timefold_engine.classroom_assignment_adapter import TIMEFOLD_CLASSROOM_ASSIGNMENT
from backend.app.solver.timefold_engine.course_placement_adapter import TIMEFOLD_COURSE_PLACEMENT
from backend.app.solver.solverforge_engine.classroom_assignment_adapter import SOLVERFORGE_CLASSROOM_ASSIGNMENT
from backend.app.solver.solverforge_engine.course_placement_adapter import SOLVERFORGE_COURSE_PLACEMENT

# Registres PROPRES à ce fichier d'entrée, un par domaine — construits directement depuis les
# adaptateurs timefold_engine/, jamais en important course_placement_solver.py ou
# classroom_assignment_solver.py (voir engine_protocol.py : les 3 fichiers d'entrée sont des
# "peers", ils ne s'importent jamais entre eux). SOLVER_ENGINE (solver_orchestration.py) reste
# figée à "timefold" — ajouter "solverforge" ici ne change aucun comportement de production.
_COURSE_PLACEMENT_ENGINES = {
    "timefold": TIMEFOLD_COURSE_PLACEMENT,
    "solverforge": SOLVERFORGE_COURSE_PLACEMENT,
}
_CLASSROOM_ASSIGNMENT_ENGINES = {
    "timefold": TIMEFOLD_CLASSROOM_ASSIGNMENT,
    "solverforge": SOLVERFORGE_CLASSROOM_ASSIGNMENT,
}


def start_optimize_pipeline_async(
    school_id: Optional[int],
    slug: Optional[str],
    max_compute_seconds: int,
    max_no_progress_seconds: int,
    replace_rooms_with_groups: bool,
    max_compute_classroom_seconds: Optional[int] = None,
    max_no_progress_classroom_seconds: Optional[int] = None,
):
    """POST /optimize (endpoint 4a/4b, plan salles §4) — pipeline 1 ou 2 phases dans une seule
    fenêtre de mode exclusif : 4a (COURSE_PLACEMENT, budget complet, pas de best_score_feasible)
    puis, si `replace_rooms_with_groups`, la mutation "salle précise -> groupe parent" et 4b
    (CLASSROOM_ASSIGNMENT)."""
    slug = slug or DEFAULT_DB_NAME
    if SolverState.get_status(slug) in ("SOLVING", "QUEUED"):
        return

    course_placement_engine = resolve_engine(_COURSE_PLACEMENT_ENGINES, SOLVER_ENGINE)
    classroom_assignment_engine = resolve_engine(_CLASSROOM_ASSIGNMENT_ENGINES, SOLVER_ENGINE)

    phases = [{
        "kind": "OPTIMIZE_COURSE_PLACEMENT",
        "engine": course_placement_engine,
        "policy": TerminationPolicy(
            best_score_feasible=False,
            spent_limit_seconds=max_compute_seconds,
            unimproved_spent_limit_seconds=max_no_progress_seconds,
        ),
    }]
    if replace_rooms_with_groups:
        classroom_spent_limit = max_compute_classroom_seconds or settings.SOLVER_TIME_LIMIT_SECONDS
        classroom_unimproved_limit = max_no_progress_classroom_seconds or settings.SOLVER_UNIMPROVED_TIME_LIMIT_SECONDS
        phases.append({
            "kind": "OPTIMIZE_CLASSROOM_ASSIGNMENT",
            "mutation_before": _reset_classroom_requirements_to_groups,
            "engine": classroom_assignment_engine,
            "policy": TerminationPolicy(
                spent_limit_seconds=classroom_spent_limit,
                unimproved_spent_limit_seconds=classroom_unimproved_limit,
            ),
        })

    # kind au niveau job = celui de la 1ère phase (toujours COURSE_PLACEMENT, voir plan) — chaque
    # phase écrase ensuite ce kind avec le sien propre via SolverState.set_solving() dans
    # solver_orchestration._run_solve_phase.
    kind = "OPTIMIZE_COURSE_PLACEMENT"
    SolverState.enqueue(slug, kind=kind, pipeline_total_steps=len(phases))
    thread = threading.Thread(target=_run_job, kwargs={
        "school_id": school_id, "slug": slug, "kind": kind, "phases": phases,
    })
    thread.daemon = True
    thread.start()


def _reset_classroom_requirements_to_groups(db):
    """
    Mutation intermédiaire du pipeline /optimize (4a -> 4b, plan salles §4, case "remplacer les
    salles par leur groupe") : chaque exigence de salle PRÉCISE dont la salle a un parent est
    remontée d'un cran vers ce parent (classroom_id = classroom.parent_classroom_id) — remontée
    d'UN SEUL cran, pas jusqu'à la racine (comportement voulu, décidé en amont, voir "Décisions
    déjà tranchées"). Écriture directe bulk (pas de passage par CourseClassroomRequirement.create()/
    update()) — même raisonnement que le reste du write-back solveur (§1.5, Option 2 assumée ICI
    car ce n'est pas la cascade de décrémentation qui est en jeu, juste un déplacement d'un cran).
    Fusionne les exigences qui remontent vers le même groupe sur un même cours (contrainte
    d'unicité (course_id, classroom_id)) plutôt que d'échouer ou de laisser un doublon. Une
    exigence déjà au niveau groupe, ou une salle sans parent (racine), n'est jamais concernée.
    Ne fait PAS le commit — à la charge de l'appelant (solver_orchestration._run_job_phases).
    """
    reqs = db.execute(select(CourseClassroomRequirement)).scalars().unique().all()
    by_course = {}
    for req in reqs:
        by_course.setdefault(req.course_id, []).append(req)

    for course_id, course_reqs in by_course.items():
        existing_by_classroom = {r.classroom_id: r for r in course_reqs}
        for req in course_reqs:
            classroom = req.classroom
            if classroom.parent_classroom_id is None or classroom.children_classrooms:
                continue  # racine (rien à remonter), ou déjà un groupe (rien à remonter deux fois)
            parent_id = classroom.parent_classroom_id
            target = existing_by_classroom.get(parent_id)
            if target is not None and target is not req:
                target._via_crud_mixin_update = True
                target.quantity += req.quantity
                req._via_crud_mixin_delete = True
                db.delete(req)
            else:
                req._via_crud_mixin_update = True
                req.classroom_id = parent_id
                existing_by_classroom[parent_id] = req
