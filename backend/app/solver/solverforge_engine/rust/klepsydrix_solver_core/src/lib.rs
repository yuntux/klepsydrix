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

/// Pré-initialise le pool `rayon` GLOBAL avec une pile nettement plus grande que la pile par
/// défaut (plan_migration_multi_solver.md §2.1.b) — `SolverManager::submit` (crate `solverforge`)
/// lance chaque résolution via `rayon::spawn(...)` SANS jamais configurer sa propre pile,
/// utilisant donc paresseusement le pool global avec les réglages par défaut de `rayon` s'il n'a
/// pas déjà été construit. **Crash en stack overflow confirmé** (reproduction minimale : un seul
/// fait `Teacher`, un seul cours non placé sans lien avec lui, un seul créneau — voir `course_
/// placement::solve_tests::solve_with_a_teacher_fact_and_unrelated_course_does_not_crash_with_a_
/// larger_rayon_stack`) sous résolution INCRÉMENTALE réelle pour la famille `teacher_max_hours_*`/
/// `teacher_*_limit` (jointures imbriquées profondes : `Teacher.join(filtrage).join(equal_on).
/// join(filtrage).group_by`), même en `--release` — `analyze()` (scoring figé, seul exercé par les
/// 62 tests différentiels jusqu'ici) ne les traverse jamais assez pour dépasser la pile par défaut,
/// contrairement aux milliers d'itérations incrémentales d'une VRAIE résolution locale-search.
///
/// `std::sync::Once` : `rayon::ThreadPoolBuilder::build_global()` ne peut réussir qu'UNE fois par
/// process (une deuxième tentative renvoie une erreur, inoffensive mais inutile à retenter) —
/// chaque appelant (le binding PyO3 `solve_course_placement`, les tests Rust autonomes) doit
/// appeler cette fonction avant le PREMIER `MANAGER.solve(...)`, jamais après : le pool global,
/// une fois construit (par CETTE fonction ou paresseusement par `rayon::spawn` lui-même), reste
/// figé pour le reste du process.
///
/// 256 Mio, pas seulement les 64 Mio qui suffisent à la reproduction minimale ci-dessus : une
/// vraie école (bien plus de cours/professeurs/contraintes que ce cas trivial) pourrait exiger une
/// profondeur de jointure incrémentale encore plus grande — marge délibérée, coût mémoire
/// négligeable (mémoire VIRTUELLE réservée par thread du pool, jamais commise avant d'être
/// réellement utilisée).
///
/// **PAS appelée sous `wasm32-unknown-unknown`** (plan §2.3 point 1, harnais de test runtime
/// `klepsydrix_solver_wasm`) : un `build_global()` explicite échoue TOUJOURS là (aucun vrai
/// thread OS), mais — confirmé empiriquement par ce même harnais — cet échec laisse le registre
/// global `rayon` dans un état figé ("poisoned"), et le PREMIER `rayon::spawn` paresseux QUE FAIT
/// ENSUITE `SolverManager::submit` panique (`"The global thread pool has not been initialized"`,
/// `ThreadPoolBuildError { kind: GlobalPoolAlreadyInitialized }`) plutôt que de basculer
/// silencieusement en mode mono-thread comme le documente `rayon-core` pour le cas où RIEN n'a
/// encore touché ce registre. Omettre cet appel sous wasm32 laisse `rayon::spawn` être le tout
/// premier à initialiser le registre global, ce qui bascule bien en mode de repli mono-thread.
pub fn ensure_large_stack_rayon_pool() {
    #[cfg(not(target_arch = "wasm32"))]
    {
        static INIT: std::sync::Once = std::sync::Once::new();
        INIT.call_once(|| {
            let _ = rayon::ThreadPoolBuilder::new().stack_size(256 * 1024 * 1024).build_global();
        });
    }
}
