"""
Script comparatif Timefold vs SolverForge (plan_migration_multi_solver.md §3.1) — lance les deux
moteurs N fois, sur un jeu de données IDENTIQUE et un budget de temps IDENTIQUE (même instance de
`TerminationPolicy` passée aux deux), pour chacun des deux domaines (COURSE_PLACEMENT,
CLASSROOM_ASSIGNMENT), et affiche un tableau comparatif temps de résolution / score final.

Jeu de données : généré par ce script (synthétique, seedé — reproductible), PAS `init_demo.py`.
`init_demo.py` écrit directement dans la base configurée par `settings.database` (pas de
paramètre de base cible) — l'utiliser ici aurait soit pollué une vraie base du dépôt, soit demandé
de ré-implémenter sa logique de ciblage de base pour un script jetable. §3.1 autorise explicitement
"un jeu volontairement plus gros" comme alternative à `init_demo.py` — ce script construit un jeu
de taille moyenne (paramétrable), sur une base SQLite en mémoire dédiée, jamais sur une base
existante du dépôt.

N'appelle jamais `write_back` : write_back mute la base (assignations écrites), ce qui romprait
l'identité du jeu de données entre répétitions/moteurs. Seuls `build_problem`/`run_solve` sont
mesurés — c'est tout ce que la comparaison "temps + score à budget égal" a besoin d'exercer.

Usage :
    PYO3_PYTHON=/home/ubuntu/klepsydrix/backend/.venv/bin/python \\
    backend/.venv/bin/python -m backend.scripts.compare_solver_engines \\
        [--repetitions 3] [--course-placement-seconds 15] [--classroom-assignment-seconds 15] \\
        [--teachers 8] [--courses 25] [--classrooms 6]

Précondition : `klepsydrix_solver_py` doit être installé en mode `--release` (voir
plan_migration_multi_solver.md, règle de build Rust — un vrai solve SolverForge sur un build debug
peut stack-overflow sur certaines formes de contraintes).
"""
import argparse
import random
import statistics
import time
from dataclasses import dataclass
from typing import Callable, List

from sqlalchemy import create_engine
from sqlalchemy.orm import sessionmaker

from backend.app.models.base import Base
from backend.app.models.school import School
from backend.app.models.discipline import Discipline
from backend.app.models.subject import Subject
from backend.app.models.system_setting import SystemSetting
from backend.app.models.teacher import Teacher
from backend.app.models.timeslot import Timeslot
from backend.app.models.course import Course
from backend.app.models.classroom import Classroom
from backend.app.models.course_classroom_requirement import CourseClassroomRequirement

from backend.app.solver.engine_protocol import TerminationPolicy
from backend.app.solver.timefold_engine.course_placement_adapter import TIMEFOLD_COURSE_PLACEMENT
from backend.app.solver.solverforge_engine.course_placement_adapter import SOLVERFORGE_COURSE_PLACEMENT
from backend.app.solver.timefold_engine.classroom_assignment_adapter import TIMEFOLD_CLASSROOM_ASSIGNMENT
from backend.app.solver.solverforge_engine.classroom_assignment_adapter import SOLVERFORGE_CLASSROOM_ASSIGNMENT

_NO_PROGRESS = lambda hard, soft: None
_NO_STARTED = lambda handle: None


def _fresh_session():
    """Une base SQLite en mémoire PAR APPEL — jamais partagée entre répétitions ni entre moteurs,
    pour que chaque (moteur, répétition) parte du MÊME jeu de données non résolu (voir docstring
    de module : write_back n'est jamais appelé, donc rien ne mute la base en cours de comparaison,
    mais repartir d'une base neuve à chaque fois reste la façon la plus simple de garantir
    qu'aucun état résiduel d'une righe précédente — ids auto-incrémentés, par ex. — ne biaise la
    suivante)."""
    engine = create_engine("sqlite:///:memory:", connect_args={"check_same_thread": False})
    Base.metadata.create_all(bind=engine)
    return sessionmaker(autocommit=False, autoflush=False, bind=engine)()


def _seed_course_placement(db, *, teachers: int, courses: int, seed: int):
    """Jeu synthétique pour COURSE_PLACEMENT : `teachers` profs, assez de créneaux pour que le
    placement soit sous contrainte réelle (pas trivial), `courses` cours de durées variées
    répartis entre les profs, dont une fraction en "Q" (quinzaine) pour exercer la variable de
    décision `week_type` (voir plan §2.1.b)."""
    rng = random.Random(seed)
    school = School(uai="9990001X", name="École Comparaison SF")
    school._via_crud_mixin_create = True
    db.add(school)
    db.commit()
    SystemSetting.create(db, {"key": "STANDARD_TIMESLOT_DURATION", "value": "30"})
    discipline = Discipline.create(db, {"code": "DISC_CMP", "name": "Discipline Comparaison"})
    subject = Subject.create(db, {
        "code": "SUB_CMP", "code_nomenclature": "SUB_CMP", "short_name": "Cmp",
        "name": "Matière Comparaison", "discipline_id": discipline.id,
    })
    db.commit()

    teacher_ids = [
        Teacher.create(db, {"code": f"T_CMP{i}", "first_name": "Prof", "last_name": f"Cmp{i}", "school_id": school.id}).id
        for i in range(teachers)
    ]
    # 5 jours x 8 créneaux de 30 min (8h-12h) : assez de grille pour que tous les cours PUISSENT
    # tenir sans débordement (course_day_overflow, voir les tests d'adaptateur), mais serré assez
    # pour forcer de vrais arbitrages de placement/conflits profs.
    for day in range(1, 6):
        for slot in range(8):
            Timeslot.create(db, {"day_of_week": day, "minutes_from_midnight": 480 + slot * 30})
    db.commit()

    for i in range(courses):
        week_type = "Q" if i % 4 == 0 else "W"
        Course.create(db, {
            "subject_id": subject.id, "school_id": school.id,
            "duration_minutes": rng.choice([30, 60]),
            "teacher_ids": [teacher_ids[i % teachers]],
            "week_type": week_type,
        })
    db.commit()
    return school.id


def _seed_classroom_assignment(db, *, teachers: int, classrooms: int, courses: int, seed: int):
    """Jeu synthétique pour CLASSROOM_ASSIGNMENT : `classrooms` salles candidates (toutes placées
    en groupe, pour exercer la résolution de groupe comme les tests d'adaptateur existants),
    `courses` cours DÉJÀ placés (timeslot fixé — ce domaine ne touche jamais au placement horaire,
    voir plan salles §2) avec une exigence de salle de groupe chacun."""
    rng = random.Random(seed)
    school = School(uai="9990002Y", name="École Comparaison SF Salles")
    school._via_crud_mixin_create = True
    db.add(school)
    db.commit()
    SystemSetting.create(db, {"key": "STANDARD_TIMESLOT_DURATION", "value": "30"})
    discipline = Discipline.create(db, {"code": "DISC_CMP2", "name": "Discipline Comparaison 2"})
    subject = Subject.create(db, {
        "code": "SUB_CMP2", "code_nomenclature": "SUB_CMP2", "short_name": "Cmp2",
        "name": "Matière Comparaison 2", "discipline_id": discipline.id,
    })
    db.commit()

    teacher_ids = [
        Teacher.create(db, {"code": f"T_CMP2_{i}", "first_name": "Prof", "last_name": f"Cmp2_{i}", "school_id": school.id}).id
        for i in range(teachers)
    ]
    group = Classroom.create(db, {"code": "CMP-GRP", "name": "Groupe Comparaison", "school_id": school.id})
    for i in range(classrooms):
        Classroom.create(db, {
            "code": f"CMP-S{i}", "name": f"Salle {i}", "school_id": school.id,
            "parent_classroom_id": group.id, "capacity": 30,
        })
    db.commit()

    timeslots = [
        Timeslot.create(db, {"day_of_week": day, "minutes_from_midnight": 480 + slot * 30})
        for day in range(1, 6) for slot in range(8)
    ]
    db.commit()

    for i in range(courses):
        ts = timeslots[i % len(timeslots)]
        course = Course.create(db, {
            "subject_id": subject.id, "school_id": school.id, "duration_minutes": 30,
            "timeslot_id": ts.id, "teacher_ids": [teacher_ids[i % teachers]],
        })
        CourseClassroomRequirement.create(db, {"course_id": course.id, "classroom_id": group.id, "quantity": 1})
    db.commit()
    return school.id


def _timefold_score(solution) -> tuple:
    score = solution.score
    return (
        score.hard_score if hasattr(score, "hard_score") else 0,
        score.soft_score if hasattr(score, "soft_score") else 0,
    )


@dataclass
class _Sample:
    seconds: float
    hard: int
    soft: int


def _run_samples(build_problem: Callable, run_solve: Callable, policy: TerminationPolicy,
                  seed_fn: Callable, score_fn: Callable, repetitions: int) -> List[_Sample]:
    samples = []
    for rep in range(repetitions):
        db = _fresh_session()
        try:
            school_id = seed_fn(db, seed=rep)
            problem = build_problem(db, school_id)
            start = time.monotonic()
            solution = run_solve(problem, policy, on_progress=_NO_PROGRESS, on_started=_NO_STARTED)
            elapsed = time.monotonic() - start
            hard, soft = score_fn(solution)
            samples.append(_Sample(seconds=elapsed, hard=hard, soft=soft))
        finally:
            db.close()
    return samples


def _print_table(domain: str, timefold_samples: List[_Sample], solverforge_samples: List[_Sample]):
    print(f"\n=== {domain} ===")
    header = f"{'moteur':<13} {'temps moy. (s)':>15} {'temps min/max (s)':>20} {'hard moy.':>10} {'soft moy.':>10}"
    print(header)
    print("-" * len(header))
    for name, samples in (("timefold", timefold_samples), ("solverforge", solverforge_samples)):
        times = [s.seconds for s in samples]
        hards = [s.hard for s in samples]
        softs = [s.soft for s in samples]
        print(
            f"{name:<13} {statistics.mean(times):>15.3f} "
            f"{f'{min(times):.3f}/{max(times):.3f}':>20} "
            f"{statistics.mean(hards):>10.1f} {statistics.mean(softs):>10.1f}"
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repetitions", type=int, default=3)
    parser.add_argument("--course-placement-seconds", type=int, default=15)
    parser.add_argument("--classroom-assignment-seconds", type=int, default=15)
    parser.add_argument("--teachers", type=int, default=8)
    parser.add_argument("--courses", type=int, default=25)
    parser.add_argument("--classrooms", type=int, default=6)
    args = parser.parse_args()

    # `best_score_feasible=True` — même réglage que `course_placement_solver.py` en production,
    # voir plan_migration_multi_solver.md §3.1 : jusqu'au correctif `allows_unassigned` sur
    # `week_type_choice_idx` (domain.rs), ce mode faisait paniquer SolverForge dès qu'un cours "Q"
    # n'avait aucun conflit prof actif — ce script contournait le bug avec un budget de temps
    # simple. Corrigé depuis (reproduction minimale testée côté Rust), donc on reproduit à nouveau
    # le réglage réel de production pour une comparaison fidèle.
    cp_policy = TerminationPolicy(spent_limit_seconds=args.course_placement_seconds, best_score_feasible=True)
    cp_seed = lambda db, seed: _seed_course_placement(db, teachers=args.teachers, courses=args.courses, seed=seed)
    timefold_cp = _run_samples(
        TIMEFOLD_COURSE_PLACEMENT.build_problem, TIMEFOLD_COURSE_PLACEMENT.run_solve, cp_policy,
        cp_seed, _timefold_score, args.repetitions,
    )
    solverforge_cp = _run_samples(
        SOLVERFORGE_COURSE_PLACEMENT.build_problem, SOLVERFORGE_COURSE_PLACEMENT.run_solve, cp_policy,
        cp_seed, lambda s: (s.hard_score, s.soft_score), args.repetitions,
    )
    _print_table("COURSE_PLACEMENT", timefold_cp, solverforge_cp)

    ca_policy = TerminationPolicy(spent_limit_seconds=args.classroom_assignment_seconds, unimproved_spent_limit_seconds=10)
    ca_seed = lambda db, seed: _seed_classroom_assignment(
        db, teachers=args.teachers, classrooms=args.classrooms, courses=args.courses, seed=seed,
    )
    timefold_ca = _run_samples(
        TIMEFOLD_CLASSROOM_ASSIGNMENT.build_problem, TIMEFOLD_CLASSROOM_ASSIGNMENT.run_solve, ca_policy,
        ca_seed, _timefold_score, args.repetitions,
    )
    solverforge_ca = _run_samples(
        SOLVERFORGE_CLASSROOM_ASSIGNMENT.build_problem, SOLVERFORGE_CLASSROOM_ASSIGNMENT.run_solve, ca_policy,
        ca_seed, lambda s: (s.hard_score, s.soft_score), args.repetitions,
    )
    _print_table("CLASSROOM_ASSIGNMENT", timefold_ca, solverforge_ca)


if __name__ == "__main__":
    main()
