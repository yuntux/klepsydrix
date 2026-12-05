//! Squelette vide (plan_migration_multi_solver.md §2.3) : aucun contenu réel tant qu'aucun
//! navigateur n'exécute ce code. Garantit seulement que la structure du workspace à 3 crates
//! n'aura jamais à bouger — voir `klepsydrix_solver_core`/`klepsydrix_solver_py` pour le vrai
//! travail.

use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub fn ping() -> String {
    "klepsydrix_solver_wasm: squelette vide, pas encore de contenu réel".to_string()
}
