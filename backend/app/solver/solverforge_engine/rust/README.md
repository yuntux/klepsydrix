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
  n'ait jamais à bouger quand un adaptateur navigateur sera écrit. **Compatibilité `wasm32-unknown-
  unknown` vérifiée, avec une réserve runtime** (`rustup target add wasm32-unknown-unknown` puis
  `cargo check`/`cargo build --target wasm32-unknown-unknown -p klepsydrix_solver_core`) :
  - Compile, avec un correctif additif mineur et SANS effet sur la cible serveur :
    `klepsydrix_solver_core/Cargo.toml` ajoute `[target.'cfg(target_arch = "wasm32")'.dependencies]
    getrandom = { version = "0.4.3", features = ["wasm_js"] }` — `getrandom` (transitif via
    `rand`/`chacha20`, PAS `solverforge`) refuse sinon de compiler pour ce target
    (`compile_error!` explicite sans la feature `wasm_js`, accès à `crypto.getRandomValues()`).
  - **Réserve documentée dans `rayon-core` lui-même** ("Global fallback when threading is
    unsupported") : sur ce target, le pool `rayon` global bascule en mode mono-thread, et
    `rayon::spawn` (utilisé par `SolverManager::submit` pour CHAQUE résolution, voir §2.1.b)
    "may not execute at all" dans ce mode sans un `join`/`broadcast` qui lui donne une ouverture.
    Compile ne veut donc pas dire "une résolution via `SolverManager` s'exécute réellement" — seul
    un test RUNTIME (`wasm-bindgen-test`, navigateur/Node) trancherait, pas fait cette session. Le
    scoring pur (`analyze()`, synchrone) n'a a priori aucune raison d'être concerné.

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

## En cas d'échec d'installation sans message d'erreur clair

Si `maturin develop` affiche `Installed ...` (ou `exit code 0`) mais que le module Python importé
reste visiblement obsolète (ancienne signature, champ manquant), vérifier l'espace disque
(`df -h /`) avant de chercher plus loin : `pip`, appelé par `maturin` pour l'installation,
peut échouer sur `OSError: [Errno 28] No space left on device`, annuler l'installation en
restaurant l'ancien `.so`, et malgré ça ne PAS faire remonter un code de sortie non-nul au script
appelant — un vrai échec peut donc passer pour un succès. `target/` (ce workspace) grossit vite au
fil des itérations (`cargo check`/`maturin develop` répétés) ; `cargo clean` (depuis ce dossier)
libère tout sans risque, tout se recompile normalement derrière.

## Statut du portage (voir plan_migration_multi_solver.md §2.2 pour le détail)

- ✅ `course_placement::{weeks_overlap, periods_overlap, hierarchy_overlap, courses_overlap_in_time}`
  et `classroom_assignment::rooms_overlap` — les 5 fonctions pures sans DB, portées en premier pour
  valider le pipeline Rust → PyO3 → Python de bout en bout (§2.2 point 2, "cas particulier").
  Vérifiées par paramétrisation des 5 tests existants de `test_solver.py` (`[python]`/`[rust]`),
  jamais par un nouveau test Rust.
- ✅ `course_placement::{penalize_unassigned_course, teacher_conflict, non_teaching_staff_conflict,
  division_conflict, leaf_classroom_conflict, leaf_classroom_unsuited, course_day_overflow,
  course_break_overlap, stability_penalty, student_group_subject_variety,
  teacher_time_efficiency, division_time_efficiency, resource_preference_hard,
  resource_preference_soft_penalty, resource_preference_soft_reward, group_link_conflict,
  teacher_max_hours_per_day, teacher_max_hours_per_am, teacher_max_hours_per_pm,
  teacher_only_one_half_day_per_day, teacher_late_start_limit, teacher_early_end_limit,
  teacher_max_presence_days, teacher_min_free_days, teacher_max_worked_am,
  teacher_max_worked_pm, division_max_hours_per_day, division_max_hours_per_am,
  division_max_hours_per_pm, division_max_pedagogic_weight_per_day,
  division_max_pedagogic_weight_per_am, division_max_pedagogic_weight_per_pm}` — 32 contraintes
  RÉELLES portées, écrites avec le DSL `ConstraintFactory` du vrai crate `solverforge`.
  `Timeslot`/`Preference`/`ClassPartLink`/`Teacher`/`ResourceConstraint` sont des `#[problem_fact]`
  séparés (comme les vraies `PlanningTimeslot`/`PlanningPreference`/`PlanningClassPartLink`/
  `PlanningTeacher`/`PlanningResourceConstraint` côté Python), résolus depuis `Course` via
  jointure (`equal_bi` pour le premier `.join()` d'une chaîne, `equal_on`/`Pair` au-delà, voir le
  docstring de `domain.rs`/`constraints.rs`) — `group_link_conflict` introduit en plus une
  jointure par PRÉDICAT (`filtering`/`filtering_on`, `.and()` avec `equal_on`), motif non exercé
  par le moindre test du crate téléchargé mais qui a fonctionné du premier coup.
  **`teacher_max_hours_per_day` introduit `group_by`** (première contrainte de ce portage à
  regrouper) — découverte d'API importante : `JoinedGroupedStream` n'expose QUE `.penalize()`/
  `.reward()`/`.named()`, pas `.filter()` ni `.join()` après un `group_by` ; il a fallu résoudre
  `ResourceConstraint` AVANT le regroupement et embarquer sa limite dans la clé de groupe, le
  `.filter()` Python devenant un `match` dans la fonction de poids de `.penalize()` elle-même (qui
  renvoie directement le `Score`, pas un couple poids-de-base/multiplicateur). S'applique à toute
  la famille `teacher_max_*`/`division_max_*` restante.
  **`teacher_max_hours_per_am`/`teacher_max_hours_per_pm` ajoutent `Timeslot.noon_boundary_minutes`
  et `ResourceConstraint.max_hours_per_am/pm`**, avec un `.filter()` sur `_is_morning(ts)` inséré
  entre le join vers `Timeslot` et le join vers `ResourceConstraint` — confirmé qu'un `.filter()`
  intercalé entre deux `.join()` accepte la même signature flattened multi-entités que partout
  ailleurs dans ce fichier, sans casser le typage `Pair<...>` attendu par le `filtering_on` du join
  suivant. Vérifiées par `klepsydrix_solver_py.score_course_placement` (toutes les contraintes
  actives, score PAR CONTRAINTE) comparé à `calculate_course_heatmap`/`explain_timetable_score`
  côté Python (`test_*_matches_rust_port` de `test_solver.py`, en réutilisant les fixtures Python
  déjà existantes quand il y en a une).
  **`score_course_placement` prend désormais des objets à attributs nommés** (`types.
  SimpleNamespace` côté test, `#[derive(FromPyObject)]` par attribut côté Rust), pas des tuples
  positionnels — `Course` a dépassé la limite de 12 éléments d'un tuple PyO3 0.22 (`ConstraintSet`
  côté `solverforge` a lui aussi une limite d'arité, 32 — voir plus bas, `course_to_course_*` l'a
  dépassée).
  **`teacher_only_one_half_day_per_day` introduit `ConstraintCollectors.to_set()` (côté Python)**
  — pas d'équivalent "set" direct côté `solverforge` : `collect_vec` (sac ordonné par insertion,
  AUTORISE les doublons) suffit car cette famille ne consomme le "set" Python que via `any(...)`
  ou en re-dérivant un second set, deux opérations idempotentes aux doublons. Piège : le mapper
  de `collect_vec` prend un SEUL tuple (`|(_teacher, _course, ts, rc)| ...`), contrairement aux
  closures aplaties (un argument par entité) utilisées partout ailleurs dans le même appel à
  `group_by` (clé, `.filter()`, `.penalize()`).
  **`teacher_late_start_limit`/`teacher_early_end_limit` groupent par `teacher.id` SEUL** (pas
  `(teacher.id, day)`) — `to_set`/`collect_vec` y collecte les créneaux de TOUTE la semaine.
  Nouveaux champs `ResourceConstraint.late_start_time/early_end_time` (`String` "HH:MM", miroir
  exact du champ réel, converti via un nouveau helper Rust privé `time_to_minutes`, jamais exposé
  via PyO3). Compilé du premier coup, 19/19 différentiels verts dès le premier essai.
  **`teacher_max_presence_days`/`teacher_min_free_days`** : même squelette, sans seuil horaire —
  comptent les jours DISTINCTS avec au moins un cours. Compilé et vert du premier coup.
  **`teacher_max_worked_am`/`teacher_max_worked_pm`** : même squelette, mais ne comptent que les
  jours avec un cours LE MATIN/APRÈS-MIDI. **Ceci clôt la famille `teacher_max_*`/`to_set`
  entière** (6 contraintes, toutes portées sans réviser le mécanisme `collect_vec` choisi pour la
  première). Compilé et vert du premier coup.
  **`division_max_hours_per_day/am/pm`** : copie structurelle exacte de `teacher_max_hours_per_
  day/am/pm`, `Teacher`/`teacher_ids` remplacés par un nouveau `#[problem_fact] Division`/
  `division_ids`, `resource_type="Division"`.
  **`division_max_pedagogic_weight_per_day/am/pm` introduisent `ConstraintCollectors.sum()`** —
  même convention d'arité que `collect_vec` (mapper à tuple unique). **Découverte d'API propre à
  `f64`** : `#[problem_fact]`/`#[planning_entity]` dérivent `Eq` sur tout le struct, que `f64`
  n'implémente pas (`E0277`) — `Division.max_pedagogic_weight_per_*` et `Course.pedagogic_weight_
  total` (tous deux `float` côté Python) sont donc stockés PRÉ-CONVERTIS en entier "x10", conversion
  faite une seule fois côté binding PyO3 plutôt qu'au point d'usage Rust. **Deux pièges rencontrés
  en écrivant les tests différentiels** (corrigés avant commit) : le `* 1000` manquant dans
  `.penalize()` de la famille `sum()` (`-10` obtenu au lieu de `-10000`, même piège que `teacher_
  max_hours_per_day` mais raté une première fois) ; et l'omission du problem fact `Division` lui-même
  dans `score_course_placement` pour `division_max_hours_per_*` (`for_each(Schedule::divisions())`
  en a besoin, contrairement à `Teacher` qui n'est qu'un `id`) — silencieuse, un score à `0` au lieu
  de la pénalité attendue, PAS une erreur. **Ceci clôt la famille `division_max_*` entière** (6
  contraintes). Compilé et vert après ces deux corrections.
  **`course_to_course_*`** (`force_same_scope`/`forbid_same_scope`/`order`/`forbid_consecutive`,
  chacune mandatory+optional — 8 contraintes, portant le total à 40/62) : nouveau
  `#[problem_fact] CourseToCourseConstraint` (`for_each(PlanningCourseToCourseConstraint)`, jamais
  dérivé des cours) ; `type` est un mot-clé réservé en Rust, renommé `kind` et remappé côté
  binding PyO3 via `#[pyo3(attribute("type"))]` (seule forme de renommage que `#[derive(
  FromPyObject)]` supporte en pyo3 0.22.6). Portage des helpers chronologiques partagés
  `_is_not_chronologically_before`/`_are_consecutive`/`_half_day_index`/`_share_reference_period`
  (constraints.rs) — réutilisables tels quels par `subject_*` (même logique). **Première
  utilisation du flux "penta" du crate** (`solverforge-scoring::stream::penta_stream`, 5 entités :
  `CourseToCourseConstraint`/`c1`/`c2`/`t1`/`t2`) — vérifié dans le crate téléchargé que `.filter()`/
  `.penalize()` y acceptent une closure aplatie à 5 arguments, comme `quad_stream` pour 4.
  **Découverte d'arité maximale sur `ConstraintSet`** : `impl_constraint_set_for_tuple!`
  (`solverforge-scoring::api::constraint_set::tuple`) n'est instancié QUE pour des tuples de 1 à
  32 éléments — dépassé en ajoutant ces 8 contraintes au tuple plat de `define_constraints` (32+8
  = 40, `E0277`). Fix : un tuple DE DEUX tuples (`ConstraintSet` est aussi implémenté pour toute
  paire `(A, B)` où `A`/`B` l'implémentent chacun) plutôt qu'un tuple plat — motif à répéter
  (grouper par paquets de ≤32) pour les familles futures.
  **Bug auto-détecté par les tests différentiels** : `CourseToCourseConstraint.scope` avait été
  déclaré `String` non optionnel, mais la vraie colonne BDD est `None` pour les types `ORDER`/
  `FORBID_CONSECUTIVE` (`backend/app/models/constraint.py::_apply_business_rules` : "le périmètre
  est interdit pour ce type") — un `scope=None` légitime faisait planter `#[derive(FromPyObject)]`
  sur les 4 tests `order_*`/`forbid_consecutive_*` (`failed to extract field ... scope`). Corrigé en
  `Option<String>`, avec `ctc.scope.as_deref().unwrap_or("")` au point d'appel (jamais atteint par
  ces deux types).
  **Deux découvertes d'outillage de build, sans rapport avec le code Rust** : (1) `maturin develop
  2>&1 | tail -60` (convention utilisée partout dans ce portage jusqu'ici) masque le VRAI code de
  sortie — celui observé par le script appelant est celui de `tail` (toujours 0), jamais celui de
  la commande en amont du pipe ; un échec de link peut donc passer pour un succès silencieux, EN
  PLUS du piège déjà documenté ci-dessus (`pip`/`OSError: No space left on device`). Fix : rediriger
  vers un fichier de log (`> log 2>&1`) et vérifier `$?` explicitement, jamais piper vers `tail`
  sans `$PIPESTATUS`. (2) **La compilation `dev` (debuginfo complet) de ce workspace peut dépasser
  19 Go d'espace disque scratch au moment du LINK final** (~85 crates liés statiquement dans le
  `.so`), même en repartant d'un `cargo clean` propre — `ld.bfd: final link failed: No space left
  on device`, confirmé authentique une fois le vrai code de sortie récupéré via le fix (1). Fix :
  `CARGO_PROFILE_DEV_DEBUG=0` en variable d'environnement au moment de `maturin develop` (retire
  les symboles de debug du `.so` final, sans toucher `Cargo.toml`) — **à utiliser systématiquement
  pour toute commande `maturin develop` future de ce portage**, pas seulement en cas d'échec.
  Suite verte à l'exception d'un flake pré-existant et sans rapport (`test_course_to_course_
  constraints`, un vrai solve Timefold/JPype à `SOLVER_TIME_LIMIT_SECONDS=5`, "terminated early
  with step count" — aucun appel à `klepsydrix_solver_py`). Confirmé : `subject_*` alimenté depuis
  `SubjectToSubjectConstraint` (devient une `ResourceConstraintData(resource_type="Subject", id=
  -rc.id, ...)` dans `gather_course_placement_data`), même struct Rust `ResourceConstraint` que
  `Teacher`/`Division`, pas de nouveau problem fact.
  **`subject_*` (16/21 contraintes, portant le total à 56/62)** : `incompatible_same_half_day/
  same_day/two_consecutive_days` (6, cross-sujet), `prevent_consecutive` (2), `weekly_order` (2),
  `max_separation_successive_days` (2, même sujet auto-pairé via `rc.resource_id == rc.target_
  subject_b_id`), `group_course_order_group_before/after` (4, même sujet + nouveau champ `Course::
  is_full_class`). Nouveau helper `courses_match_rc_divisions`. Même squelette "penta" (5 entités :
  `c1`/`c2`/`t1`/`t2`/`rc`) que `course_to_course_*`, réutilisant les helpers chronologiques déjà
  portés — zéro nouveau problem fact, seulement des champs ajoutés à `ResourceConstraint`/`Course`.
  **Trois lacunes identifiées à ce stade** (voir plus bas : 2 des 3 finalement résorbées).
  **Bug Python pré-existant, sans rapport avec ce portage, CORRIGÉ depuis** : `subject_weekly_
  order_*`/`subject_max_separation_successive_days_*` (4 contraintes) ne se déclenchaient jamais
  pour une vraie ligne BDD. Diagnostic initial (incomplet, écarté) : `constraints.py` comparerait
  des littéraux MAJUSCULES contre des valeurs d'enum minuscules. Diagnostic réel, affiné sur
  demande : `constraints.py` était déjà correct (SQLAlchemy stocke un `Enum` Python par le NOM du
  membre, MAJUSCULE, pas par `.value` — vérifié empiriquement) ; le vrai bug était dans `backend/
  app/solver/course_placement_common.py`, qui lisait `.value` (minuscule, jamais ce qui est
  réellement stocké) au lieu de `.name` sur ces deux champs. Corrigé par un changement de deux
  mots dans ce seul fichier — aucun changement nécessaire côté `constraints.py` ni côté port Rust
  (qui utilisait déjà le littéral correct), aucune migration BDD. Les tests `test_subject_weekly_
  order_*`/`test_subject_max_separation_successive_days_*_matches_rust_port` (`test_solver.py`),
  qui avaient une structure à deux vérifications pour documenter le bug, sont revenus à la
  structure normale à une seule vérification.
- ✅ **`classroom_group_capacity` (57/62) + `subject_default_incompatible_same_day` (58/62)** —
  2 des 3 lacunes précédentes finalement résorbées (sur demande explicite de réexaminer les 6
  contraintes non portées). `classroom_group_capacity` n'était PAS bloquée par une limitation du
  crate, juste plus complexe : nouveau problem fact `GroupDemand`, jointure à 4 entités (`GroupDemand`/
  `Course`/`Timeslot`/`Preference`) suivie d'un `group_by` par `group_id` avec `collect_vec`
  projetant des valeurs scalaires (`GroupCapacityRow`, struct Rust ordinaire) plutôt que les
  entités, puis `cluster_group_capacity_excess` : l'union-find de `_cluster_group_capacity_excess`
  porté en Rust pur, zéro dépendance au DSL. **Découverte en cours de route** : `Preference.
  resource_id` était `usize`, mais la vraie `PlanningPreference.resource_id` est un `int` Python
  non borné — la préférence SENTINELLE catch-all de cette contrainte (`resource_id=-1`) ne
  pouvait pas être représentée. Élargi en `i64` (impact sans risque sur `resource_preference_*`/
  `leaf_classroom_unsuited`, qui le consommaient déjà : simple cast `as usize` au point d'usage).
  `subject_default_incompatible_same_day` confirmé bloquée pour un VRAI anti-join après jointure
  à 2+ entités (investigation exhaustive de `solverforge-scoring` 0.32.0 : `if_exists`/`if_not_
  exists` n'existe QUE sur `UniConstraintStream`, dont le constructeur exige un `CollectionExtract`
  STATIQUE sur `Schedule`, jamais le résultat d'un `.join()` ; `BiConstraintStream::project()`
  matérialise une paire en ligne synthétique, mais UNIQUEMENT pour un self-join ultérieur contre
  LE MÊME type projeté via `ProjectedJoinTarget` — pas une "réduction d'arité" généralisable).
  Contournée par une décomposition en DEUX `IncrementalConstraint` de même nom : `_base` pénalise
  toute paire qualifiante en ignorant l'override, `_override_cancel` récompense (`.reward()`) d'un
  montant égal et opposé chaque paire ayant un override — équivalence mathématique qui repose sur
  le `UniqueConstraint('target_subject_a_id', 'target_subject_b_id')` de `SubjectToSubjectConstraint`
  (au plus une ligne d'override par sujet auto-pairé, donc jamais de double-annulation). `score_
  course_placement` a dû sommer les scores par nom (`fold`, pas `.collect()` direct) pour ne pas
  perdre silencieusement l'une des deux entrées au nom dupliqué — première fois que ce portage
  introduit deux contraintes Rust de même nom.
- ✅ **Les 4 derniers (`subject_group_course_order_group_before_or_after_{mandatory,optional}` +
  `_fortnight_*`) finalement portés aussi — 62/62, COURSE_PLACEMENT COMPLET.** Sur demande
  explicite d'"explorer" les options avant d'abandonner (plutôt qu'attendre une future version du
  crate ou sortir du système de contraintes) : relecture du guide `docs/constraints.md` du dépôt
  GitHub `solverforge` lui-même (section "Arity") — **le crate 0.32.0 déjà installé n'a PAS de
  plafond d'arité**. `Bi`/`Tri`/`Quad`/`Penta` ne sont que des adaptateurs ergonomiques à
  accesseurs écrits à la main ; au-delà, `Penta::join()` continue la chaîne dans un `Chain`
  "arity-free" (`solverforge_scoring::stream::chain_stream`, un fichier absent de l'inventaire du
  cycle précédent — seuls `bi/tri/quad/penta_stream.rs` avaient été examinés) dont `.join()`
  imbrique autant de `JoinNode` que nécessaire. La piste "réduction d'arité via projection"
  (`BiConstraintStream::project()`), explorée et écartée au cycle précédent, n'était pas la bonne
  lecture du problème — il n'y avait pas besoin de réduire l'arité, juste de continuer au-delà de
  "penta" par un mécanisme différent. **Changement de forme des closures passé ce point** :
  `Chain::filter`/`penalize` prennent la ROW ENTIÈRE accumulée en un seul paramètre (`Fn(&S,
  &View) -> _`), pas des arguments aplatis — accès via `.left`/`.right.entity`, même logique que
  les clés `equal_on` déjà utilisées partout dans ce fichier, juste étendue à toute la ligne.
  Stratégie : rester en closures aplaties tant que l'arité le permet (`c1`→`c2`→`c3`→`rc` = Quad,
  tout le filtrage indépendant des `Timeslot` s'y fait) avant d'entrer dans `t1`→`t2`→`t3` (Penta
  puis Chain), où le seul filtre restant n'a besoin que de `t1`/`t2`/`t3`. **Bug auto-détecté par
  les tests différentiels** (pas une limite du crate, une erreur de calcul manuel) : deux chemins
  `.left`/`.right` dans les clés de jointure vers `t2`/`t3` avaient UN `.left` de trop (calculés à
  la main sur une structure `Pair` imbriquée à 6-7 niveaux) — compilait sans erreur mais ne
  matchait jamais, repéré par les 4 tests différentiels retournant `(0, 0)`. Corrigé en recomptant
  la profondeur niveau par niveau plutôt qu'en extrapolant depuis le motif des jointures
  précédentes.
  **Vérification demandée après coup des deux AUTRES plafonds rencontrés dans ce portage** (les
  deux n'étaient PAS des limites manquées comme `Penta`/`Chain` ci-dessus) : (1) le plafond PyO3 à
  12 éléments de tuple (`score_course_placement`) est une vraie limite confirmée — la macro
  `tuple_conversion!` de `pyo3` 0.22.6 (`src/types/tuple.rs`) s'arrête littéralement à 12, aucun
  mécanisme caché ; la struct nommée adoptée était de toute façon la bonne pratique. (2) Le
  plafond `ConstraintSet` à 32 éléments de tuple (`define_constraints`) est réel pour un tuple À
  PLAT, mais la solution déjà adoptée (tuple DE tuples) EST l'équivalent sans plafond de `Chain`
  pour ce cas — le crate expose un type `ConstraintSetChain` séparé, mais pour fusionner des
  contraintes terminales partageant un flux groupé, pas pour dépasser 32. L'anti-join sur
  `if_not_exists` a aussi été reconfirmé par un `grep` exhaustif sur TOUT le crate (pas quelques
  dossiers) : nulle part ailleurs que `uni_stream/base.rs`.
- ✅ **COURSE_PLACEMENT : 62/62 contraintes réelles portées et vérifiées contre l'oracle
  Timefold.**
- ✅ **CLASSROOM_ASSIGNMENT (`room_constraints.py`, 13 contraintes) : 13/13 portées et vérifiées
  contre l'oracle Timefold.** Premier lot (9) : `unassigned_room_assignment_penalty`,
  `room_conflict_between_assignments` (SANS `hierarchy_overlap`, délibérément — deux enfants d'un
  même cours composé DOIVENT être en conflit normal ici), `room_conflict_with_fixed_booking`,
  `room_capacity_hard`, `room_preference_hard`/`_soft_penalty`/`_soft_reward`, `teacher_preferred_
  classroom_reward`/`division_preferred_classroom_reward`. Oracle vérifié via `SolutionManager
  .explain` sur un `PlanningRoomTimetable` construit en mémoire (pas de `calculate_*_heatmap` pour
  ce domaine, voir `classroom_assignment_adapter.py`), pas `calculate_course_heatmap`.
  **Nouveauté de domaine** : `RoomAssignment.classroom_idx` est la première `#[planning_variable]`
  de ce portage à plage de valeurs PROPRE À L'ENTITÉ (`candidate_classroom_idxs: Vec<usize>`, champ
  sur l'entité elle-même) — confirmé nativement supporté en lisant `docs/modeling.md` du crate
  ("Scalar variables") et le mécanisme de génération exact dans `solverforge-macros-0.32.0/src/
  planning_entity/scalar_variable.rs` (`provider_is_entity_field`).
  Second lot (4, continuité) : `teacher/division_room_continuity_penalty` (`_count_room_continuity_
  breaks` porté en algorithme Rust pur, `.join(OptimizationSettings)` SANS `Joiners` devenu une
  jointure `equal_bi` à CLÉ CONSTANTE — `Bi::group_by` n'existe que pour un plan d'égalité, jamais
  pour un cross-join par prédicat). `teacher/division_room_continuity_with_fixed_booking` : le
  double `if_not_exists` Python s'est révélé PLUS profond qu'une simple paire base/cancel (risque
  de double-comptage si les deux bloqueurs existent ensemble) — résolu par une DÉCOMPOSITION PAR
  INCLUSION-EXCLUSION en 4 `IncrementalConstraint` partageant le même `.named()` : `_base` −
  `_cancel_other_assignment` − `_cancel_other_booking` + `_add_back`, chaque terme annulant/
  repénalisant un BOOLÉEN groupé par paire, pas un compte brut. Vérifié par un test couvrant
  explicitement les 4 combinaisons de bloqueurs contre l'oracle Timefold réel.
- ✅ **`solverforge_engine/course_placement_adapter.py` — PREMIÈRE vraie résolution de toute cette
  migration** (`SolverManager<Schedule>` statique, `config = "fn"` dynamique plutôt qu'un
  `solver.toml` figé — voir `domain.rs`). Trois découvertes faites en l'écrivant, jamais révélées
  par `analyze()`/les 62 tests différentiels (un calcul de score figé, jamais une vraie
  résolution) :
  - **`week_type` manquait comme variable de décision** (`Course::week_type` était une simple
    `String` figée) — ajouté en per-entity value range + `#[planning_variable]` (même motif que
    `classroom_assignment::RoomAssignment::classroom_idx`), `Course::week_type()` résolvant
    l'index pour les ~60 sites de lecture existants (réécriture mécanique, zéro régression).
  - **Crash en stack overflow confirmé et corrigé** : `SolverManager::submit` lance chaque
    résolution via `rayon::spawn` sans jamais configurer sa propre pile — suffisante pour
    `analyze()` (un seul passage), plus pour les milliers d'itérations incrémentales d'une VRAIE
    résolution sur le motif de jointures profondes de `teacher_max_hours_*`/`teacher_*_limit`.
    Corrigé par `klepsydrix_solver_core::ensure_large_stack_rayon_pool` (pile `rayon` globale à
    256 Mio, appelée avant tout `MANAGER.solve`).
  - Fausse piste écartée avant d'être actée (pas une unicité globale requise des `#[planning_id]`
    entre types — une bissection mal contrôlée l'avait d'abord suggéré, la vraie cause était
    uniquement la pile `rayon` ci-dessus).
  Câblé dans `course_placement_solver.py` (`"solverforge": SOLVERFORGE_COURSE_PLACEMENT`) —
  `SOLVER_ENGINE` reste figée à `"timefold"`, aucun changement de production. Vérifié par 2 tests
  d'intégration de bout en bout sur BDD réelle (`build_problem` -> `run_solve` -> `write_back`).
- ✅ **`solverforge_engine/classroom_assignment_adapter.py` — même étape pour CLASSROOM_ASSIGNMENT,
  sans nouvelle découverte structurelle** (les deux leçons de COURSE_PLACEMENT — pile `rayon`,
  variable de décision manquante — anticipées, pas redécouvertes). `classroom_assignment_common
  .py::gather_classroom_assignment_data` extrait d'abord (§2.1.a, comme annoncé : seulement une
  fois le portage Rust de ce domaine terminé), `PreferenceData` réutilisée depuis `course_
  placement_common.py` (même classe partagée que côté Python réel). Puis `klepsydrix_solver_core::
  classroom_assignment::MANAGER` (même motif, un `SolverManager` par domaine) et l'adaptateur,
  câblés dans `classroom_assignment_solver.py` ET `optimize_pipeline_solver.py`.
  **Différence de conversion** : `timeslot_idx` n'est PAS un index à traduire ici (pas d'entité
  `Timeslot` dans ce domaine, voir `domain.rs`) — l'id BDD réel convient directement ; seul
  `classroom_idx` (et `candidate_classroom_idxs`/`FixedRoomBooking.classroom_idx`/`Preference.
  resource_id` pour une préférence "Classroom") a besoin du mapping id<->index.
  Vérifié par 2 tests Rust autonomes (`solve_tests.rs`) et 2 tests d'intégration Python de bout en
  bout sur BDD réelle. Les DEUX domaines ont maintenant une vraie résolution SolverForge câblée,
  toujours derrière `SOLVER_ENGINE = "timefold"` (aucun changement de production).
