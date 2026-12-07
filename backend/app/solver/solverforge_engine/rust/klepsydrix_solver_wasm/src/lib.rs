//! Harnais de test runtime (plan_migration_multi_solver.md §2.3 point 1) — PAS le protocole
//! postMessage/Web Worker réel (voir le commentaire du `Cargo.toml` de ce crate) : juste deux
//! fonctions JSON-in/JSON-out, une par domaine, qui appellent la VRAIE résolution
//! (`solverforge::SolverManager::solve`, exactement le chemin déjà exercé par `klepsydrix_solver_
//! py`/les tests Rust autonomes) pour vérifier EMPIRIQUEMENT la réserve documentée au plan.
//!
//! **VERDICT (tranché par ce harnais, dans un vrai navigateur, sur le jeu de démo réel)** : NON,
//! `SolverManager::solve` ne peut PAS s'exécuter sous `wasm32-unknown-unknown` en l'état — PAS à
//! cause de `rayon::spawn`/du pool global (dont le mode de repli mono-thread se comporte
//! correctement une fois qu'on ne le court-circuite pas, voir `klepsydrix_solver_core::
//! ensure_large_stack_rayon_pool`), mais parce que `receiver.blocking_recv()` (le mécanisme
//! d'attente de `SolverManager`, identique côté PyO3) finit par appeler `std::sync::Condvar::wait`
//! pour parquer le thread appelant jusqu'au message suivant — et la std de ce target n'implémente
//! PAS les variables de condition sans vrais threads : panique IMMÉDIATE et reproductible, "panicked
//! at .../std/src/sys/sync/condvar/no_threads.rs:23:9: condvar wait not supported", vérifié sur
//! COURSE_PLACEMENT (48 cours réels) ET CLASSROOM_ASSIGNMENT (jeu vide), même résultat en ~0.1s à
//! chaque fois — pas un blocage silencieux à budget variable, un échec dur et systématique.
//!
//! Pas un bug de ce portage : c'est une limite FONDAMENTALE de `wasm32-unknown-unknown` (la cible
//! standard, sans threads). La lever exigerait soit (a) `wasm32-unknown-unknown` + la feature
//! `atomics`/`bulk-memory` + un vrai pool de Web Workers partageant un `SharedArrayBuffer`
//! (threads WASM réels — `wasm-bindgen-rayon` existe pour ça, mais exige les en-têtes COOP/COEP
//! du serveur et une configuration de build bien plus lourde), soit (b) remplacer `blocking_recv()`
//! par un sondage non bloquant (`try_recv()` dans une boucle `async`/`setTimeout`, qui rendrait la
//! main loop JS entre deux essais) — les deux sont des chantiers à part entière, hors de la portée
//! "harnais minimaliste" de ce crate ; non entrepris ici, documentés comme suite possible.

use wasm_bindgen::prelude::*;

/// Sans ça, un panic Rust ne devient qu'un trap WASM générique (`unreachable`, sans message) côté
/// JS — appelé au début de chaque fonction exportée, idempotent (`set_once`).
fn install_panic_hook() {
    console_error_panic_hook::set_once();
}

fn run_solve<S>(manager: &'static solverforge::SolverManager<S>, json: &str) -> Result<String, JsValue>
where
    S: solverforge::Solvable + serde::de::DeserializeOwned + serde::Serialize,
{
    klepsydrix_solver_core::ensure_large_stack_rayon_pool();

    let schedule: S = serde_json::from_str(json)
        .map_err(|error| JsValue::from_str(&format!("JSON d'entrée invalide : {error}")))?;

    let (job_id, mut receiver) = manager
        .solve(schedule)
        .map_err(|error| JsValue::from_str(&format!("le job de résolution n'a pas démarré : {error}")))?;

    let solution = loop {
        match receiver
            .blocking_recv()
            .ok_or_else(|| JsValue::from_str("le canal d'événements s'est fermé sans événement terminal"))?
        {
            solverforge::SolverEvent::Completed { solution, .. } => break solution,
            solverforge::SolverEvent::Failed { error, .. } => {
                return Err(JsValue::from_str(&format!("la résolution a échoué : {error}")))
            }
            solverforge::SolverEvent::Cancelled { .. } => {
                return Err(JsValue::from_str("la résolution a été annulée"))
            }
            _ => continue,
        }
    };
    let _ = manager.delete(job_id);

    serde_json::to_string(&solution)
        .map_err(|error| JsValue::from_str(&format!("échec de sérialisation du résultat : {error}")))
}

#[wasm_bindgen]
pub fn solve_course_placement(json: &str) -> Result<String, JsValue> {
    install_panic_hook();
    run_solve(&klepsydrix_solver_core::course_placement::MANAGER, json)
}

#[wasm_bindgen]
pub fn solve_classroom_assignment(json: &str) -> Result<String, JsValue> {
    install_panic_hook();
    run_solve(&klepsydrix_solver_core::classroom_assignment::MANAGER, json)
}

#[wasm_bindgen]
pub fn ping() -> String {
    "klepsydrix_solver_wasm: prêt (solve_course_placement/solve_classroom_assignment)".to_string()
}
