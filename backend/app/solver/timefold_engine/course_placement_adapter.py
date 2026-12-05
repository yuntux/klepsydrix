import threading
from typing import Optional

from sqlalchemy import select
from sqlalchemy.orm import Session
from timefold.solver import SolverFactory, SolutionManager
from timefold.solver.config import SolverConfig, SolverConfigOverride, ScoreDirectorFactoryConfig, EnvironmentMode

from backend.app.models.teacher import Teacher
from backend.app.models.non_teaching_staff import NonTeachingStaff
from backend.app.models.division import Division
from backend.app.models.timeslot import Timeslot
from backend.app.models.course import Course
from backend.app.models.group import ClassPartLink
from backend.app.models.preference import ResourcePreference
from backend.app.models.constraint import ResourceConstraint, CourseToCourseConstraint, SubjectToSubjectConstraint
from backend.app.models.period import Period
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
    Domaine COURSE_PLACEMENT (voir plan salles §2) — remplace l'ancien _build_planning_problem :
    ne résout que timeslot/week_type. La salle n'est plus une PlanningVariable ; elle devient une
    ressource contrainte via PlanningCourse.leaf_classroom_ids (salle-feuille précise) et
    PlanningGroupDemand (besoin de groupe), tous deux lus directement depuis les
    classroom_requirements du cours PARENT — la cascade décrémentée (CourseClassroomRequirement)
    garantit déjà que cette collection est correcte, pas d'agrégation bespoke à faire ici.
    """
    db_teachers = db.execute(select(Teacher)).scalars().unique().all()
    db_non_teaching_staffs = db.execute(select(NonTeachingStaff)).scalars().unique().all()
    db_divisions = db.execute(select(Division)).scalars().unique().all()

    db_timeslots = Timeslot.get_active_timeslots(db)

    # IMPORTANT : Le solveur ne travaille QUE sur les cours de premier niveau.
    # Les cours simples enfants (qui subdivisent un cours composé) sont uniquement
    # utilisés pour l'affichage et le détail des ressources. Le placement global sur
    # la grille horaire est géré exclusivement au niveau du cours parent.
    db_courses = db.execute(select(Course).filter(Course.parent_id == None)).scalars().unique().all()
    db_links = db.execute(select(ClassPartLink)).scalars().unique().all()
    db_preferences = db.execute(select(ResourcePreference)).scalars().unique().all()
    db_constraints = db.execute(select(ResourceConstraint)).scalars().unique().all()
    db_course_constraints = db.execute(select(CourseToCourseConstraint)).scalars().unique().all()
    db_periods = db.execute(select(Period)).scalars().unique().all()

    teachers_map = {t.id: PlanningTeacher(t.id, t.display_name) for t in db_teachers}
    non_teaching_staffs_map = {s.id: PlanningNonTeachingStaff(s.id, s.first_name, s.last_name) for s in db_non_teaching_staffs}
    from backend.app.models.school import School
    sch_limits = {}
    if school_id is not None:
        school_obj = db.execute(select(School).filter(School.id == school_id)).scalars().first()
        if school_obj:
            sch_limits["day"] = school_obj.max_pedagogic_weight_per_day
            sch_limits["morning"] = school_obj.max_pedagogic_weight_per_morning
            sch_limits["afternoon"] = school_obj.max_pedagogic_weight_per_afternoon

    divisions_map = {d.id: PlanningDivision(
        id=d.id,
        name=d.name,
        max_pedagogic_weight_per_day=sch_limits.get("day"),
        max_pedagogic_weight_per_morning=sch_limits.get("morning"),
        max_pedagogic_weight_per_afternoon=sch_limits.get("afternoon")
    ) for d in db_divisions}
    from backend.app.models.system_setting import SystemSetting
    val = SystemSetting.get_system_setting_value(db, "STANDARD_TIMESLOT_DURATION")
    std_duration_min = int(val)

    # Récréations (matin/après-midi) : valeur globale à la grille, pas par jour/créneau — repli
    # sur None si le réglage n'a volontairement aucune valeur (voir Course.forbid_break_overlap).
    morning_break_raw = SystemSetting.get_system_setting_value(db, "HOUR_MORNING_BREAK_START_MINUTES_AFTER_MIDNIGHT")
    morning_break_minutes = int(morning_break_raw) if morning_break_raw and morning_break_raw.isdigit() else None
    afternoon_break_raw = SystemSetting.get_system_setting_value(db, "HOUR_AFTERNOON_BREAK_START_MINUTES_AFTER_MIDNIGHT")
    afternoon_break_minutes = int(afternoon_break_raw) if afternoon_break_raw and afternoon_break_raw.isdigit() else None

    # Fin de journée par jour : lue sur GridDaySettings (source d'autorité de l'heure de
    # fermeture, voir Course.validate_placement_conflicts) — repli sur le dernier créneau posé
    # + durée standard uniquement si la grille n'a pas encore été configurée pour ce jour.
    from backend.app.models.grid_day_settings import GridDaySettings
    day_settings_by_day = {gds.day_of_week: gds for gds in db.execute(select(GridDaySettings)).scalars().all()}
    max_minutes_by_day = {}
    for ts in db_timeslots:
        if ts.day_of_week not in max_minutes_by_day or ts.minutes_from_midnight > max_minutes_by_day[ts.day_of_week]:
            max_minutes_by_day[ts.day_of_week] = ts.minutes_from_midnight
    end_of_day_by_day = {}
    for day, max_minutes in max_minutes_by_day.items():
        gds = day_settings_by_day.get(day)
        if gds and gds.hour_day_end_minutes_after_midnight is not None:
            end_of_day_by_day[day] = gds.hour_day_end_minutes_after_midnight
        else:
            end_of_day_by_day[day] = max_minutes + std_duration_min

    # Un seul calcul (valeur globale à la grille, pas par jour/par créneau — voir
    # Timeslot.get_noon_boundary_minutes) plutôt qu'un appel par créneau dans la compréhension
    # ci-dessous : évite N requêtes SQL identiques.
    noon_boundary_minutes = Timeslot.get_noon_boundary_minutes(db)
    timeslots_map = {ts.id: PlanningTimeslot(ts.id, ts.day_of_week, ts.minutes_from_midnight, end_of_day_by_day[ts.day_of_week], noon_boundary_minutes, morning_break_minutes, afternoon_break_minutes) for ts in db_timeslots}

    teachers_list = list(teachers_map.values())
    non_teaching_staffs_list = list(non_teaching_staffs_map.values())
    divisions_list = list(divisions_map.values())
    timeslots_list = list(timeslots_map.values())
    links_list = [PlanningClassPartLink(link.class_part_a_id, link.class_part_b_id) for link in db_links]
    period_to_bit = {p.id: (1 << i) for i, p in enumerate(db_periods)}

    preferences_list = [
        PlanningPreference(
            id=pref.id,
            resource_type=pref.resource_type,
            resource_id=pref.resource_id,
            timeslot_id=pref.timeslot_id,
            preference_level=pref.preference_level,
            week_type=pref.week_type,
            period_ids=[p.id for p in pref.periods],
            period_mask=sum(period_to_bit.get(p.id, 0) for p in pref.periods)
        ) for pref in db_preferences
    ]
    # Sentinelle catch-all pour classroom_group_capacity (constraints.py) : sans elle, la
    # jointure PlanningGroupDemand x PlanningCourse x PlanningPreference perdrait toute demande
    # sans AUCUNE préférence Unsuited applicable (jointure interne classique) — voir plan salles
    # §2.2b et le spike `spike_group_capacity_unsuited_3way.py`. resource_id=-1 : jamais un vrai
    # id de Classroom (toujours positif, auto-incrémenté).
    preferences_list.append(PlanningPreference(
        id=-1, resource_type="__SENTINEL__", resource_id=-1, timeslot_id=-1,
        preference_level="Neutral", week_type="W", period_ids=[], period_mask=0,
    ))
    constraints_list = [
        PlanningResourceConstraint(
            id=rc.id,
            resource_type=rc.resource_type,
            resource_id=rc.resource_id,
            is_optional=False, # Default for ResourceConstraint since it doesn't have it
            max_hours_per_day=rc.max_hours_per_day, # Now rc has max_hours_per_day
            max_hours_per_half_day=None,
            max_hours_per_am=rc.max_hours_per_am,
            max_hours_per_pm=rc.max_hours_per_pm,
            max_presence_days_per_week=rc.max_presence_days_per_week,
            max_presence_hours_per_day=rc.max_presence_hours_per_day,
            late_start_days_per_week=rc.late_start_days_per_week,
            late_start_time=rc.late_start_time,
            early_end_days_per_week=rc.early_end_days_per_week,
            early_end_time=rc.early_end_time,
            min_free_days_per_week=rc.min_free_days_per_week,
            min_free_half_days_per_week=rc.min_free_half_days_per_week,
            max_worked_am_per_week=rc.max_worked_am_per_week,
            max_worked_pm_per_week=rc.max_worked_pm_per_week,
            only_one_half_day_per_day=bool(rc.only_one_half_day_per_day),
            max_gap_hours_per_week=rc.max_gap_hours_per_week or 2
        ) for rc in db_constraints
    ] + [
        PlanningResourceConstraint(
            id=-rc.id,
            resource_type="Subject",
            resource_id=rc.target_subject_a_id,
            target_subject_a_id=rc.target_subject_a_id,
            is_optional=rc.is_optional,
            target_subject_b_id=rc.target_subject_b_id,
            incompatible_same_half_day=bool(rc.incompatible_same_half_day),
            incompatible_same_day=bool(rc.incompatible_same_day),
            incompatible_two_consecutive_days=bool(rc.incompatible_two_consecutive_days),
            min_free_half_days_between=rc.min_free_half_days_between,
            prevent_consecutive_a_then_b=bool(rc.prevent_consecutive_a_then_b),
            prevent_consecutive_b_then_a=bool(rc.prevent_consecutive_b_then_a),
            max_hours_per_day=rc.max_hours_per_day,
            max_hours_per_half_day=rc.max_hours_per_half_day,
            weekly_order=rc.weekly_order.value if rc.weekly_order else "NONE",
            group_course_order=rc.group_course_order.value if rc.group_course_order else "NONE",
            max_separation=rc.max_separation.value if rc.max_separation else "NONE",
            division_ids=[d.id for d in rc.divisions] if rc.divisions else [],
            max_hours_per_am=None,
            max_hours_per_pm=None,
            max_presence_days_per_week=None,
            max_presence_hours_per_day=None,
            late_start_days_per_week=None,
            late_start_time=None,
            early_end_days_per_week=None,
            early_end_time=None,
            min_free_days_per_week=None,
            min_free_half_days_per_week=None,
            max_worked_am_per_week=None,
            max_worked_pm_per_week=None,
            only_one_half_day_per_day=False,
            max_gap_hours_per_week=2
        ) for rc in db.execute(select(SubjectToSubjectConstraint)).scalars().unique().all()
    ]

    course_constraints_list = [
        PlanningCourseToCourseConstraint(
            id=cc.id,
            type=cc.type,
            scope=cc.scope or "SLOT",
            custom_half_days=cc.custom_half_days,
            course_ids=[c.id for c in cc.courses],
            is_optional=cc.is_optional,
            label=cc.label
        ) for cc in db_course_constraints
    ]

    from backend.app.models.classroom_closure import leaf_classroom_ids_under

    courses_list = []
    group_demands_list = []
    for c in db_courses:
        ts_planning = timeslots_map.get(c.timeslot_id) if c.timeslot_id else None

        # Gestion multi-établissement (US2) :
        # Si school_id est spécifié et que ce cours appartient à une AUTRE école, il est forcé à
        # is_pinned = True pour ne pas être déplacé par le solveur — inconditionnellement, placé
        # ou non. Exempter les cours étrangers non placés semblait cohérent avec la règle modèle
        # (Course.validate_pinned_requires_timeslot) mais réintroduit le coût de recherche
        # inutile (CH/LS explorant des cours jamais réécrits en base, voir plus bas) pour la
        # portion — potentiellement significative — d'une autre école qui n'est pas encore
        # placée. Epingler un cours non placé reste parfaitement légal côté Timefold (timeslot
        # autorise déjà l'absence de valeur).
        is_pinned = c.is_pinned
        if school_id is not None and c.school_id != school_id:
            is_pinned = True

        # Salle (voir plan salles §2.1) : leaf_classroom_ids est un simple fait, pas une
        # PlanningVariable — pas de risque "pinned to null" ici (contrairement à l'ancien
        # classroom), donc pas de salle virtuelle nécessaire pour un cours épinglé sans salle.
        leaf_classroom_ids = [
            r.classroom_id for r in c.classroom_requirements if not r.classroom.children_classrooms
        ]
        for r in c.classroom_requirements:
            if not r.classroom.children_classrooms:
                continue  # salle-feuille précise, déjà comptée ci-dessus
            group_demands_list.append(PlanningGroupDemand(
                course_id=c.id,
                demand_key=f"{c.id}:{r.classroom_id}",
                group_id=r.classroom_id,
                needed_count=r.quantity,
                group_leaf_ids=leaf_classroom_ids_under(db, r.classroom_id),
            ))

        # Charger week_type et class_part_ids
        # Phase C (voir attribution_week_type_auto.md, Échanges 17-19) : tout cours dont le
        # week_type BDD (c.week_type — agrégat _sync_parent_week_type pour un cours composé)
        # est A, B ou Q reçoit un vrai choix {A, B} au solveur ; W reste seul et intact
        # (aucun cours W ne doit jamais devenir A/B, voir spec.md). Ceci s'applique aussi bien
        # aux cours composés qu'aux cours simples : _sync_parent_week_type garantit qu'un
        # parent composé n'affiche A/B/Q QUE si TOUS ses enfants partagent uniformément cette
        # même valeur — la cascade au write-back ci-dessous peut donc reporter sans ambiguïté
        # la lettre choisie par le solveur à tous les enfants.
        # Valeur de départ : None pour un cours Q (un spike dédié a confirmé qu'une valeur hors
        # du range déclaré, ex: laisser "Q" avec un range ["A","B"], n'est pas réévaluée par le
        # solveur et peut y rester bloquée ; None est en revanche pris en charge nativement,
        # comme timeslot/classroom, avec un résultat final identique quelle que soit la valeur
        # de départ légale choisie — le pré-semage n'apporte donc rien et a été retiré). Pour un
        # cours déjà résolu A/B, la valeur de départ reste sa valeur actuelle (point de départ
        # naturel pour la recherche, comme pour classroom, § 12.B d'architecture.md) — rien
        # n'empêche pour autant le solveur de la faire basculer si c'est meilleur.
        original_week_type = c.week_type.value
        if original_week_type == "W":
            week_type = "W"
            week_type_range = ["W"]
        elif original_week_type == "Q":
            week_type = None
            week_type_range = ["A", "B"]
        else:
            week_type = original_week_type
            week_type_range = ["A", "B"]

        # Même risque que pour classroom ci-dessus, pour la même raison : week_type n'autorise
        # pas non plus l'absence de valeur ("pinned to null..."). None est sans risque pour un
        # cours Q non épinglé (CH le réévalue), mais un cours épinglé n'est JAMAIS réévalué — y
        # laisser None le bloquerait dans un état illégal. Contrairement à classroom, pas besoin
        # d'une valeur virtuelle hors range : week_type_range[0] (A ou B, un simple label sans
        # notion d'unicité globale comme un id de salle) ne peut jamais créer de conflit fantôme
        # — la comparaison de semaine ne compte de toute façon que pour des cours qui se
        # chevauchent réellement en temps (_courses_overlap_in_time exclut déjà tout cours non
        # placé, timeslot=None y compris).
        if is_pinned and week_type is None:
            week_type = week_type_range[0]
        class_part_ids = []
        division_ids = set([d.id for d in c.divisions]) if c.divisions else set()

        if c.groups:
            for grp in c.groups:
                for cp in grp.class_parts:
                    class_part_ids.append(cp.id)
                    if cp.division_id:
                        division_ids.add(cp.division_id)
        if c.divisions:
            for div in c.divisions:
                for part in div.partitions:
                    class_part_ids.extend([cp.id for cp in part.class_parts])

        if c.class_parts:
            for cp in c.class_parts:
                class_part_ids.append(cp.id)
                if cp.division_id:
                    division_ids.add(cp.division_id)

        class_part_ids = list(set(class_part_ids))

        from backend.app.models.subject import Subject
        pedagogic_weight = 0.0
        if c.subject_id:
            subj = db.execute(select(Subject).filter(Subject.id == c.subject_id)).scalars().first()
            if subj and subj.pedagogic_weight:
                pedagogic_weight = subj.pedagogic_weight

        p_ids = (
            [p.id for p in c.periods]
            if c.periods
            else (
                [p.id for p in db_periods if p.period_type_id == c.period_type_id]
                if c.period_type_id
                else [p.id for p in db_periods]
            )
        )
        pc = PlanningCourse(
            id=c.id,
            subject_id=c.subject_id,
            teachers=[teachers_map[t.id] for t in c.teachers if t.id in teachers_map],
            non_teaching_staffs=[non_teaching_staffs_map[s.id] for s in c.non_teaching_staffs if s.id in non_teaching_staffs_map],
            divisions=[divisions_map[d.id] for d in c.divisions if d.id in divisions_map],
            timeslot=ts_planning,
            leaf_classroom_ids=leaf_classroom_ids,
            is_pinned=is_pinned,
            forbid_break_overlap=c.forbid_break_overlap,
            original_timeslot_id=c.timeslot_id,
            parent_id=getattr(c, 'parent_id', None),
            pedagogic_weight_total=pedagogic_weight * (c.duration_minutes / 60.0),
            week_type=week_type,
            week_type_range=week_type_range,
            class_part_ids=class_part_ids,
            all_division_ids=list(division_ids),
            is_full_class=(len(c.divisions) > 0 and len(c.groups) == 0 and len(c.class_parts) == 0),
            period_ids=p_ids,
            period_mask=sum(period_to_bit.get(pid, 0) for pid in p_ids),
            duration_minutes=c.duration_minutes
        )
        courses_list.append(pc)

    return PlanningTimetable(
        teachers=teachers_list,
        non_teaching_staffs=non_teaching_staffs_list,
        divisions=divisions_list,
        timeslots=timeslots_list,
        courses=courses_list,
        class_part_links=links_list,
        preferences=preferences_list,
        resource_constraints=constraints_list,
        course_to_course_constraints=course_constraints_list,
        group_demands=group_demands_list,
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
