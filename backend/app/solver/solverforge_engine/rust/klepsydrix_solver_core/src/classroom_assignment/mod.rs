//! Domaine CLASSROOM_ASSIGNMENT — miroir de `timefold_engine/room_constraints.py`
//! (plan_migration_multi_solver.md §2.2). `planning_model!` (voir `course_placement/mod.rs` pour
//! la justification complète) relie `domain`/`constraints` entre eux.

solverforge::planning_model! {
    root = "src/classroom_assignment";

    mod constraints;
    mod domain;

    pub use constraints::{
        division_preferred_classroom_reward, room_capacity_hard,
        room_conflict_between_assignments, room_conflict_with_fixed_booking, room_preference_hard,
        room_preference_soft_penalty, room_preference_soft_reward, rooms_overlap,
        teacher_preferred_classroom_reward, unassigned_room_assignment_penalty,
    };
    pub use domain::{Classroom, FixedRoomBooking, Preference, RoomAssignment, Schedule};
}
