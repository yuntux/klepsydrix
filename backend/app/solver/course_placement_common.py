"""
Collecte de données neutre pour le domaine COURSE_PLACEMENT (plan_migration_multi_solver.md §2.1) —
toute la lecture SQLAlchemy et TOUTES les règles métier (multi-établissement, sentinelles,
résolution de week_type...) vivent ICI, dans des dataclasses neutres, zéro import Timefold/JPype.
`timefold_engine/course_placement_adapter.py` convertit ces DTOs vers les types Timefold par un
mapping champ à champ strictement mécanique, sans aucune règle métier ; un futur
`solverforge_engine/course_placement_adapter.py` fera de même vers son propre format (JSON/PyO3) —
les deux adaptateurs appellent `gather_course_placement_data` sans jamais dupliquer cette collecte.
"""
from dataclasses import dataclass, field
from typing import List, Optional

from sqlalchemy import select
from sqlalchemy.orm import Session

from backend.app.models.teacher import Teacher
from backend.app.models.non_teaching_staff import NonTeachingStaff
from backend.app.models.division import Division
from backend.app.models.timeslot import Timeslot
from backend.app.models.course import Course
from backend.app.models.group import ClassPartLink
from backend.app.models.preference import ResourcePreference
from backend.app.models.constraint import ResourceConstraint, CourseToCourseConstraint, SubjectToSubjectConstraint
from backend.app.models.period import Period


@dataclass
class TeacherData:
    id: int
    name: str


@dataclass
class NonTeachingStaffData:
    id: int
    first_name: str
    last_name: str


@dataclass
class DivisionData:
    id: int
    name: str
    max_pedagogic_weight_per_day: Optional[float] = None
    max_pedagogic_weight_per_morning: Optional[float] = None
    max_pedagogic_weight_per_afternoon: Optional[float] = None


@dataclass
class TimeslotData:
    id: int
    day_of_week: int
    minutes_from_midnight: int
    absolute_end_of_day: int
    noon_boundary_minutes: int
    morning_break_minutes: Optional[int] = None
    afternoon_break_minutes: Optional[int] = None


@dataclass
class ClassPartLinkData:
    class_part_a_id: int
    class_part_b_id: int


@dataclass
class PreferenceData:
    id: int
    resource_type: str
    resource_id: int
    timeslot_id: int
    preference_level: str
    week_type: str = "W"
    period_ids: List[int] = field(default_factory=list)
    period_mask: int = 0


@dataclass
class CourseToCourseConstraintData:
    id: int
    type: str
    scope: str = "SLOT"
    custom_half_days: Optional[int] = None
    course_ids: List[int] = field(default_factory=list)
    is_optional: bool = True
    label: Optional[str] = None


@dataclass
class ResourceConstraintData:
    id: int
    resource_type: str
    resource_id: Optional[int]
    is_optional: bool = True
    target_subject_a_id: Optional[int] = None
    target_subject_b_id: Optional[int] = None
    incompatible_same_half_day: bool = False
    incompatible_same_day: bool = False
    incompatible_two_consecutive_days: bool = False
    min_free_half_days_between: Optional[int] = None
    prevent_consecutive_a_then_b: bool = False
    prevent_consecutive_b_then_a: bool = False
    max_hours_per_day: Optional[float] = None
    max_hours_per_half_day: Optional[float] = None
    weekly_order: str = "NONE"
    group_course_order: str = "NONE"
    max_separation: str = "NONE"
    division_ids: List[int] = field(default_factory=list)
    max_hours_per_am: Optional[float] = None
    max_hours_per_pm: Optional[float] = None
    max_presence_days_per_week: Optional[int] = None
    max_presence_hours_per_day: Optional[float] = None
    late_start_days_per_week: Optional[int] = None
    late_start_time: Optional[str] = None
    early_end_days_per_week: Optional[int] = None
    early_end_time: Optional[str] = None
    min_free_days_per_week: Optional[int] = None
    min_free_half_days_per_week: Optional[int] = None
    max_worked_am_per_week: Optional[int] = None
    max_worked_pm_per_week: Optional[int] = None
    only_one_half_day_per_day: bool = False
    max_gap_hours_per_week: int = 2


@dataclass
class GroupDemandData:
    course_id: int
    demand_key: str
    group_id: int
    needed_count: int
    group_leaf_ids: List[int] = field(default_factory=list)


@dataclass
class CourseData:
    id: int
    duration_minutes: int
    subject_id: Optional[int] = None
    teacher_ids: List[int] = field(default_factory=list)
    non_teaching_staff_ids: List[int] = field(default_factory=list)
    division_ids: List[int] = field(default_factory=list)
    timeslot_id: Optional[int] = None
    is_pinned: bool = False
    forbid_break_overlap: bool = False
    original_timeslot_id: Optional[int] = None
    parent_id: Optional[int] = None
    pedagogic_weight_total: float = 0.0
    leaf_classroom_ids: List[int] = field(default_factory=list)
    week_type_range: List[str] = field(default_factory=lambda: ["W"])
    week_type: Optional[str] = None
    class_part_ids: List[int] = field(default_factory=list)
    period_ids: List[int] = field(default_factory=list)
    period_mask: int = 0
    all_division_ids: List[int] = field(default_factory=list)
    is_full_class: bool = False


@dataclass
class CoursePlacementProblemData:
    teachers: List[TeacherData]
    non_teaching_staffs: List[NonTeachingStaffData]
    divisions: List[DivisionData]
    timeslots: List[TimeslotData]
    courses: List[CourseData]
    class_part_links: List[ClassPartLinkData] = field(default_factory=list)
    preferences: List[PreferenceData] = field(default_factory=list)
    group_demands: List[GroupDemandData] = field(default_factory=list)
    resource_constraints: List[ResourceConstraintData] = field(default_factory=list)
    course_to_course_constraints: List[CourseToCourseConstraintData] = field(default_factory=list)


def gather_course_placement_data(db: Session, school_id: Optional[int] = None) -> CoursePlacementProblemData:
    """
    Domaine COURSE_PLACEMENT (voir plan salles §2) : ne couvre que timeslot/week_type. La salle
    n'est pas une variable de décision ici ; elle devient une ressource contrainte via
    `CourseData.leaf_classroom_ids` (salle-feuille précise) et `GroupDemandData` (besoin de
    groupe), tous deux lus directement depuis les classroom_requirements du cours PARENT — la
    cascade décrémentée (CourseClassroomRequirement) garantit déjà que cette collection est
    correcte, pas d'agrégation bespoke à faire ici.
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

    teachers_map = {t.id: TeacherData(t.id, t.display_name) for t in db_teachers}
    non_teaching_staffs_map = {s.id: NonTeachingStaffData(s.id, s.first_name, s.last_name) for s in db_non_teaching_staffs}
    from backend.app.models.school import School
    sch_limits = {}
    if school_id is not None:
        school_obj = db.execute(select(School).filter(School.id == school_id)).scalars().first()
        if school_obj:
            sch_limits["day"] = school_obj.max_pedagogic_weight_per_day
            sch_limits["morning"] = school_obj.max_pedagogic_weight_per_morning
            sch_limits["afternoon"] = school_obj.max_pedagogic_weight_per_afternoon

    divisions_map = {d.id: DivisionData(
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
    timeslots_map = {ts.id: TimeslotData(ts.id, ts.day_of_week, ts.minutes_from_midnight, end_of_day_by_day[ts.day_of_week], noon_boundary_minutes, morning_break_minutes, afternoon_break_minutes) for ts in db_timeslots}

    links_list = [ClassPartLinkData(link.class_part_a_id, link.class_part_b_id) for link in db_links]
    period_to_bit = {p.id: (1 << i) for i, p in enumerate(db_periods)}

    preferences_list = [
        PreferenceData(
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
    # jointure group_demands x courses x preferences perdrait toute demande sans AUCUNE
    # préférence Unsuited applicable (jointure interne classique) — voir plan salles §2.2b et le
    # spike `spike_group_capacity_unsuited_3way.py`. resource_id=-1 : jamais un vrai id de
    # Classroom (toujours positif, auto-incrémenté).
    preferences_list.append(PreferenceData(
        id=-1, resource_type="__SENTINEL__", resource_id=-1, timeslot_id=-1,
        preference_level="Neutral", week_type="W", period_ids=[], period_mask=0,
    ))
    constraints_list = [
        ResourceConstraintData(
            id=rc.id,
            resource_type=rc.resource_type,
            resource_id=rc.resource_id,
            is_optional=False,  # Default for ResourceConstraint since it doesn't have it
            max_hours_per_day=rc.max_hours_per_day,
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
        ResourceConstraintData(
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
            # `.name`, PAS `.value` : SQLAlchemy stocke un `Enum` Python par le NOM du membre
            # (`B_BEFORE_A`), pas par sa valeur (`WeeklyOrderEnum.B_BEFORE_A.value ==
            # "b_before_a"`, en minuscules dans la définition de la classe) — vérifié
            # empiriquement par un aller-retour BDD. `constraints.py` (subject_weekly_order_*/
            # subject_max_separation_successive_days_*) compare contre des littéraux MAJUSCULES
            # (`"B_BEFORE_A"`, `"SUCCESSIVE_DAYS"`), donc `.value` ici produisait une chaîne qui
            # ne correspondait JAMAIS à ce qui est réellement stocké — ces 4 contraintes ne se
            # déclenchaient donc jamais en production. `group_course_order` était déjà correct en
            # pratique (`GroupCourseOrderEnum` a des valeurs MAJUSCULES identiques à leurs noms),
            # mais harmonisé en `.name` ici aussi par cohérence/robustesse.
            weekly_order=rc.weekly_order.name if rc.weekly_order else "NONE",
            group_course_order=rc.group_course_order.name if rc.group_course_order else "NONE",
            max_separation=rc.max_separation.name if rc.max_separation else "NONE",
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
        CourseToCourseConstraintData(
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

        # Salle (voir plan salles §2.1) : leaf_classroom_ids est un simple fait, pas une variable
        # de décision — pas de risque "pinned to null" ici (contrairement à l'ancien classroom),
        # donc pas de salle virtuelle nécessaire pour un cours épinglé sans salle.
        leaf_classroom_ids = [
            r.classroom_id for r in c.classroom_requirements if not r.classroom.children_classrooms
        ]
        for r in c.classroom_requirements:
            if not r.classroom.children_classrooms:
                continue  # salle-feuille précise, déjà comptée ci-dessus
            group_demands_list.append(GroupDemandData(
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
        # même valeur — la cascade au write-back peut donc reporter sans ambiguïté la lettre
        # choisie par le solveur à tous les enfants.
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
        courses_list.append(CourseData(
            id=c.id,
            subject_id=c.subject_id,
            teacher_ids=[t.id for t in c.teachers if t.id in teachers_map],
            non_teaching_staff_ids=[s.id for s in c.non_teaching_staffs if s.id in non_teaching_staffs_map],
            division_ids=[d.id for d in c.divisions if d.id in divisions_map],
            timeslot_id=c.timeslot_id if c.timeslot_id else None,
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
        ))

    return CoursePlacementProblemData(
        teachers=list(teachers_map.values()),
        non_teaching_staffs=list(non_teaching_staffs_map.values()),
        divisions=list(divisions_map.values()),
        timeslots=list(timeslots_map.values()),
        courses=courses_list,
        class_part_links=links_list,
        preferences=preferences_list,
        resource_constraints=constraints_list,
        course_to_course_constraints=course_constraints_list,
        group_demands=group_demands_list,
    )
