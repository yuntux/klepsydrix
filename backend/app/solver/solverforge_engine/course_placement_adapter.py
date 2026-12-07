"""
Adaptateur SolverForge pour COURSE_PLACEMENT (plan_migration_multi_solver.md §2.1.b) — appelle
`gather_course_placement_data` (course_placement_common.py), LA MÊME fonction que l'adaptateur
Timefold, zéro duplication de lecture SQLAlchemy ; fait ensuite sa propre conversion mécanique
(DTO neutre -> format attendu par `klepsydrix_solver_py`) et implémente le contrat `SolverEngine`
(engine_protocol.py) pour ce domaine.

Deux différences structurelles avec `timefold_engine/course_placement_adapter.py`, toutes deux
dictées par le crate `solverforge` (zéro règle métier nouvelle, voir leurs commentaires) :
- `timeslot_idx`/`original_timeslot_idx`/`week_type_choice_idx` sont des INDEX (position dans la
  liste `timeslots` passée à `klepsydrix_solver_py`, PAS l'id BDD réel) — `_build_course_placement_
  problem` ci-dessous construit le mapping id<->index une fois et le porte dans le `problem` qu'il
  retourne, pour que `_write_back_course_placement` puisse le retraduire.
- `week_type` (une VRAIE variable de décision, voir `klepsydrix_solver_core::course_placement::
  domain::Course::week_type_range`) a besoin d'une plage explicite ("W" fixe, ou "A"/"B" pour un
  cours né "Q") — déjà calculée par `gather_course_placement_data` (`CourseData.week_type_range`),
  simplement propagée ici.
"""
import types
from dataclasses import dataclass
from typing import Any, Dict, List, Optional, Tuple

from sqlalchemy.orm import Session

from backend.app.models.course import Course
from backend.app.models.timeslot import Timeslot
from backend.app.solver.course_placement_common import gather_course_placement_data
from backend.app.solver.engine_protocol import SolverEngine, TerminationPolicy
from klepsydrix_solver_py import solve_course_placement


@dataclass
class SolverForgeCoursePlacementProblem:
    """Le `problem` passé à `run_solve`/`write_back` (engine_protocol.SolverEngine) — porte, EN
    PLUS des listes neutres attendues par `klepsydrix_solver_py`, le mapping index <-> id BDD réel
    des timeslots (voir le commentaire de module ci-dessus : l'index n'existe que côté Rust)."""
    timeslots: List[Any]
    courses: List[Any]
    preferences: List[Any]
    class_part_links: List[Any]
    teacher_ids: List[int]
    resource_constraints: List[Any]
    divisions: List[Any]
    course_to_course_constraints: List[Any]
    group_demands: List[Any]
    timeslot_id_by_index: List[int]


@dataclass
class SolverForgeCoursePlacementSolution:
    """Le `solution` que `run_solve` retourne et que `write_back` consomme — `assignments` miroir
    exact du retour de `solve_course_placement` (`{course_id: (timeslot_idx, week_type)}`).
    `hard_score`/`soft_score` : score final tel que retourné par le binding Rust — jamais lu par
    `write_back` (qui ne connaît que les affectations) ni par l'orchestrateur réel (qui ne lit que
    `on_progress`, voir engine_protocol.py), mais nécessaire pour comparer la qualité du résultat
    entre moteurs (plan_migration_multi_solver.md §3.1)."""
    assignments: Dict[int, Tuple[Optional[int], str]]
    timeslot_id_by_index: List[int]
    hard_score: int
    soft_score: int


def _build_course_placement_problem(db: Session, school_id: Optional[int] = None) -> SolverForgeCoursePlacementProblem:
    data = gather_course_placement_data(db, school_id)

    timeslot_id_by_index = [t.id for t in data.timeslots]
    index_by_timeslot_id = {t.id: i for i, t in enumerate(data.timeslots)}

    timeslots = [
        types.SimpleNamespace(
            index=i, day_of_week=t.day_of_week, minutes_from_midnight=t.minutes_from_midnight,
            absolute_end_of_day=t.absolute_end_of_day, noon_boundary_minutes=t.noon_boundary_minutes,
            morning_break_minutes=t.morning_break_minutes, afternoon_break_minutes=t.afternoon_break_minutes,
        )
        for i, t in enumerate(data.timeslots)
    ]

    courses = [
        types.SimpleNamespace(
            id=c.id, parent_id=c.parent_id, subject_id=c.subject_id, duration_minutes=c.duration_minutes,
            period_mask=c.period_mask, week_type=c.week_type, week_type_range=list(c.week_type_range),
            teacher_ids=c.teacher_ids, non_teaching_staff_ids=c.non_teaching_staff_ids,
            division_ids=c.division_ids, all_division_ids=c.all_division_ids,
            leaf_classroom_ids=c.leaf_classroom_ids, class_part_ids=c.class_part_ids,
            is_full_class=c.is_full_class, forbid_break_overlap=c.forbid_break_overlap,
            original_timeslot_idx=index_by_timeslot_id.get(c.original_timeslot_id),
            timeslot_idx=index_by_timeslot_id.get(c.timeslot_id),
            pedagogic_weight_total=c.pedagogic_weight_total,
        )
        for c in data.courses
    ]

    # Sentinelle catch-all de `classroom_group_capacity` (gather_course_placement_data,
    # resource_id=timeslot_id=-1) exclue de la traduction d'index ci-dessous (-1 n'est jamais une
    # position réelle), puis réinjectée séparément avec `timeslot_idx=0` : jamais lu, `resource_id
    # == -1` court-circuite le filtre Rust avant que `timeslot_idx` ne compte (voir
    # constraints.rs::classroom_group_capacity) — valeur arbitraire, sûre même sans aucun timeslot.
    preferences = [
        types.SimpleNamespace(
            id=p.id, resource_type=p.resource_type, resource_id=p.resource_id,
            timeslot_idx=index_by_timeslot_id[p.timeslot_id], preference_level=p.preference_level,
            week_type=p.week_type, period_mask=p.period_mask,
        )
        for p in data.preferences if p.timeslot_id != -1
    ]
    preferences.append(types.SimpleNamespace(
        # `id=0`, PAS `-1` comme côté Python (`PreferenceData.id`) : `Preference.id: usize`
        # (planning_id) ne peut pas représenter `-1` côté Rust — `id` n'est de toute façon jamais lu
        # par aucune contrainte (seul `resource_id == -1` compte), même convention que `_rust_pref`
        # dans test_solver.py (`_rust_pref(0, "__SENTINEL__", -1, 0, "Neutral")`).
        id=0, resource_type="__SENTINEL__", resource_id=-1, timeslot_idx=0,
        preference_level="Neutral", week_type="W", period_mask=0,
    ))

    class_part_links = [
        types.SimpleNamespace(id=i, class_part_a_id=link.class_part_a_id, class_part_b_id=link.class_part_b_id)
        for i, link in enumerate(data.class_part_links)
    ]

    group_demands = [
        types.SimpleNamespace(
            id=i, course_id=g.course_id, demand_key=g.demand_key, group_id=g.group_id,
            needed_count=g.needed_count, group_leaf_ids=g.group_leaf_ids,
        )
        for i, g in enumerate(data.group_demands)
    ]

    # `resource_constraints`/`course_to_course_constraints`/`divisions` : passés TELS QUELS, sans
    # wrapper — `ResourceConstraintData`/`CourseToCourseConstraintData`/`DivisionData` exposent déjà
    # tous les attributs que `klepsydrix_solver_py` lit par nom (`#[derive(FromPyObject)]` fait un
    # `getattr`, pas une lecture de dict : un dataclass Python convient aussi bien qu'un
    # `SimpleNamespace`), sans translation d'index à faire pour aucun de ces trois. Seul filtre :
    # `resource_id` est `Optional[int]` côté Python, `usize` non optionnel côté Rust (voir domain.rs)
    # — une ligne sans resource_id ne matcherait jamais rien de réel de toute façon côté Python non
    # plus, l'exclure ici est donc un simple garde-fou de typage, pas une règle métier nouvelle.
    resource_constraints = [rc for rc in data.resource_constraints if rc.resource_id is not None]

    return SolverForgeCoursePlacementProblem(
        timeslots=timeslots,
        courses=courses,
        preferences=preferences,
        class_part_links=class_part_links,
        teacher_ids=[t.id for t in data.teachers],
        resource_constraints=resource_constraints,
        divisions=data.divisions,
        course_to_course_constraints=data.course_to_course_constraints,
        group_demands=group_demands,
        timeslot_id_by_index=timeslot_id_by_index,
    )


def _run_solve(problem: SolverForgeCoursePlacementProblem, policy: TerminationPolicy, on_progress, on_started):
    """Implémentation SolverForge de `SolverEngine.run_solve` (engine_protocol.py) — `handle`
    remonté à `on_started` expose déjà `.terminate_early()` (`SolveHandle`, `klepsydrix_solver_py`),
    même contrat que le `Solver` Timefold remonté tel quel par l'adaptateur Timefold."""
    hard, soft, assignments = solve_course_placement(
        problem.timeslots, problem.courses,
        policy.spent_limit_seconds, policy.best_score_feasible, policy.unimproved_spent_limit_seconds,
        preferences=problem.preferences, class_part_links=problem.class_part_links,
        teacher_ids=problem.teacher_ids, resource_constraints=problem.resource_constraints,
        divisions=problem.divisions, course_to_course_constraints=problem.course_to_course_constraints,
        group_demands=problem.group_demands,
        on_progress=on_progress, on_started=on_started,
    )
    return SolverForgeCoursePlacementSolution(
        assignments=assignments, timeslot_id_by_index=problem.timeslot_id_by_index,
        hard_score=hard, soft_score=soft,
    )


def _write_back_course_placement(db, school_id, solution: SolverForgeCoursePlacementSolution):
    """Même contrat que `_write_back_course_placement` côté Timefold (ne commit JAMAIS, à la
    charge de l'appelant ; Direct Attribute Assignment, pas `Course.update()` — voir son
    commentaire pour la justification complète, inchangée ici) — `solution.assignments` retraduit
    l'index Rust en id BDD réel via `timeslot_id_by_index`.

    Cascade cours composé : IDENTIQUE à l'adaptateur Timefold (synchronise le timeslot/week_type de
    chaque enfant sur le parent) — aucune règle métier nouvelle, seule la source de la donnée
    change (un dict Python, pas un objet `PlanningCourse`).
    """
    for course_id, (timeslot_idx, week_type) in solution.assignments.items():
        db_course = db.get(Course, course_id)
        if not db_course:
            continue
        if school_id is not None and db_course.school_id != school_id:
            continue
        db_course._via_crud_mixin_update = True
        timeslot_id = solution.timeslot_id_by_index[timeslot_idx] if timeslot_idx is not None else None
        db_course.timeslot_id = timeslot_id
        week_type_before = db_course.week_type.value
        db_course.week_type = week_type
        if db_course.is_composed:
            parent_ts = db.get(Timeslot, timeslot_id) if timeslot_id else None
            week_type_changed = week_type != week_type_before
            for child in db_course.children:
                child._via_crud_mixin_update = True
                if parent_ts:
                    child.timeslot_id = parent_ts.get_offset_timeslot(db, child.parent_timeslot_offset)
                else:
                    child.timeslot_id = None
                if week_type_changed:
                    child.week_type = week_type
                child.recompute_status()
        db_course.recompute_status()


# SolverEngine (engine_protocol.py) pour le domaine COURSE_PLACEMENT, implémentation SolverForge —
# consommé par course_placement_solver.py (registre {"timefold": ..., "solverforge": ...}, voir
# plan_migration_multi_solver.md §2.1.b). `explain`/`compute_heatmap` restent `None` : SolverForge
# n'a ni l'un ni l'autre encore (voir engine_protocol.py — optionnels pour cette raison même).
SOLVERFORGE_COURSE_PLACEMENT = SolverEngine(
    build_problem=_build_course_placement_problem,
    run_solve=_run_solve,
    write_back=_write_back_course_placement,
)
