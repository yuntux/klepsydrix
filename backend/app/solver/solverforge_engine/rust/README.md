# solverforge_engine/rust — workspace Cargo SolverForge

Voir `plan_migration_multi_solver.md` (§2.2/§2.3) à la racine du dépôt pour le plan complet. Ce
dossier contient le workspace Cargo à 3 crates :

- `klepsydrix_solver_core/` — lib Rust pure (structures de domaine, contraintes, trait
  `SolveObserver`). Zéro dépendance à PyO3/wasm-bindgen.
- `klepsydrix_solver_py/` — cdylib PyO3/Maturin, le seul adaptateur utilisé pour l'instant
  (serveur). Expose un module Python `klepsydrix_solver_py`.
- `klepsydrix_solver_wasm/` — squelette vide (wasm-bindgen), pour que la structure du workspace
  n'ait jamais à bouger quand un adaptateur navigateur sera écrit.

## Build local (itération rapide)

```bash
cd backend/app/solver/solverforge_engine/rust/klepsydrix_solver_py
PYO3_PYTHON=../../../../../.venv/bin/python ../../../../../.venv/bin/maturin develop
```

`maturin develop` compile pour la machine courante et installe directement le module dans le
`.venv` du projet (`backend/.venv`) — c'est ce qui rend `import klepsydrix_solver_py` possible
depuis le code Python (adaptateurs `solverforge_engine/`, tests paramétrés de `test_solver.py`).

`PYO3_PYTHON` est nécessaire quand l'interpréteur `python3` par défaut du système n'est PAS celui
du `.venv` du projet (PyO3 utilise sinon le premier `python3` trouvé sur le `PATH`, qui peut être
une version plus récente que celle supportée par la version de PyO3 fixée dans `Cargo.toml`).

## Vérifier sans installer

```bash
cd backend/app/solver/solverforge_engine/rust
PYO3_PYTHON=../../../../.venv/bin/python cargo check --workspace
```

## Statut du portage (voir plan_migration_multi_solver.md §2.2 pour le détail)

- ✅ `course_placement::{weeks_overlap, periods_overlap, hierarchy_overlap, courses_overlap_in_time}`
  et `classroom_assignment::rooms_overlap` — les 5 fonctions pures sans DB, portées en premier pour
  valider le pipeline Rust → PyO3 → Python de bout en bout (§2.2 point 2, "cas particulier").
  Vérifiées par paramétrisation des 5 tests existants de `test_solver.py` (`[python]`/`[rust]`),
  jamais par un nouveau test Rust.
- ⏳ Tout le reste de `course_placement/domain.rs` et `constraints.rs` (~35 contraintes Timefold de
  `timefold_engine/constraints.py`) — pas encore portées.
- ⏳ `classroom_assignment/domain.rs`/`constraints.rs` (`room_constraints.py`) — démarre seulement
  une fois COURSE_PLACEMENT intégralement validé en Rust.
- ⏳ `solverforge_engine/course_placement_adapter.py`/`classroom_assignment_adapter.py` (le code
  Python qui implémenterait le contrat `SolverEngine` côté SolverForge) — pas encore écrits ;
  n'ont de sens qu'une fois `domain.rs` existe réellement pour chaque domaine.
