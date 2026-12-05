# solverforge_engine/rust — workspace Cargo SolverForge

Voir `plan_migration_multi_solver.md` (§2.2/§2.3) à la racine du dépôt pour le plan complet. Ce
dossier contient le workspace Cargo à 3 crates :

- `klepsydrix_solver_core/` — lib Rust qui dépend directement du vrai crate
  [`solverforge`](https://crates.io/crates/solverforge) (voir le plan, §0 "Correction majeure" —
  ce n'est PAS un moteur maison) : structures de domaine (`#[planning_entity]`/`#[problem_fact]`)
  et contraintes (`ConstraintFactory`), une à une. Zéro dépendance à PyO3/wasm-bindgen (`solverforge`
  lui-même n'en a pas non plus, d'où le partage possible avec `klepsydrix_solver_wasm`).
- `klepsydrix_solver_py/` — cdylib PyO3/Maturin, le seul adaptateur utilisé pour l'instant
  (serveur). Expose un module Python `klepsydrix_solver_py`.
- `klepsydrix_solver_wasm/` — squelette vide (wasm-bindgen), pour que la structure du workspace
  n'ait jamais à bouger quand un adaptateur navigateur sera écrit. **Non vérifié** : la
  compatibilité réelle de `solverforge-solver` (dépend de `tokio`) avec la cible
  `wasm32-unknown-unknown` n'a pas été testée (target pas installé dans cette session) — à faire
  avant d'y mettre du contenu réel.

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
- ✅ `course_placement::teacher_conflict` — première contrainte RÉELLE portée, écrite avec le DSL
  `ConstraintFactory` du vrai crate `solverforge` (self-join + 5 filtres, miroir de
  `constraints.py::teacher_conflict`). `Timeslot` est un vrai `#[problem_fact]` séparé référencé
  par `Course::timeslot_idx` (comme la vraie `PlanningCourse.timeslot` côté Python) — résolu de
  chaque côté par une jointure `equal_on` contre `Schedule::timeslots()` (voir le docstring de
  `domain.rs`/`constraints.rs`). Vérifiée par `klepsydrix_solver_py.score_teacher_conflict`
  comparé à `calculate_course_heatmap` côté Python (`test_teacher_conflict_matches_rust_port`).
- ⏳ Tout le reste de `course_placement/domain.rs` et `constraints.rs` (~34 contraintes Timefold
  restantes de `timefold_engine/constraints.py`) — pas encore portées. `Timeslot` n'a pour l'instant
  que `day_of_week`/`minutes_from_midnight` (les seuls champs utilisés par `teacher_conflict`) — à
  étoffer (`absolute_end_of_day`, `noon_boundary_minutes`, ...) au fil des prochaines contraintes.
- ⏳ `classroom_assignment/domain.rs`/`constraints.rs` (`room_constraints.py`) — démarre seulement
  une fois COURSE_PLACEMENT intégralement validé en Rust.
- ⏳ `solverforge_engine/course_placement_adapter.py`/`classroom_assignment_adapter.py` (le code
  Python qui implémenterait le contrat `SolverEngine` côté SolverForge, avec un vrai `build_problem`
  branché sur `course_placement_common.gather_course_placement_data`, et un vrai `run_solve` via
  `SolverManager`) — pas encore écrits ; `score_teacher_conflict` n'est qu'une fonction de scoring
  ad hoc pour la vérification, pas le futur `build_problem`/`run_solve` réels.
