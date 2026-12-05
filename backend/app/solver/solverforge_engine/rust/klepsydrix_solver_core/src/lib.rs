//! Cœur du moteur SolverForge (plan_migration_multi_solver.md §2.2/§2.3) : structures de domaine
//! et contraintes, portées une à une depuis `timefold_engine/constraints.py`
//! (`course_placement`) et `timefold_engine/room_constraints.py` (`classroom_assignment`) — zéro
//! dépendance à PyO3 ou wasm-bindgen, pour rester utilisable aussi bien par
//! `klepsydrix_solver_py` (serveur) que par le futur `klepsydrix_solver_wasm` (navigateur).

pub mod classroom_assignment;
pub mod course_placement;

/// Callbacks de progression et d'annulation — un trait simple plutôt qu'une closure opaque liée à
/// un hôte précis : chaque adaptateur fournit sa propre implémentation (PyO3 relaie vers un
/// callback Python ou vers un `AtomicBool` partagé, cohérent avec `SolverState.stop_requested`
/// côté Python ; le futur adaptateur Wasm relaiera vers `postMessage`/un flag partagé côté
/// Worker). Le cœur ne dépend d'aucun mécanisme de temps natif (`std::time::Instant`) : c'est à
/// chaque appelant de fournir `elapsed_ms` depuis sa propre source de temps.
pub trait SolveObserver {
    fn on_progress(&mut self, hard: i64, soft: i64, elapsed_ms: u64);
    fn is_cancelled(&self) -> bool;
}
