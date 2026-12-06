import threading
from dataclasses import replace
from functools import partial
from typing import Optional

from backend.app.core.config import settings
from backend.app.core.database import DEFAULT_DB_NAME
from backend.app.solver.engine_protocol import TerminationPolicy, resolve_engine
from backend.app.solver.solver_orchestration import SOLVER_ENGINE, SolverState, _run_job
from backend.app.solver.timefold_engine.classroom_assignment_adapter import TIMEFOLD_CLASSROOM_ASSIGNMENT
from backend.app.solver.solverforge_engine.classroom_assignment_adapter import SOLVERFORGE_CLASSROOM_ASSIGNMENT

# Registre PROPRE à ce fichier d'entrée — voir course_placement_solver.py pour le même principe.
# SOLVER_ENGINE (solver_orchestration.py) reste figée à "timefold" — ajouter "solverforge" ici ne
# change aucun comportement de production tant qu'elle n'est pas basculée.
_ENGINES = {
    "timefold": TIMEFOLD_CLASSROOM_ASSIGNMENT,
    "solverforge": SOLVERFORGE_CLASSROOM_ASSIGNMENT,
}


def start_classroom_assignment_async(
    school_id: Optional[int] = None, slug: Optional[str] = None, optimize_target: str = "TEACHER"
):
    """POST /classroom-assignment (endpoint 3, plan salles §4) — « Attribuer les salles »,
    résout la salle précise (domaine CLASSROOM_ASSIGNMENT) sur tous les cours porteurs d'une
    exigence de groupe, mêmes conditions d'arrêt (durée/sans-amélioration) que le point d'entrée COURSE_PLACEMENT en dehors du cas best_score_feasible.

    optimize_target ("TEACHER" ou "DIVISION") : axe de continuité de salle choisi par
    l'utilisateur dans le wizard "Attribuer les salles" (voir wizard_classroom_assignment.py) —
    injecté dans `build_problem` via `dataclasses.replace`/`functools.partial` sur le
    `SolverEngine` résolu (voir engine_protocol.py) : `engine.build_problem` est toujours appelé
    avec exactement (db, school_id) par solver_orchestration._run_solve_phase."""
    slug = slug or DEFAULT_DB_NAME
    if SolverState.get_status(slug) in ("SOLVING", "QUEUED"):
        return
    base_engine = resolve_engine(_ENGINES, SOLVER_ENGINE)
    engine = replace(base_engine, build_problem=partial(base_engine.build_problem, optimize_target=optimize_target))
    SolverState.enqueue(slug, kind="CLASSROOM_ASSIGNMENT", pipeline_total_steps=1)
    policy = TerminationPolicy(
        spent_limit_seconds=settings.SOLVER_TIME_LIMIT_SECONDS,
        unimproved_spent_limit_seconds=settings.SOLVER_UNIMPROVED_TIME_LIMIT_SECONDS,
    )
    phases = [{
        "kind": "CLASSROOM_ASSIGNMENT",
        "engine": engine,
        "policy": policy,
    }]
    thread = threading.Thread(target=_run_job, kwargs={
        "school_id": school_id, "slug": slug, "kind": "CLASSROOM_ASSIGNMENT", "phases": phases,
    })
    thread.daemon = True
    thread.start()
