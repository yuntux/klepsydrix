//! Contraintes `solverforge` miroir de `timefold_engine/room_constraints.py`
//! (plan_migration_multi_solver.md §2.2).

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
