//! Contraintes `solverforge` miroir de `timefold_engine/room_constraints.py`
//! (plan_migration_multi_solver.md §2.2) — portées une à une, vérifiées par paramétrisation des
//! tests Python existants (`test_solver.py`), même discipline que `course_placement/constraints.rs`.
//!
//! Second lot : la famille `teacher_room_continuity_*`/`division_room_continuity_*` (4 contraintes
//! — voir plus bas pour chacune).

use solverforge::prelude::*;
use solverforge::stream::collector::{collect_vec, CollectedVec};
use solverforge::stream::joiner::{equal_bi, equal_on, filtering_on};
use solverforge::stream::relational::{operator::Pair, Leaf};

use crate::classroom_assignment::domain::{
    Classroom, FixedRoomBooking, Preference, RoomAssignment, RoomOptimizationSettings, Schedule,
};
use crate::course_placement::{periods_overlap, weeks_overlap};

fn end_minutes(start: i64, duration: i64) -> i64 {
    start + duration
}

fn not_overlapping(a_start: i64, a_dur: i64, b_start: i64, b_dur: i64) -> bool {
    a_start >= end_minutes(b_start, b_dur) || b_start >= end_minutes(a_start, a_dur)
}

/// Miroir exact de `room_constraints.py::_rooms_overlap` — les 5 conditions de chevauchement
/// (mêmes que `leaf_classroom_conflict` côté COURSE_PLACEMENT) : jour, semaine (`weeks_overlap`,
/// réutilisée depuis `course_placement` — même raisonnement de partage que côté Python, où
/// `room_constraints.py` importe cette fonction depuis `constraints.py`), période
/// (`periods_overlap`), puis chevauchement horaire réel.
#[allow(clippy::too_many_arguments)]
pub fn rooms_overlap(
    day1: i64, week1: &str, period1: i64, start1: i64, dur1: i64,
    day2: i64, week2: &str, period2: i64, start2: i64, dur2: i64,
) -> bool {
    if day1 != day2 {
        return false;
    }
    if !weeks_overlap(week1, week2) {
        return false;
    }
    if !periods_overlap(period1, period2) {
        return false;
    }
    !not_overlapping(start1, dur1, start2, dur2)
}

/// Miroir de `room_constraints.py::_assignments_overlap` (inlinée — `rooms_overlap` prend déjà des
/// args scalaires, pas besoin d'un wrapper nommé séparé côté Rust).
fn assignments_overlap(a1: &RoomAssignment, a2: &RoomAssignment) -> bool {
    rooms_overlap(
        a1.day_of_week, &a1.week_type, a1.period_mask, a1.minutes_from_midnight, a1.duration_minutes,
        a2.day_of_week, &a2.week_type, a2.period_mask, a2.minutes_from_midnight, a2.duration_minutes,
    )
}

/// Miroir de `room_constraints.py::_assignment_overlaps_booking`.
fn assignment_overlaps_booking(a: &RoomAssignment, b: &FixedRoomBooking) -> bool {
    rooms_overlap(
        a.day_of_week, &a.week_type, a.period_mask, a.minutes_from_midnight, a.duration_minutes,
        b.day_of_week, &b.week_type, b.period_mask, b.minutes_from_midnight, b.duration_minutes,
    )
}

/// Miroir de `room_constraints.py::room_conflict_between_assignments` — PAS de `hierarchy_overlap`
/// ici (voir le docstring Python : deux enfants d'un même cours composé DOIVENT être traités en
/// conflit normal, c'est ce qui les force vers des salles distinctes), à la différence de
/// `leaf_classroom_conflict` côté COURSE_PLACEMENT. `for_each_unique_pair(..., Joiners.equal(...))`
/// côté Python (jointure ET dédoublonnage en une étape) devient ici le motif déjà établi côté
/// `leaf_classroom_conflict` (self-join dédoublonné par `id <`), suivi d'un filtre explicite sur
/// l'égalité de `classroom_idx` (équivalent à la clé d'égalité Python, sentinelle `-1` incluse :
/// ici `is_some() && ==` exclut directement la paire non-assignée/non-assignée que la sentinelle
/// Python excluait aussi via son filtre `a1.classroom is not None and a2.classroom is not None`).
pub fn room_conflict_between_assignments() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .join((
            ConstraintFactory::<Schedule, HardSoftScore>::new().for_each(Schedule::assignments()),
            |left: &RoomAssignment, right: &RoomAssignment| left.id < right.id,
        ))
        .filter(|a1: &RoomAssignment, a2: &RoomAssignment| {
            a1.classroom_idx.is_some() && a1.classroom_idx == a2.classroom_idx
        })
        .filter(assignments_overlap)
        .penalize(HardSoftScore::of_hard(1000))
        .named("Room conflict between assignments")
}

/// Miroir de `room_constraints.py::room_conflict_with_fixed_booking`.
pub fn room_conflict_with_fixed_booking() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_some())
        .join((
            Schedule::fixed_bookings(),
            equal_bi(
                |a: &RoomAssignment| a.classroom_idx,
                |b: &FixedRoomBooking| Some(b.classroom_idx),
            ),
        ))
        .filter(assignment_overlaps_booking)
        .penalize(HardSoftScore::of_hard(1000))
        .named("Room conflict with fixed booking")
}

/// Miroir de `room_constraints.py::room_capacity_hard` — jointure contre `Classroom` nécessaire
/// (contrairement aux deux contraintes précédentes) pour lire `capacity`, pas seulement comparer
/// des index.
pub fn room_capacity_hard() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_some() && a.effective_headcount.is_some())
        .join((
            Schedule::classrooms(),
            equal_bi(|a: &RoomAssignment| a.classroom_idx, |c: &Classroom| Some(c.id)),
        ))
        .filter(|a: &RoomAssignment, c: &Classroom| {
            c.capacity.is_some() && a.effective_headcount.unwrap() > c.capacity.unwrap()
        })
        .penalize(HardSoftScore::of_hard(1000))
        .named("Room capacity exceeded")
}

/// Miroir de `room_constraints.py::unassigned_room_assignment_penalty` — `for_each` suffit (PAS
/// `for_each_including_unassigned`, qui n'existe pas côté `solverforge` : `for_each` inclut déjà
/// les entités non assignées, confirmé par `penalize_unassigned_course` côté COURSE_PLACEMENT).
pub fn unassigned_room_assignment_penalty() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_none())
        .penalize(HardSoftScore::ONE_HARD)
        .named("Unassigned room assignment")
}

/// Miroir de `room_constraints.py::room_preference_hard` — jointure sur `timeslot_idx` (entier de
/// corrélation scalaire, PAS `Option`, voir domain.rs : `equal_bi` accepte directement des clés
/// `usize` brutes, pas seulement `Option<usize>` — voir sa doc, exemple `Employee.id`/
/// `Task.assigned_to`).
pub fn room_preference_hard() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_some())
        .join((
            Schedule::preferences(),
            equal_bi(|a: &RoomAssignment| a.timeslot_idx, |p: &Preference| p.timeslot_idx),
        ))
        .filter(|a: &RoomAssignment, p: &Preference| {
            p.resource_type == "Classroom"
                && p.preference_level == "Unsuited"
                && p.resource_id == a.classroom_idx.unwrap() as i64
                && weeks_overlap(&a.week_type, &p.week_type)
                && periods_overlap(a.period_mask, p.period_mask)
        })
        .penalize(HardSoftScore::of_hard(1000))
        .named("Room preference unsuited")
}

/// Miroir de `room_constraints.py::room_preference_soft_penalty` — copie structurelle exacte de
/// `room_preference_hard`, `preference_level` et poids seuls changés.
pub fn room_preference_soft_penalty() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_some())
        .join((
            Schedule::preferences(),
            equal_bi(|a: &RoomAssignment| a.timeslot_idx, |p: &Preference| p.timeslot_idx),
        ))
        .filter(|a: &RoomAssignment, p: &Preference| {
            p.resource_type == "Classroom"
                && p.preference_level == "Undesirable"
                && p.resource_id == a.classroom_idx.unwrap() as i64
                && weeks_overlap(&a.week_type, &p.week_type)
                && periods_overlap(a.period_mask, p.period_mask)
        })
        .penalize(HardSoftScore::of_soft(10))
        .named("Room preference undesirable")
}

/// Miroir de `room_constraints.py::room_preference_soft_reward` — copie structurelle exacte,
/// `preference_level` et `.reward()` au lieu de `.penalize()`.
pub fn room_preference_soft_reward() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_some())
        .join((
            Schedule::preferences(),
            equal_bi(|a: &RoomAssignment| a.timeslot_idx, |p: &Preference| p.timeslot_idx),
        ))
        .filter(|a: &RoomAssignment, p: &Preference| {
            p.resource_type == "Classroom"
                && p.preference_level == "Preferred"
                && p.resource_id == a.classroom_idx.unwrap() as i64
                && weeks_overlap(&a.week_type, &p.week_type)
                && periods_overlap(a.period_mask, p.period_mask)
        })
        .reward(HardSoftScore::of_soft(10))
        .named("Room preference preferred")
}

/// Miroir de `room_constraints.py::teacher_preferred_classroom_reward` — aucune jointure
/// nécessaire, `teacher_preferred_classroom_ids` est déjà porté par `RoomAssignment` lui-même
/// (précalculé côté `gather_*`/binding PyO3, comme l'original Python).
pub fn teacher_preferred_classroom_reward() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| {
            a.classroom_idx.is_some_and(|idx| a.teacher_preferred_classroom_ids.contains(&idx))
        })
        .reward(HardSoftScore::ONE_SOFT)
        .named("Teacher preferred classroom reward")
}

/// Miroir de `room_constraints.py::division_preferred_classroom_reward`.
pub fn division_preferred_classroom_reward() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| {
            a.classroom_idx.is_some_and(|idx| a.division_preferred_classroom_ids.contains(&idx))
        })
        .reward(HardSoftScore::ONE_SOFT)
        .named("Division preferred classroom reward")
}

// ==========================================
// CONTINUITÉ DE SALLE (second lot) — miroir de la section éponyme de `room_constraints.py`.
// "Cours consécutif" = le prochain cours RÉEL de ce jour pour cette personne, même à travers un
// trou (heure libre), pas seulement un enchaînement sans trou.
// ==========================================

/// Une ligne de `rows` (groupe de `teacher_room_continuity_penalty`/`division_room_continuity_
/// penalty` ci-dessous) — valeurs SCALAIRES d'un `RoomAssignment` assigné, PLUS `optimize_target`
/// dupliqué depuis l'unique `RoomOptimizationSettings` jointe (même discipline que
/// `GroupCapacityRow` côté `course_placement` : un `Collector` ne peut renvoyer que des valeurs,
/// jamais une référence liée à l'itération).
struct ContinuityRow {
    id: usize,
    minutes_from_midnight: i64,
    duration_minutes: i64,
    week_type: String,
    period_mask: i64,
    classroom_idx: usize,
    teacher_ids: Vec<usize>,
    division_ids: Vec<usize>,
    optimize_target: String,
}

/// Miroir de `room_constraints.py::_count_room_continuity_breaks` — algorithme pur, zéro
/// dépendance au crate `solverforge` (même raisonnement que `cluster_group_capacity_excess` côté
/// `course_placement`) : explose par personne, trie par `(minutes_from_midnight, id)`, ne compare
/// que les VRAIS voisins consécutifs (pas toutes les paires). `person_ids` généralise le `getattr
/// (a, id_field)` Python (`'teacher_ids'` ou `'division_ids'`) en un accesseur, puisque Rust n'a
/// pas d'équivalent direct à `getattr` par nom de champ dynamique.
fn count_room_continuity_breaks(
    rows: &CollectedVec<ContinuityRow>,
    person_ids: impl Fn(&ContinuityRow) -> &[usize],
) -> i64 {
    use std::collections::HashMap;
    let mut by_person: HashMap<usize, Vec<&ContinuityRow>> = HashMap::new();
    for row in rows.iter() {
        for &pid in person_ids(row) {
            by_person.entry(pid).or_default().push(row);
        }
    }

    let mut breaks = 0i64;
    for courses in by_person.values_mut() {
        courses.sort_by_key(|a| (a.minutes_from_midnight, a.id));
        for i in 0..courses.len() {
            let cur = courses[i];
            let cur_end = end_minutes(cur.minutes_from_midnight, cur.duration_minutes);
            for &nxt in &courses[i + 1..] {
                // Exclut les vraies simultanéités (siblings quantity>1, forcés vers des salles
                // différentes par room_conflict_between_assignments) : pas un déplacement, on
                // continue à chercher le vrai voisin suivant.
                if nxt.minutes_from_midnight < cur_end {
                    continue;
                }
                if weeks_overlap(&cur.week_type, &nxt.week_type) && periods_overlap(cur.period_mask, nxt.period_mask) {
                    if cur.classroom_idx != nxt.classroom_idx {
                        breaks += 1;
                    }
                    break;
                }
            }
        }
    }
    breaks
}

/// Facteur `10 if settings.optimize_target == target else 1` — identique dans les 4 contraintes de
/// continuité (`*_penalty`/`*_with_fixed_booking_*`).
fn continuity_multiplier(optimize_target: &str, target: &str) -> i64 {
    if optimize_target == target { 10 } else { 1 }
}

/// Miroir de `room_constraints.py::teacher_room_continuity_penalty` — `.join(PlanningRoomOptimization
/// Settings)` (SANS `Joiners`, un vrai produit cartésien côté Python) devient ici une jointure
/// `equal_bi` à CLÉ CONSTANTE (voir le commentaire de module de `domain.rs` pour la justification
/// complète) PLACÉE AVANT le `group_by` (plutôt qu'après comme en Python) : `Bi::group_by` n'existe
/// QUE pour un plan de jointure `BiUnaryPlan` (issu d'un `equal`/`equal_bi`/`equal_on`), jamais pour
/// un cross-join par prédicat — `(UniConstraintStream, prédicat toujours vrai)` produirait bien un
/// `Bi`, mais un dont `.group_by()` n'est PAS implémenté (vérifié dans `cross_bi_stream/base.rs` :
/// `group_by` est défini uniquement dans le bloc `impl ... Bi<..., BiUnaryPlan<K,KA,KB>, ...>`).
/// Résultat identique : chaque `RoomAssignment` assigné est apparié à l'unique `RoomOptimization
/// Settings`, puis groupé par jour — l'ordre jointure/group_by n'affecte pas le résultat puisque le
/// cross-join est inconditionnel.
pub fn teacher_room_continuity_penalty() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_some())
        .join((
            Schedule::optimization_settings(),
            equal_bi(|_a: &RoomAssignment| (), |_s: &RoomOptimizationSettings| ()),
        ))
        .group_by(
            |a: &RoomAssignment, _s: &RoomOptimizationSettings| a.day_of_week,
            collect_vec(|(a, s): (&RoomAssignment, &RoomOptimizationSettings)| ContinuityRow {
                id: a.id,
                minutes_from_midnight: a.minutes_from_midnight,
                duration_minutes: a.duration_minutes,
                week_type: a.week_type.clone(),
                period_mask: a.period_mask,
                classroom_idx: a.classroom_idx.unwrap(),
                teacher_ids: a.teacher_ids.clone(),
                division_ids: a.division_ids.clone(),
                optimize_target: s.optimize_target.clone(),
            }),
        )
        .penalize(|_day: &i64, rows: &CollectedVec<ContinuityRow>| {
            let breaks = count_room_continuity_breaks(rows, |r| &r.teacher_ids);
            let multiplier = rows.iter().next().map(|r| continuity_multiplier(&r.optimize_target, "TEACHER")).unwrap_or(1);
            HardSoftScore::of_soft(breaks * multiplier)
        })
        .named("Teacher room continuity")
}

/// Pendant de `teacher_room_continuity_penalty` pour `division_ids`/`"DIVISION"` — voir son
/// commentaire pour la démarche complète.
pub fn division_room_continuity_penalty() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_some())
        .join((
            Schedule::optimization_settings(),
            equal_bi(|_a: &RoomAssignment| (), |_s: &RoomOptimizationSettings| ()),
        ))
        .group_by(
            |a: &RoomAssignment, _s: &RoomOptimizationSettings| a.day_of_week,
            collect_vec(|(a, s): (&RoomAssignment, &RoomOptimizationSettings)| ContinuityRow {
                id: a.id,
                minutes_from_midnight: a.minutes_from_midnight,
                duration_minutes: a.duration_minutes,
                week_type: a.week_type.clone(),
                period_mask: a.period_mask,
                classroom_idx: a.classroom_idx.unwrap(),
                teacher_ids: a.teacher_ids.clone(),
                division_ids: a.division_ids.clone(),
                optimize_target: s.optimize_target.clone(),
            }),
        )
        .penalize(|_day: &i64, rows: &CollectedVec<ContinuityRow>| {
            let breaks = count_room_continuity_breaks(rows, |r| &r.division_ids);
            let multiplier = rows.iter().next().map(|r| continuity_multiplier(&r.optimize_target, "DIVISION")).unwrap_or(1);
            HardSoftScore::of_soft(breaks * multiplier)
        })
        .named("Division room continuity")
}

// ==========================================
// `teacher_room_continuity_with_fixed_booking` / `division_room_continuity_with_fixed_booking` —
// miroir de la section éponyme de `room_constraints.py`. PAS un double anti-join direct :
// `if_exists`/`if_not_exists` n'existe QUE sur `UniConstraintStream` (voir le docstring de
// `subject_default_incompatible_same_day_base` côté `course_placement`, même limite). Décomposé
// ici en QUATRE `IncrementalConstraint` partageant le MÊME `.named()`, par inclusion-exclusion sur
// les deux anti-joins (A = "existe un AUTRE `RoomAssignment` entre la paire", B = "existe un AUTRE
// `FixedRoomBooking` entre la paire") :
//   pénalité(paire) = base · [¬A ∧ ¬B] = base · (1 − [A] − [B] + [A∧B])
// d'où : `_base` (pénalise TOUTE paire candidate) − `_cancel_other_assignment` ([A], récompense)
// − `_cancel_other_booking` ([B], récompense) + `_add_back` ([A∧B], pénalise à nouveau pour ne pas
// annuler deux fois une paire qui a les deux sortes de bloqueur).
//
// Chaque `[X]` ci-dessus est calculé comme un booléen, PAS un compte : les anti-joins Python sont
// des tests d'EXISTENCE (une seule paire peut avoir plusieurs bloqueurs sans que la pénalité
// change), donc chaque terme groupe par PAIRE (`(a.id, b.id)`, `FixedRoomBooking.id` étant
// synthétique — voir domain.rs) et pondère par match de GROUPE (compte ≥ 1 ⇒ un seul "cran" de
// poids), jamais par le compte brut des bloqueurs trouvés — même technique que `cluster_group_
// capacity_excess`/`count_room_continuity_breaks` : réduire un `CollectedVec` à un scalaire fini
// avec la sémantique voulue, plutôt que sommer directement les lignes jointes.
// ==========================================

fn shares_person(ids_a: &[usize], ids_b: &[usize]) -> bool {
    ids_a.iter().any(|pid| ids_b.contains(pid))
}

/// Bornes ordonnées (fin du plus tôt, début du plus tard) de la paire, quel que soit l'ordre
/// d'origine — miroir de `room_constraints.py::_pair_bounds`.
fn pair_bounds(a_start: i64, a_dur: i64, b_start: i64, b_dur: i64) -> (i64, i64) {
    if a_start <= b_start {
        (end_minutes(a_start, a_dur), b_start)
    } else {
        (end_minutes(b_start, b_dur), a_start)
    }
}

/// Miroir de `_teacher_pair_same_day_not_overlapping`/`_division_pair_same_day_not_overlapping`
/// (identiques à part le champ d'id de personne) — généralisé ici via `a_person_ids`/`b_person_ids`
/// en paramètres plutôt que deux fonctions dupliquées.
#[allow(clippy::too_many_arguments)]
fn pair_same_day_not_overlapping(
    a_person_ids: &[usize], a_week: &str, a_period: i64, a_start: i64, a_dur: i64,
    b_person_ids: &[usize], b_week: &str, b_period: i64, b_start: i64, b_dur: i64,
) -> bool {
    if !shares_person(a_person_ids, b_person_ids) {
        return false;
    }
    if !weeks_overlap(a_week, b_week) || !periods_overlap(a_period, b_period) {
        return false;
    }
    not_overlapping(a_start, a_dur, b_start, b_dur)
}

/// Miroir de `_other_assignment_between_teacher`/`_other_assignment_between_division` — `other`
/// est un AUTRE `RoomAssignment` ASSIGNÉ (filtré en amont, voir les contraintes plus bas), d'où
/// l'absence ici du `other.classroom is None` du Python. `other_id`/`a_id` : exclusion explicite de
/// `other == a` — mathématiquement déjà exclue par l'arithmétique de `pair_bounds` (`other.start`
/// ne peut jamais tomber strictement entre les bornes de sa PROPRE paire), gardée ici uniquement
/// pour rester un miroir fidèle du Python (défensif, coût nul).
#[allow(clippy::too_many_arguments)]
fn other_assignment_between(
    a_id: usize, a_person_ids: &[usize], a_day: i64, a_week: &str, a_period: i64, a_start: i64, a_dur: i64,
    b_person_ids: &[usize], b_start: i64, b_dur: i64,
    other_id: usize, other_person_ids: &[usize], other_day: i64, other_week: &str, other_period: i64, other_start: i64,
) -> bool {
    if other_id == a_id {
        return false;
    }
    if !(shares_person(other_person_ids, a_person_ids) || shares_person(other_person_ids, b_person_ids)) {
        return false;
    }
    if other_day != a_day {
        return false;
    }
    if !weeks_overlap(other_week, a_week) || !periods_overlap(other_period, a_period) {
        return false;
    }
    let (earlier_end, later_start) = pair_bounds(a_start, a_dur, b_start, b_dur);
    earlier_end <= other_start && other_start < later_start
}

/// Miroir de `_other_booking_between_teacher`/`_other_booking_between_division` — PAS d'exclusion
/// `other == b` explicite (l'original Python n'en a pas non plus : exclue par la même arithmétique
/// de bornes strictes que pour `other_assignment_between`, voir son commentaire).
#[allow(clippy::too_many_arguments)]
fn other_booking_between(
    a_person_ids: &[usize], a_day: i64, a_week: &str, a_period: i64, a_start: i64, a_dur: i64,
    b_person_ids: &[usize], b_start: i64, b_dur: i64,
    other_person_ids: &[usize], other_day: i64, other_week: &str, other_period: i64, other_start: i64,
) -> bool {
    if !(shares_person(other_person_ids, a_person_ids) || shares_person(other_person_ids, b_person_ids)) {
        return false;
    }
    if other_day != a_day {
        return false;
    }
    if !weeks_overlap(other_week, a_week) || !periods_overlap(other_period, a_period) {
        return false;
    }
    let (earlier_end, later_start) = pair_bounds(a_start, a_dur, b_start, b_dur);
    earlier_end <= other_start && other_start < later_start
}

/// Une ligne de `rows` (groupe par paire `(a.id, b.id)` des 3 contraintes `_cancel_*`/`_add_back`
/// ci-dessous) — seul `optimize_target` est nécessaire (le poids ne dépend QUE de lui, le compte de
/// lignes n'important pas, voir le commentaire de section ci-dessus).
struct PairMultiplierRow {
    optimize_target: String,
}

pub fn teacher_room_continuity_with_fixed_booking_base() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_some())
        .join((
            Schedule::fixed_bookings(),
            equal_bi(|a: &RoomAssignment| a.day_of_week, |b: &FixedRoomBooking| b.day_of_week),
        ))
        .filter(|a: &RoomAssignment, b: &FixedRoomBooking| {
            pair_same_day_not_overlapping(
                &a.teacher_ids, &a.week_type, a.period_mask, a.minutes_from_midnight, a.duration_minutes,
                &b.teacher_ids, &b.week_type, b.period_mask, b.minutes_from_midnight, b.duration_minutes,
            )
        })
        .filter(|a: &RoomAssignment, b: &FixedRoomBooking| a.classroom_idx.unwrap() != b.classroom_idx)
        .join((
            Schedule::optimization_settings(),
            equal_on(
                |_row: &Pair<Leaf<'_, RoomAssignment>, Leaf<'_, FixedRoomBooking>>| (),
                |_s: &Leaf<'_, RoomOptimizationSettings>| (),
            ),
        ))
        .penalize(|_a: &RoomAssignment, _b: &FixedRoomBooking, s: &RoomOptimizationSettings| {
            HardSoftScore::of_soft(continuity_multiplier(&s.optimize_target, "TEACHER"))
        })
        .named("Teacher room continuity with fixed booking")
}

pub fn teacher_room_continuity_with_fixed_booking_cancel_other_assignment() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_some())
        .join((
            Schedule::fixed_bookings(),
            equal_bi(|a: &RoomAssignment| a.day_of_week, |b: &FixedRoomBooking| b.day_of_week),
        ))
        .filter(|a: &RoomAssignment, b: &FixedRoomBooking| {
            pair_same_day_not_overlapping(
                &a.teacher_ids, &a.week_type, a.period_mask, a.minutes_from_midnight, a.duration_minutes,
                &b.teacher_ids, &b.week_type, b.period_mask, b.minutes_from_midnight, b.duration_minutes,
            )
        })
        .filter(|a: &RoomAssignment, b: &FixedRoomBooking| a.classroom_idx.unwrap() != b.classroom_idx)
        .join((
            Schedule::optimization_settings(),
            equal_on(
                |_row: &Pair<Leaf<'_, RoomAssignment>, Leaf<'_, FixedRoomBooking>>| (),
                |_s: &Leaf<'_, RoomOptimizationSettings>| (),
            ),
        ))
        .join((
            ConstraintFactory::<Schedule, HardSoftScore>::new()
                .for_each(Schedule::assignments())
                .filter(|other: &RoomAssignment| other.classroom_idx.is_some()),
            filtering_on(
                |row: &Pair<Pair<Leaf<'_, RoomAssignment>, Leaf<'_, FixedRoomBooking>>, Leaf<'_, RoomOptimizationSettings>>,
                 other: &Leaf<'_, RoomAssignment>| {
                    let a = &row.left.left.entity;
                    let b = &row.left.right.entity;
                    other_assignment_between(
                        a.id, &a.teacher_ids, a.day_of_week, &a.week_type, a.period_mask, a.minutes_from_midnight, a.duration_minutes,
                        &b.teacher_ids, b.minutes_from_midnight, b.duration_minutes,
                        other.entity.id, &other.entity.teacher_ids, other.entity.day_of_week, &other.entity.week_type, other.entity.period_mask, other.entity.minutes_from_midnight,
                    )
                },
            ),
        ))
        .group_by(
            |a: &RoomAssignment, b: &FixedRoomBooking, _s: &RoomOptimizationSettings, _other: &RoomAssignment| (a.id, b.id),
            collect_vec(|(_a, _b, s, _other): (&RoomAssignment, &FixedRoomBooking, &RoomOptimizationSettings, &RoomAssignment)| {
                PairMultiplierRow { optimize_target: s.optimize_target.clone() }
            }),
        )
        .reward(|_key: &(usize, usize), rows: &CollectedVec<PairMultiplierRow>| {
            let multiplier = rows.iter().next().map(|r| continuity_multiplier(&r.optimize_target, "TEACHER")).unwrap_or(1);
            HardSoftScore::of_soft(multiplier)
        })
        .named("Teacher room continuity with fixed booking")
}

pub fn teacher_room_continuity_with_fixed_booking_cancel_other_booking() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_some())
        .join((
            Schedule::fixed_bookings(),
            equal_bi(|a: &RoomAssignment| a.day_of_week, |b: &FixedRoomBooking| b.day_of_week),
        ))
        .filter(|a: &RoomAssignment, b: &FixedRoomBooking| {
            pair_same_day_not_overlapping(
                &a.teacher_ids, &a.week_type, a.period_mask, a.minutes_from_midnight, a.duration_minutes,
                &b.teacher_ids, &b.week_type, b.period_mask, b.minutes_from_midnight, b.duration_minutes,
            )
        })
        .filter(|a: &RoomAssignment, b: &FixedRoomBooking| a.classroom_idx.unwrap() != b.classroom_idx)
        .join((
            Schedule::optimization_settings(),
            equal_on(
                |_row: &Pair<Leaf<'_, RoomAssignment>, Leaf<'_, FixedRoomBooking>>| (),
                |_s: &Leaf<'_, RoomOptimizationSettings>| (),
            ),
        ))
        .join((
            Schedule::fixed_bookings(),
            filtering_on(
                |row: &Pair<Pair<Leaf<'_, RoomAssignment>, Leaf<'_, FixedRoomBooking>>, Leaf<'_, RoomOptimizationSettings>>,
                 other: &Leaf<'_, FixedRoomBooking>| {
                    let a = &row.left.left.entity;
                    let b = &row.left.right.entity;
                    other_booking_between(
                        &a.teacher_ids, a.day_of_week, &a.week_type, a.period_mask, a.minutes_from_midnight, a.duration_minutes,
                        &b.teacher_ids, b.minutes_from_midnight, b.duration_minutes,
                        &other.entity.teacher_ids, other.entity.day_of_week, &other.entity.week_type, other.entity.period_mask, other.entity.minutes_from_midnight,
                    )
                },
            ),
        ))
        .group_by(
            |a: &RoomAssignment, b: &FixedRoomBooking, _s: &RoomOptimizationSettings, _other: &FixedRoomBooking| (a.id, b.id),
            collect_vec(|(_a, _b, s, _other): (&RoomAssignment, &FixedRoomBooking, &RoomOptimizationSettings, &FixedRoomBooking)| {
                PairMultiplierRow { optimize_target: s.optimize_target.clone() }
            }),
        )
        .reward(|_key: &(usize, usize), rows: &CollectedVec<PairMultiplierRow>| {
            let multiplier = rows.iter().next().map(|r| continuity_multiplier(&r.optimize_target, "TEACHER")).unwrap_or(1);
            HardSoftScore::of_soft(multiplier)
        })
        .named("Teacher room continuity with fixed booking")
}

pub fn teacher_room_continuity_with_fixed_booking_add_back() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_some())
        .join((
            Schedule::fixed_bookings(),
            equal_bi(|a: &RoomAssignment| a.day_of_week, |b: &FixedRoomBooking| b.day_of_week),
        ))
        .filter(|a: &RoomAssignment, b: &FixedRoomBooking| {
            pair_same_day_not_overlapping(
                &a.teacher_ids, &a.week_type, a.period_mask, a.minutes_from_midnight, a.duration_minutes,
                &b.teacher_ids, &b.week_type, b.period_mask, b.minutes_from_midnight, b.duration_minutes,
            )
        })
        .filter(|a: &RoomAssignment, b: &FixedRoomBooking| a.classroom_idx.unwrap() != b.classroom_idx)
        .join((
            Schedule::optimization_settings(),
            equal_on(
                |_row: &Pair<Leaf<'_, RoomAssignment>, Leaf<'_, FixedRoomBooking>>| (),
                |_s: &Leaf<'_, RoomOptimizationSettings>| (),
            ),
        ))
        .join((
            ConstraintFactory::<Schedule, HardSoftScore>::new()
                .for_each(Schedule::assignments())
                .filter(|other: &RoomAssignment| other.classroom_idx.is_some()),
            filtering_on(
                |row: &Pair<Pair<Leaf<'_, RoomAssignment>, Leaf<'_, FixedRoomBooking>>, Leaf<'_, RoomOptimizationSettings>>,
                 other: &Leaf<'_, RoomAssignment>| {
                    let a = &row.left.left.entity;
                    let b = &row.left.right.entity;
                    other_assignment_between(
                        a.id, &a.teacher_ids, a.day_of_week, &a.week_type, a.period_mask, a.minutes_from_midnight, a.duration_minutes,
                        &b.teacher_ids, b.minutes_from_midnight, b.duration_minutes,
                        other.entity.id, &other.entity.teacher_ids, other.entity.day_of_week, &other.entity.week_type, other.entity.period_mask, other.entity.minutes_from_midnight,
                    )
                },
            ),
        ))
        .join((
            Schedule::fixed_bookings(),
            filtering_on(
                |row: &Pair<Pair<Pair<Leaf<'_, RoomAssignment>, Leaf<'_, FixedRoomBooking>>, Leaf<'_, RoomOptimizationSettings>>, Leaf<'_, RoomAssignment>>,
                 other_booking: &Leaf<'_, FixedRoomBooking>| {
                    let a = &row.left.left.left.entity;
                    let b = &row.left.left.right.entity;
                    other_booking_between(
                        &a.teacher_ids, a.day_of_week, &a.week_type, a.period_mask, a.minutes_from_midnight, a.duration_minutes,
                        &b.teacher_ids, b.minutes_from_midnight, b.duration_minutes,
                        &other_booking.entity.teacher_ids, other_booking.entity.day_of_week, &other_booking.entity.week_type, other_booking.entity.period_mask, other_booking.entity.minutes_from_midnight,
                    )
                },
            ),
        ))
        .group_by(
            |a: &RoomAssignment, b: &FixedRoomBooking, _s: &RoomOptimizationSettings, _other_a: &RoomAssignment, _other_b: &FixedRoomBooking| (a.id, b.id),
            collect_vec(
                |(_a, _b, s, _other_a, _other_b): (&RoomAssignment, &FixedRoomBooking, &RoomOptimizationSettings, &RoomAssignment, &FixedRoomBooking)| {
                    PairMultiplierRow { optimize_target: s.optimize_target.clone() }
                },
            ),
        )
        .penalize(|_key: &(usize, usize), rows: &CollectedVec<PairMultiplierRow>| {
            let multiplier = rows.iter().next().map(|r| continuity_multiplier(&r.optimize_target, "TEACHER")).unwrap_or(1);
            HardSoftScore::of_soft(multiplier)
        })
        .named("Teacher room continuity with fixed booking")
}

pub fn division_room_continuity_with_fixed_booking_base() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_some())
        .join((
            Schedule::fixed_bookings(),
            equal_bi(|a: &RoomAssignment| a.day_of_week, |b: &FixedRoomBooking| b.day_of_week),
        ))
        .filter(|a: &RoomAssignment, b: &FixedRoomBooking| {
            pair_same_day_not_overlapping(
                &a.division_ids, &a.week_type, a.period_mask, a.minutes_from_midnight, a.duration_minutes,
                &b.division_ids, &b.week_type, b.period_mask, b.minutes_from_midnight, b.duration_minutes,
            )
        })
        .filter(|a: &RoomAssignment, b: &FixedRoomBooking| a.classroom_idx.unwrap() != b.classroom_idx)
        .join((
            Schedule::optimization_settings(),
            equal_on(
                |_row: &Pair<Leaf<'_, RoomAssignment>, Leaf<'_, FixedRoomBooking>>| (),
                |_s: &Leaf<'_, RoomOptimizationSettings>| (),
            ),
        ))
        .penalize(|_a: &RoomAssignment, _b: &FixedRoomBooking, s: &RoomOptimizationSettings| {
            HardSoftScore::of_soft(continuity_multiplier(&s.optimize_target, "DIVISION"))
        })
        .named("Division room continuity with fixed booking")
}

pub fn division_room_continuity_with_fixed_booking_cancel_other_assignment() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_some())
        .join((
            Schedule::fixed_bookings(),
            equal_bi(|a: &RoomAssignment| a.day_of_week, |b: &FixedRoomBooking| b.day_of_week),
        ))
        .filter(|a: &RoomAssignment, b: &FixedRoomBooking| {
            pair_same_day_not_overlapping(
                &a.division_ids, &a.week_type, a.period_mask, a.minutes_from_midnight, a.duration_minutes,
                &b.division_ids, &b.week_type, b.period_mask, b.minutes_from_midnight, b.duration_minutes,
            )
        })
        .filter(|a: &RoomAssignment, b: &FixedRoomBooking| a.classroom_idx.unwrap() != b.classroom_idx)
        .join((
            Schedule::optimization_settings(),
            equal_on(
                |_row: &Pair<Leaf<'_, RoomAssignment>, Leaf<'_, FixedRoomBooking>>| (),
                |_s: &Leaf<'_, RoomOptimizationSettings>| (),
            ),
        ))
        .join((
            ConstraintFactory::<Schedule, HardSoftScore>::new()
                .for_each(Schedule::assignments())
                .filter(|other: &RoomAssignment| other.classroom_idx.is_some()),
            filtering_on(
                |row: &Pair<Pair<Leaf<'_, RoomAssignment>, Leaf<'_, FixedRoomBooking>>, Leaf<'_, RoomOptimizationSettings>>,
                 other: &Leaf<'_, RoomAssignment>| {
                    let a = &row.left.left.entity;
                    let b = &row.left.right.entity;
                    other_assignment_between(
                        a.id, &a.division_ids, a.day_of_week, &a.week_type, a.period_mask, a.minutes_from_midnight, a.duration_minutes,
                        &b.division_ids, b.minutes_from_midnight, b.duration_minutes,
                        other.entity.id, &other.entity.division_ids, other.entity.day_of_week, &other.entity.week_type, other.entity.period_mask, other.entity.minutes_from_midnight,
                    )
                },
            ),
        ))
        .group_by(
            |a: &RoomAssignment, b: &FixedRoomBooking, _s: &RoomOptimizationSettings, _other: &RoomAssignment| (a.id, b.id),
            collect_vec(|(_a, _b, s, _other): (&RoomAssignment, &FixedRoomBooking, &RoomOptimizationSettings, &RoomAssignment)| {
                PairMultiplierRow { optimize_target: s.optimize_target.clone() }
            }),
        )
        .reward(|_key: &(usize, usize), rows: &CollectedVec<PairMultiplierRow>| {
            let multiplier = rows.iter().next().map(|r| continuity_multiplier(&r.optimize_target, "DIVISION")).unwrap_or(1);
            HardSoftScore::of_soft(multiplier)
        })
        .named("Division room continuity with fixed booking")
}

pub fn division_room_continuity_with_fixed_booking_cancel_other_booking() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_some())
        .join((
            Schedule::fixed_bookings(),
            equal_bi(|a: &RoomAssignment| a.day_of_week, |b: &FixedRoomBooking| b.day_of_week),
        ))
        .filter(|a: &RoomAssignment, b: &FixedRoomBooking| {
            pair_same_day_not_overlapping(
                &a.division_ids, &a.week_type, a.period_mask, a.minutes_from_midnight, a.duration_minutes,
                &b.division_ids, &b.week_type, b.period_mask, b.minutes_from_midnight, b.duration_minutes,
            )
        })
        .filter(|a: &RoomAssignment, b: &FixedRoomBooking| a.classroom_idx.unwrap() != b.classroom_idx)
        .join((
            Schedule::optimization_settings(),
            equal_on(
                |_row: &Pair<Leaf<'_, RoomAssignment>, Leaf<'_, FixedRoomBooking>>| (),
                |_s: &Leaf<'_, RoomOptimizationSettings>| (),
            ),
        ))
        .join((
            Schedule::fixed_bookings(),
            filtering_on(
                |row: &Pair<Pair<Leaf<'_, RoomAssignment>, Leaf<'_, FixedRoomBooking>>, Leaf<'_, RoomOptimizationSettings>>,
                 other: &Leaf<'_, FixedRoomBooking>| {
                    let a = &row.left.left.entity;
                    let b = &row.left.right.entity;
                    other_booking_between(
                        &a.division_ids, a.day_of_week, &a.week_type, a.period_mask, a.minutes_from_midnight, a.duration_minutes,
                        &b.division_ids, b.minutes_from_midnight, b.duration_minutes,
                        &other.entity.division_ids, other.entity.day_of_week, &other.entity.week_type, other.entity.period_mask, other.entity.minutes_from_midnight,
                    )
                },
            ),
        ))
        .group_by(
            |a: &RoomAssignment, b: &FixedRoomBooking, _s: &RoomOptimizationSettings, _other: &FixedRoomBooking| (a.id, b.id),
            collect_vec(|(_a, _b, s, _other): (&RoomAssignment, &FixedRoomBooking, &RoomOptimizationSettings, &FixedRoomBooking)| {
                PairMultiplierRow { optimize_target: s.optimize_target.clone() }
            }),
        )
        .reward(|_key: &(usize, usize), rows: &CollectedVec<PairMultiplierRow>| {
            let multiplier = rows.iter().next().map(|r| continuity_multiplier(&r.optimize_target, "DIVISION")).unwrap_or(1);
            HardSoftScore::of_soft(multiplier)
        })
        .named("Division room continuity with fixed booking")
}

pub fn division_room_continuity_with_fixed_booking_add_back() -> impl IncrementalConstraint<Schedule, HardSoftScore> {
    ConstraintFactory::<Schedule, HardSoftScore>::new()
        .for_each(Schedule::assignments())
        .filter(|a: &RoomAssignment| a.classroom_idx.is_some())
        .join((
            Schedule::fixed_bookings(),
            equal_bi(|a: &RoomAssignment| a.day_of_week, |b: &FixedRoomBooking| b.day_of_week),
        ))
        .filter(|a: &RoomAssignment, b: &FixedRoomBooking| {
            pair_same_day_not_overlapping(
                &a.division_ids, &a.week_type, a.period_mask, a.minutes_from_midnight, a.duration_minutes,
                &b.division_ids, &b.week_type, b.period_mask, b.minutes_from_midnight, b.duration_minutes,
            )
        })
        .filter(|a: &RoomAssignment, b: &FixedRoomBooking| a.classroom_idx.unwrap() != b.classroom_idx)
        .join((
            Schedule::optimization_settings(),
            equal_on(
                |_row: &Pair<Leaf<'_, RoomAssignment>, Leaf<'_, FixedRoomBooking>>| (),
                |_s: &Leaf<'_, RoomOptimizationSettings>| (),
            ),
        ))
        .join((
            ConstraintFactory::<Schedule, HardSoftScore>::new()
                .for_each(Schedule::assignments())
                .filter(|other: &RoomAssignment| other.classroom_idx.is_some()),
            filtering_on(
                |row: &Pair<Pair<Leaf<'_, RoomAssignment>, Leaf<'_, FixedRoomBooking>>, Leaf<'_, RoomOptimizationSettings>>,
                 other: &Leaf<'_, RoomAssignment>| {
                    let a = &row.left.left.entity;
                    let b = &row.left.right.entity;
                    other_assignment_between(
                        a.id, &a.division_ids, a.day_of_week, &a.week_type, a.period_mask, a.minutes_from_midnight, a.duration_minutes,
                        &b.division_ids, b.minutes_from_midnight, b.duration_minutes,
                        other.entity.id, &other.entity.division_ids, other.entity.day_of_week, &other.entity.week_type, other.entity.period_mask, other.entity.minutes_from_midnight,
                    )
                },
            ),
        ))
        .join((
            Schedule::fixed_bookings(),
            filtering_on(
                |row: &Pair<Pair<Pair<Leaf<'_, RoomAssignment>, Leaf<'_, FixedRoomBooking>>, Leaf<'_, RoomOptimizationSettings>>, Leaf<'_, RoomAssignment>>,
                 other_booking: &Leaf<'_, FixedRoomBooking>| {
                    let a = &row.left.left.left.entity;
                    let b = &row.left.left.right.entity;
                    other_booking_between(
                        &a.division_ids, a.day_of_week, &a.week_type, a.period_mask, a.minutes_from_midnight, a.duration_minutes,
                        &b.division_ids, b.minutes_from_midnight, b.duration_minutes,
                        &other_booking.entity.division_ids, other_booking.entity.day_of_week, &other_booking.entity.week_type, other_booking.entity.period_mask, other_booking.entity.minutes_from_midnight,
                    )
                },
            ),
        ))
        .group_by(
            |a: &RoomAssignment, b: &FixedRoomBooking, _s: &RoomOptimizationSettings, _other_a: &RoomAssignment, _other_b: &FixedRoomBooking| (a.id, b.id),
            collect_vec(
                |(_a, _b, s, _other_a, _other_b): (&RoomAssignment, &FixedRoomBooking, &RoomOptimizationSettings, &RoomAssignment, &FixedRoomBooking)| {
                    PairMultiplierRow { optimize_target: s.optimize_target.clone() }
                },
            ),
        )
        .penalize(|_key: &(usize, usize), rows: &CollectedVec<PairMultiplierRow>| {
            let multiplier = rows.iter().next().map(|r| continuity_multiplier(&r.optimize_target, "DIVISION")).unwrap_or(1);
            HardSoftScore::of_soft(multiplier)
        })
        .named("Division room continuity with fixed booking")
}

/// Assemble les 13 contraintes de ce domaine (second lot en plus du premier — voir les
/// commentaires de section ci-dessus) — tuple imbriqué car 19 fonctions Rust au total, largement
/// sous le plafond 32 de toute façon (voir plan_migration_multi_solver.md).
pub fn define_room_constraints() -> impl ConstraintSet<Schedule, HardSoftScore> {
    (
        (
            unassigned_room_assignment_penalty(),
            room_conflict_between_assignments(),
            room_conflict_with_fixed_booking(),
            room_capacity_hard(),
            room_preference_hard(),
            room_preference_soft_penalty(),
            room_preference_soft_reward(),
            teacher_preferred_classroom_reward(),
            division_preferred_classroom_reward(),
        ),
        (
            teacher_room_continuity_penalty(),
            division_room_continuity_penalty(),
            teacher_room_continuity_with_fixed_booking_base(),
            teacher_room_continuity_with_fixed_booking_cancel_other_assignment(),
            teacher_room_continuity_with_fixed_booking_cancel_other_booking(),
            teacher_room_continuity_with_fixed_booking_add_back(),
            division_room_continuity_with_fixed_booking_base(),
            division_room_continuity_with_fixed_booking_cancel_other_assignment(),
            division_room_continuity_with_fixed_booking_cancel_other_booking(),
            division_room_continuity_with_fixed_booking_add_back(),
        ),
    )
}
