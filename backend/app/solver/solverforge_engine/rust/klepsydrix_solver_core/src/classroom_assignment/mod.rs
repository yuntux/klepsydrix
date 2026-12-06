//! Domaine CLASSROOM_ASSIGNMENT — miroir de `timefold_engine/room_constraints.py`
//! (plan_migration_multi_solver.md §2.2). `planning_model!` (voir `course_placement/mod.rs` pour
//! la justification complète) relie `domain`/`constraints` entre eux.

solverforge::planning_model! {
    root = "src/classroom_assignment";

    mod constraints;
    mod domain;

    pub use constraints::{
        division_preferred_classroom_reward, division_room_continuity_penalty,
        division_room_continuity_with_fixed_booking_add_back,
        division_room_continuity_with_fixed_booking_base,
        division_room_continuity_with_fixed_booking_cancel_other_assignment,
        division_room_continuity_with_fixed_booking_cancel_other_booking, room_capacity_hard,
        room_conflict_between_assignments, room_conflict_with_fixed_booking, room_preference_hard,
        room_preference_soft_penalty, room_preference_soft_reward, rooms_overlap,
        teacher_preferred_classroom_reward, teacher_room_continuity_penalty,
        teacher_room_continuity_with_fixed_booking_add_back,
        teacher_room_continuity_with_fixed_booking_base,
        teacher_room_continuity_with_fixed_booking_cancel_other_assignment,
        teacher_room_continuity_with_fixed_booking_cancel_other_booking,
        unassigned_room_assignment_penalty,
    };
    pub use domain::{
        Classroom, FixedRoomBooking, Preference, RoomAssignment, RoomOptimizationSettings, Schedule,
    };
}

/// Voir `course_placement::MANAGER` pour la justification complète (même motif, un `SolverManager`
/// par domaine — chaque domaine a son propre type `Schedule`, donc son propre gestionnaire).
pub static MANAGER: solverforge::SolverManager<Schedule> = solverforge::SolverManager::new();

#[cfg(test)]
mod solve_tests;
