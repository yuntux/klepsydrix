//! Domaine CLASSROOM_ASSIGNMENT — miroir de `timefold_engine/room_constraints.py`
//! (plan_migration_multi_solver.md §2.2). Portage démarré seulement une fois COURSE_PLACEMENT
//! intégralement validé en Rust (`room_constraints.py` dépend déjà de types définis dans
//! `constraints.py` — voir §2.2 point 5) ; `rooms_overlap` ci-dessous fait exception, portée dès
//! maintenant car pure et sans dépendance de domaine (même "cas particulier" que côté
//! `course_placement`).

pub mod constraints;
pub mod domain;

pub use constraints::*;
