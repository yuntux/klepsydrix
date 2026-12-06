import threading
from typing import Optional

from backend.app.core.config import settings
from backend.app.core.database import DEFAULT_DB_NAME
from backend.app.solver.engine_protocol import TerminationPolicy, resolve_engine
from backend.app.solver.solver_orchestration import SOLVER_ENGINE, SolverState, _run_job
from backend.app.solver.timefold_engine.course_placement_adapter import (
    TIMEFOLD_COURSE_PLACEMENT,
    # Ré-exportés pour compatibilité des tests existants (voir plan_migration_multi_solver.md
    # §1.F, Option A) — ces 3 noms sont ceux que test_solver.py importait depuis l'ancien
    # solver.py ; leur implémentation réelle vit désormais dans course_placement_adapter.py.
    _build_course_placement_problem,
    _get_solver_factory,
    _write_back_course_placement,
)
from backend.app.solver.solverforge_engine.course_placement_adapter import SOLVERFORGE_COURSE_PLACEMENT

# Registre PROPRE à ce fichier d'entrée — jamais importé depuis solver_orchestration.py ni depuis
# les autres fichiers d'entrée (optimize_pipeline_solver.py construit le sien séparément) : voir
# engine_protocol.py, principe d'injection de dépendance. `SOLVER_ENGINE` (solver_orchestration.py)
# reste une constante figée à "timefold" — ajouter "solverforge" ici ne change AUCUN comportement
# de production tant qu'elle n'est pas basculée (plan_migration_multi_solver.md §2.1.b).
_ENGINES = {
    "timefold": TIMEFOLD_COURSE_PLACEMENT,
    "solverforge": SOLVERFORGE_COURSE_PLACEMENT,
}


def start_course_placement_async(school_id: Optional[int] = None, slug: Optional[str] = None):
    """POST /course-placement (endpoint 2, plan salles §4) — remplace « Générer », résout
    timeslot/week_type seuls (domaine COURSE_PLACEMENT), s'arrête à la 1ère solution faisable ou
    au plafond SOLVER_COURSE_PLACEMENT_CEILING_SECONDS."""
    slug = slug or DEFAULT_DB_NAME
    if SolverState.get_status(slug) in ("SOLVING", "QUEUED"):
        return
    engine = resolve_engine(_ENGINES, SOLVER_ENGINE)
    SolverState.enqueue(slug, kind="COURSE_PLACEMENT", pipeline_total_steps=1)
    policy = TerminationPolicy(
        best_score_feasible=True,
        spent_limit_seconds=settings.SOLVER_COURSE_PLACEMENT_CEILING_SECONDS,
    )
    phases = [{
        "kind": "COURSE_PLACEMENT",
        "engine": engine,
        "policy": policy,
    }]
    thread = threading.Thread(target=_run_job, kwargs={
        "school_id": school_id, "slug": slug, "kind": "COURSE_PLACEMENT", "phases": phases,
    })
    thread.daemon = True
    thread.start()


def explain_timetable_score(db, school_id: Optional[int] = None) -> dict:
    """Façade — la logique réelle vit dans course_placement_adapter.py (voir engine_protocol.py,
    SolverEngine.explain)."""
    return TIMEFOLD_COURSE_PLACEMENT.explain(db, school_id)


def calculate_course_heatmap(db, course_id: int, school_id: Optional[int] = None) -> dict:
    """Façade — la logique réelle vit dans course_placement_adapter.py (voir engine_protocol.py,
    SolverEngine.compute_heatmap)."""
    return TIMEFOLD_COURSE_PLACEMENT.compute_heatmap(db, course_id, school_id)
