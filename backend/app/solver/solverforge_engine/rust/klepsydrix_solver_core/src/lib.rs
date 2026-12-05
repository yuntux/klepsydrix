//! Cœur du moteur SolverForge (plan_migration_multi_solver.md §2.2/§2.3) : dépend directement du
//! vrai crate [`solverforge`](https://crates.io/crates/solverforge) (voir le plan, §0 "Correction
//! majeure") — structures de domaine et contraintes, portées une à une depuis
//! `timefold_engine/constraints.py` (`course_placement`) et `timefold_engine/room_constraints.py`
//! (`classroom_assignment`), avec SES macros/son DSL. Zéro dépendance à PyO3 ou wasm-bindgen (ni
//! ce crate ni `solverforge` lui-même n'en ont), pour rester utilisable aussi bien par
//! `klepsydrix_solver_py` (serveur) que par le futur `klepsydrix_solver_wasm` (navigateur).
//!
//! Pas de trait `SolveObserver` maison (une version antérieure en définissait un ici) :
//! `solverforge::SolverManager` fournit déjà nativement la progression et l'annulation
//! (`.solve() -> (job_id, events)`, `.cancel(job_id)`) — voir §2.3 points 2-3 du plan.

pub mod classroom_assignment;
pub mod course_placement;
