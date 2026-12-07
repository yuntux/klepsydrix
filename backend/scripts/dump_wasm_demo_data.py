"""
Dumpe le jeu de données de démo réel (`timetable.db`, `init_demo.py`) en JSON, au format attendu
par le harnais de test runtime WASM (`klepsydrix_solver_wasm/demo/`, plan_migration_multi_solver.md
§2.3 point 1) — réutilise les adaptateurs SolverForge DÉJÀ TESTÉS (`course_placement_adapter.py`/
`classroom_assignment_adapter.py`) pour la collecte + la traduction d'index, puis applique EN
PYTHON les seules transformations que fait normalement le binding PyO3 (`klepsydrix_solver_py`,
jamais utilisé ici puisque le JSON va directement au binaire WASM, pas au serveur) :
`week_type_choices`/`week_type_choice_idx`, et le cast entier des champs `*_x10`.

N'écrit JAMAIS sur `timetable.db` (`db.rollback()` avant fermeture, pas de `db.commit()`) — lit
seulement.

Usage :
    backend/.venv/bin/python -m backend.scripts.dump_wasm_demo_data
"""
import json
from pathlib import Path

from sqlalchemy.orm import Session

from backend.app.core.database import SessionLocal
from backend.app.solver.solverforge_engine.classroom_assignment_adapter import SOLVERFORGE_CLASSROOM_ASSIGNMENT
from backend.app.solver.solverforge_engine.course_placement_adapter import SOLVERFORGE_COURSE_PLACEMENT

OUT_DIR = Path(__file__).resolve().parents[1] / "app/solver/solverforge_engine/rust/klepsydrix_solver_wasm/demo"


def _x10(value):
    return round(value * 10) if value is not None else None


def course_placement_json(db: Session, spent_limit_seconds: int, best_score_feasible: bool, unimproved_spent_limit_seconds):
    problem = SOLVERFORGE_COURSE_PLACEMENT.build_problem(db, school_id=None)

    courses = []
    for c in problem.courses:
        week_type_range = list(c.week_type_range)
        week_type_choices = list(range(len(week_type_range)))
        week_type_choice_idx = (
            week_type_range.index(c.week_type) if c.week_type is not None and c.week_type in week_type_range else None
        )
        courses.append({
            "id": c.id, "parent_id": c.parent_id, "subject_id": c.subject_id,
            "duration_minutes": c.duration_minutes, "period_mask": c.period_mask,
            "week_type_range": week_type_range, "week_type_choices": week_type_choices,
            "teacher_ids": list(c.teacher_ids), "non_teaching_staff_ids": list(c.non_teaching_staff_ids),
            "division_ids": list(c.division_ids), "all_division_ids": list(c.all_division_ids),
            "leaf_classroom_ids": list(c.leaf_classroom_ids), "class_part_ids": list(c.class_part_ids),
            "is_full_class": c.is_full_class, "forbid_break_overlap": c.forbid_break_overlap,
            "original_timeslot_idx": c.original_timeslot_idx, "timeslot_idx": c.timeslot_idx,
            "pedagogic_weight_total_x10": _x10(c.pedagogic_weight_total) or 0,
            "week_type_choice_idx": week_type_choice_idx,
        })

    divisions = [{
        "id": d.id,
        "max_pedagogic_weight_per_day_x10": _x10(d.max_pedagogic_weight_per_day),
        "max_pedagogic_weight_per_morning_x10": _x10(d.max_pedagogic_weight_per_morning),
        "max_pedagogic_weight_per_afternoon_x10": _x10(d.max_pedagogic_weight_per_afternoon),
    } for d in problem.divisions]

    # `rc.id` peut être NÉGATIF pour les lignes synthétisées depuis `SubjectToSubjectConstraint`
    # (resource_type="Subject", voir `course_placement_common.py`) — `ResourceConstraint.id: i64`
    # côté Rust (plus `usize`, corrigé suite à la construction de ce même harnais) l'accepte tel
    # quel, sans contournement.
    resource_constraints = [{
        "id": rc.id, "resource_type": rc.resource_type, "resource_id": rc.resource_id,
        "max_hours_per_day": round(rc.max_hours_per_day) if rc.max_hours_per_day is not None else None,
        "max_hours_per_am": round(rc.max_hours_per_am) if rc.max_hours_per_am is not None else None,
        "max_hours_per_pm": round(rc.max_hours_per_pm) if rc.max_hours_per_pm is not None else None,
        "only_one_half_day_per_day": rc.only_one_half_day_per_day,
        "late_start_time": rc.late_start_time, "late_start_days_per_week": rc.late_start_days_per_week,
        "early_end_time": rc.early_end_time, "early_end_days_per_week": rc.early_end_days_per_week,
        "max_presence_days_per_week": rc.max_presence_days_per_week,
        "min_free_days_per_week": rc.min_free_days_per_week,
        "max_worked_am_per_week": rc.max_worked_am_per_week, "max_worked_pm_per_week": rc.max_worked_pm_per_week,
        "target_subject_b_id": rc.target_subject_b_id,
        "incompatible_same_half_day": rc.incompatible_same_half_day,
        "incompatible_same_day": rc.incompatible_same_day,
        "incompatible_two_consecutive_days": rc.incompatible_two_consecutive_days,
        "prevent_consecutive_a_then_b": rc.prevent_consecutive_a_then_b,
        "prevent_consecutive_b_then_a": rc.prevent_consecutive_b_then_a,
        "weekly_order": rc.weekly_order, "group_course_order": rc.group_course_order,
        "max_separation": rc.max_separation, "division_ids": list(rc.division_ids),
        "is_optional": rc.is_optional,
    } for rc in problem.resource_constraints]

    course_to_course_constraints = [{
        "id": c.id, "kind": c.type, "scope": c.scope, "custom_half_days": c.custom_half_days,
        "course_ids": list(c.course_ids), "is_optional": c.is_optional,
    } for c in problem.course_to_course_constraints]

    return {
        "timeslots": [vars(t) for t in problem.timeslots],
        "preferences": [vars(p) for p in problem.preferences],
        "class_part_links": [vars(l) for l in problem.class_part_links],
        "teachers": [{"id": tid} for tid in problem.teacher_ids],
        "divisions": divisions,
        "resource_constraints": resource_constraints,
        "course_to_course_constraints": course_to_course_constraints,
        "group_demands": [vars(g) for g in problem.group_demands],
        "courses": courses,
        "spent_limit_seconds": spent_limit_seconds,
        "best_score_feasible": best_score_feasible,
        "unimproved_spent_limit_seconds": unimproved_spent_limit_seconds,
        "score": None,
    }


def classroom_assignment_json(db: Session, spent_limit_seconds: int, best_score_feasible: bool, unimproved_spent_limit_seconds):
    problem = SOLVERFORGE_CLASSROOM_ASSIGNMENT.build_problem(db, school_id=None)

    return {
        "classrooms": [vars(c) for c in problem.classrooms],
        "fixed_bookings": [vars(b) for b in problem.fixed_bookings],
        "preferences": [vars(p) for p in problem.preferences],
        "optimization_settings": [vars(s) for s in problem.optimization_settings],
        # Vide sur le jeu de démo actuel : chaque `CourseClassroomRequirement` y pointe déjà une
        # salle-feuille précise (devient un `FixedRoomBookingData`, jamais un `RoomAssignmentData` —
        # voir `classroom_assignment_common.gather_classroom_assignment_data`) ; rien à choisir
        # tant qu'aucune exigence ne pointe un GROUPE de salles. Toujours un test valide du
        # mécanisme de résolution (même chemin de code, juste aucune entité à placer).
        "assignments": [vars(a) for a in problem.assignments],
        "spent_limit_seconds": spent_limit_seconds,
        "best_score_feasible": best_score_feasible,
        "unimproved_spent_limit_seconds": unimproved_spent_limit_seconds,
        "score": None,
    }


def main() -> None:
    db = SessionLocal()
    try:
        cp = course_placement_json(db, spent_limit_seconds=20, best_score_feasible=True, unimproved_spent_limit_seconds=None)
        ca = classroom_assignment_json(db, spent_limit_seconds=20, best_score_feasible=False, unimproved_spent_limit_seconds=10)
    finally:
        db.rollback()
        db.close()

    (OUT_DIR / "course_placement_demo.json").write_text(json.dumps(cp))
    (OUT_DIR / "classroom_assignment_demo.json").write_text(json.dumps(ca))
    print(f"COURSE_PLACEMENT : {len(cp['courses'])} cours, {len(cp['timeslots'])} créneaux")
    print(f"CLASSROOM_ASSIGNMENT : {len(ca['assignments'])} affectations, {len(ca['classrooms'])} salles")


if __name__ == "__main__":
    main()
