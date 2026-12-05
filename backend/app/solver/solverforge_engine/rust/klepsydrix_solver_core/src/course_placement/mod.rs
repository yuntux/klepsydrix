//! Domaine COURSE_PLACEMENT — miroir de `timefold_engine/constraints.py`
//! (plan_migration_multi_solver.md §2.2). `planning_model!` (requis par le crate `solverforge` —
//! voir son `lib.rs`, section "Quick Start" : il génère l'implémentation de
//! `PlanningModelSupport` qui relie `domain`/`constraints` entre eux) remplace la simple
//! déclaration `pub mod domain; pub mod constraints;` d'avant la dépendance au vrai crate.

solverforge::planning_model! {
    root = "src/course_placement";

    mod constraints;
    mod domain;

    pub use constraints::{
        courses_overlap_in_time, hierarchy_overlap, periods_overlap, teacher_conflict,
        weeks_overlap,
    };
    pub use domain::{Course, Schedule, Timeslot};
}
