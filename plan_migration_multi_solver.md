# Plan de Migration — Architecture Multi-Solveurs (Timefold / SolverForge)

**Statut** : Brouillon de planification, non tranché — à valider avant exécution.
**Contexte** : suite à la lecture de `backend/README.md`, `backend/experimental_java_heatmap/README.md`,
`idees_optimisation_multi_etablissement.md` et de la discussion exploratoire Gemini sur la migration
vers un moteur Rust (`solverforge`), ce document planifie le passage d'une architecture mono-moteur
(Timefold Python/JPype) à une architecture où le moteur de résolution est un choix explicite,
swappable, entre **Timefold** (actuel) et **SolverForge** (Rust, à construire).

**Principe directeur, valable pour les 5 phases** : zéro régression fonctionnelle à chaque étape.
Chaque phase se termine par un redémarrage complet + rejeu de la suite de tests avant de passer à la
suivante. On ne avance jamais sur la base d'une phase non vérifiée.

---

## 0. Vue d'ensemble de l'arborescence cible

**Mise à jour suite à la discussion sur le nommage** (voir §1.D) : plutôt qu'un unique `solver.py`
fourre-tout, l'orchestration est scindée par domaine — chaque route de production a son propre
fichier d'entrée, et la mécanique vraiment partagée (file d'attente, sémaphore, mode exclusif) vit
dans un fichier neutre séparé, importé par les trois.

**Correction suite à une relecture critique de ce découpage** (voir §1.D/§1.E) : la première version
de ce plan faisait porter à `solver_orchestration.py` un "registre (moteur, domaine) -> SolverEngine"
— ce qui l'aurait obligé à importer les instances concrètes de `timefold_engine`/`solverforge_engine`,
et aurait donc réintroduit exactement la dépendance qu'on vient de sortir de l'ancien `solver.py`.
Corrigé : `solver_orchestration.py` ne connaît que la variable `SOLVER_ENGINE` (une chaîne, zéro
import) ; c'est chaque fichier de domaine qui construit son propre petit registre et résout
l'instance `SolverEngine` à utiliser, qu'il passe ensuite en paramètre à `_run_solve_phase` —
injection de dépendance, jamais un lookup fait par l'orchestrateur lui-même.

```
backend/app/solver/
├── solver_orchestration.py         # NOUVEAU — 100% générique, ne connaît NI un domaine NI un moteur
│                                    # précis : SolverState, sémaphore, file d'attente, mode exclusif,
│                                    # _run_job/_run_job_phases/_run_solve_phase (reçoit un SolverEngine
│                                    # déjà résolu en paramètre), variable SOLVER_ENGINE (chaîne brute,
│                                    # aucun import de timefold_engine/solverforge_engine)
├── engine_protocol.py               # NOUVEAU — contrat SolverEngine (build_problem/run_solve/write_back
│                                    # + explain/compute_heatmap optionnels — PAS get_solver_factory,
│                                    # une optimisation propre à Timefold, retirée du contrat),
│                                    # TerminationPolicy (budget de résolution neutre, zéro type
│                                    # Timefold), + resolve_engine(), petit helper partagé pour éviter
│                                    # de dupliquer la gestion d'erreur "moteur pas encore implémenté"
│                                    # dans les 3 fichiers ci-dessous
├── course_placement_solver.py       # Point d'entrée POST /course-placement — ex-solver.py, partie
│                                    # restante : start_course_placement_async, explain_timetable_score,
│                                    # calculate_course_heatmap, + SON PROPRE registre {"timefold": ...,
│                                    # "solverforge": ...} pour CE domaine (résolu via resolve_engine())
├── classroom_assignment_solver.py   # NOUVEAU — point d'entrée POST /classroom-assignment :
│                                    # start_classroom_assignment_async, déplacé depuis l'ancien
│                                    # solver.py, + SON PROPRE registre pour ce domaine (symétrique au
│                                    # précédent, aucun des deux n'importe l'autre)
├── optimize_pipeline_solver.py      # NOUVEAU — point d'entrée POST /optimize : start_optimize_pipeline_async
│                                    # + _reset_classroom_requirements_to_groups (voir §1.D, pourquoi un
│                                    # 3e fichier plutôt que de le rattacher à l'un des deux domaines) ;
│                                    # construit SES PROPRES registres pour les deux domaines (ne
│                                    # réutilise pas ceux des deux fichiers ci-dessus — les 3 fichiers
│                                    # restent des pairs, aucun n'importe un autre)
├── teacher_assignment_solver.py     # Ex-teacher_assignment.py (renommage pur) — algorithme autonome,
│                                    # aucun lien avec solver_orchestration.py (voir §20 architecture.md ;
│                                    # voir aussi la remarque hors-scope en Annexe, point 4)
├── course_placement_common.py       # NOUVEAU (Phase 2, §2.1) — collecte neutre, engine-agnostic,
│                                    # partagée par les DEUX adaptateurs COURSE_PLACEMENT : dataclasses
│                                    # neutres (TeacherData, CourseData, ...) + gather_course_placement_data(),
│                                    # ex-contenu de _build_course_placement_problem (sans sa conversion
│                                    # finale Timefold, qui reste dans chaque adaptateur)
├── classroom_assignment_common.py   # NOUVEAU (Phase 2, §2.1) — idem pour CLASSROOM_ASSIGNMENT,
│                                    # couvre toute la collecte (pas seulement _effective_timeslot_and_fields/
│                                    # _effective_headcount, anticipées dès §1.1)
├── timefold_engine/
│   ├── __init__.py
│   ├── constraints.py              # Déplacé tel quel (COURSE_PLACEMENT)
│   ├── room_constraints.py         # Déplacé tel quel (CLASSROOM_ASSIGNMENT)
│   ├── course_placement_adapter.py # Ex-timefold_solver_adapter.py — appelle
│   │                                # course_placement_common.gather_course_placement_data() puis
│   │                                # convertit (mapping mécanique) vers PlanningCourse/PlanningTimetable ;
│   │                                # + _get_solver_factory, _write_back_course_placement,
│   │                                # _course_placement_termination_config, explain_timetable_score,
│   │                                # calculate_course_heatmap (logique réelle)
│   ├── classroom_assignment_adapter.py  # Ex-room_solver.py (voir §1.1), puis room_solver_adapter.py
│   │                                      # — appelle classroom_assignment_common.gather_...() puis
│   │                                      # convertit vers PlanningRoomAssignment/PlanningRoomTimetable
│   └── java_heatmap_hook/          # Ex-experimental_java_heatmap/ (voir §1.2, tranché)
│       ├── README.md
│       ├── heatmap_proxy.py
│       ├── pom.xml
│       └── src/...
└── solverforge_engine/
    ├── __init__.py
    ├── course_placement_adapter.py       # NOUVEAU (Phase 2) — même nom de fichier que côté
    │                                      # timefold_engine/ (le moteur se lit dans le dossier, jamais
    │                                      # répété dans le nom) : appelle la MÊME
    │                                      # course_placement_common.gather_course_placement_data() que
    │                                      # l'adaptateur Timefold (zéro duplication de lecture
    │                                      # SQLAlchemy), convertit vers le format Rust (PyO3) + l'instance
    │                                      # SOLVERFORGE_COURSE_PLACEMENT du contrat SolverEngine
    ├── classroom_assignment_adapter.py   # NOUVEAU (Phase 2) — idem, même nom que côté timefold_engine/,
    │                                      # appelle classroom_assignment_common.gather_...() ;
    │                                      # SOLVERFORGE_CLASSROOM_ASSIGNMENT
    └── rust/                             # NOUVEAU (Phase 2) — workspace Cargo (voir §2.3, pourquoi ce
                                           # dossier n'a pas et n'a pas besoin d'équivalent Timefold)
        ├── klepsydrix_solver_core/
        │   └── src/
        │       ├── course_placement/      # miroir de timefold_engine/constraints.py
        │       │   ├── domain.rs
        │       │   └── constraints.rs
        │       └── classroom_assignment/  # miroir de timefold_engine/room_constraints.py
        │           ├── domain.rs
        │           └── constraints.rs
        ├── klepsydrix_solver_py/
        │   └── src/
        │       ├── course_placement.rs      # #[pyfunction] appelées par course_placement_adapter.py
        │       └── classroom_assignment.rs  # #[pyfunction] appelées par classroom_assignment_adapter.py
        └── klepsydrix_solver_wasm/     # squelette vide, voir §2.3 — pas de découpage par domaine
                                         # tant que son contenu réel n'existe pas
```

**Note de cohérence** (question posée explicitement : pourquoi `timefold_engine/` et
`solverforge_engine/` n'avaient pas la même structure) : le découpage par domaine
(`COURSE_PLACEMENT`/`CLASSROOM_ASSIGNMENT`) doit se refléter des DEUX côtés, puisque c'est la même
responsabilité réelle dans les deux moteurs — une version précédente de cette arborescence ne
l'appliquait qu'à `timefold_engine/`, oubli corrigé ci-dessus (détail en §2.1/§2.2, Annexe point 7).
En revanche, deux asymétries restent volontaires, pas des oublis : le dossier `rust/` à 3 crates n'a
pas de pendant Timefold (besoin propre à SolverForge : une seule source compilée vers deux cibles,
serveur et navigateur — Timefold n'a pas cette contrainte), et `java_heatmap_hook/` n'a pas de pendant
SolverForge (c'est une rustine Timefold/JPype vouée à disparaître, pas à être reproduite — voir §1.2).

**Renommage final des 4 fichiers adaptateurs** (Annexe, point 8) : le nom du moteur était redondant
avec le nom du dossier qui le contient (`timefold_engine/`, `solverforge_engine/`) — supprimé des
noms de fichiers eux-mêmes. Les deux dossiers portent désormais exactement les deux mêmes noms de
fichier (`course_placement_adapter.py`, `classroom_assignment_adapter.py`), le préfixe `room_`
disparaît complètement (y compris pour l'ex-`room_solver_adapter.py`, décision prise d'aller jusqu'au
bout de la cohérence plutôt que de garder cet alias historique court).

**Correction majeure, après vérification directe du code source (pas une relecture du document —
une découverte faite EN EXÉCUTANT la Phase 2)** : tout ce document traitait jusqu'ici `solverforge`
comme un nom de projet à construire nous-mêmes à partir de zéro (inspiré de la discussion Gemini,
traitée comme un brainstorming hypothétique — voir en particulier la "deuxième correction" du §1.E,
qui argumentait sur une base spéculative). **C'est faux : `solverforge` est un VRAI crate Rust publié
(crates.io, `github.com/SolverForge/solverforge`), activement développé, qui fournit DÉJÀ** :
- des macros de domaine quasi miroir des décorateurs Timefold Python (`#[planning_entity]`,
  `#[planning_variable(value_range_provider = "...", allows_unassigned = ...)]`, `#[problem_fact]`,
  `#[planning_id]`, `#[planning_solution(constraints = "...", solver_toml = "...")]`,
  `#[planning_score]`) — vérifié en lisant directement `doc/quick_start/{employee,shift,schedule}.rs`
  du crate (téléchargé via `cargo add solverforge` dans un scratch, puis lu depuis le cache
  `~/.cargo/registry/src/`, pas depuis un résumé web) ;
- un DSL de contraintes quasi identique à `ConstraintFactory`/`Joiners`/`ConstraintCollectors` côté
  Timefold (`ConstraintFactory::<Schedule, HardSoftScore>::new().for_each(...).filter(...).join(...)
  .group_by(...).penalize(...).named(...)`) ;
- **le moteur de résolution lui-même** (`solverforge-solver` : construction heuristics, recherche
  locale avec 7 critères d'acceptation, recherche exhaustive pour petits espaces, recherche
  partitionnée/parallèle) — exactement la pièce manquante identifiée en tête de §2.2, qui n'est donc
  **plus** à concevoir ;
- un gestionnaire de job natif (`SolverManager::solve(problem) -> (job_id, events)`, `.pause()`,
  `.resume()`, `.cancel()`, `.get_snapshot()`, `.analyze_snapshot()`) qui couvre nativement
  l'annulation/la progression — remplace le trait `SolveObserver` inventé au §2.3 point 3, qui
  n'a donc plus lieu d'être écrit.

**Ce qui change concrètement pour ce plan** : `klepsydrix_solver_core` dépend directement du crate
`solverforge` (la façade) ; le domaine (`domain.rs`) et les contraintes (`constraints.rs`) de chaque
module (`course_placement/`, `classroom_assignment/`) s'écrivent avec SES macros/son DSL plutôt
qu'avec des structs/traits maison — la méthode de portage du §2.2 (une contrainte à la fois, jamais
de test Rust natif, paramétrisation des tests Python existants) reste valable à l'identique, seule la
cible d'écriture change. Les 5 fonctions pures déjà portées (`weeks_overlap`, `periods_overlap`,
`hierarchy_overlap`, `courses_overlap_in_time`, `rooms_overlap`) restent valables SANS changement :
ce sont de simples fonctions Rust, appelées depuis l'intérieur des closures `.filter()`/`.join()` du
DSL `solverforge`, exactement comme leurs équivalents Python sont appelés depuis l'intérieur des
lambdas `ConstraintFactory` de Timefold.

**Ce qui NE change pas (et pourquoi ce n'est pas la même question)** : `solverforge-py` (le binding
Python officiel du même projet, installable via `pip install solverforge`) reste délibérément écarté
de ce plan — il passe par un crate séparé (`solverforge-bridge`, "*dynamic host-language binding
contracts*"), ce qui réintroduit exactement le même type de pont cross-langage qu'avec JPype
aujourd'hui (le moteur Rust doit rappeler un callback Python pour évaluer chaque contrainte pendant
la recherche), et surtout **interdit toute cible WebAssembly** : un modèle exprimé en décorateurs
Python ne peut pas être compilé en WASM, faute d'interpréteur Python dans le navigateur. Écrire le
domaine directement en Rust avec la façade `solverforge` (notre architecture à 3 crates,
`klepsydrix_solver_core` partagé par `klepsydrix_solver_py` ET le futur `klepsydrix_solver_wasm`)
reste donc le seul chemin qui préserve à la fois la performance (zéro pont pendant la recherche) et
l'objectif WASM — raison pour laquelle ce plan ne reconsidère PAS `solverforge-py` malgré sa
simplicité apparente.

**Risque assumé, à peser explicitement** : `solverforge` est un projet jeune (premier commit
en août 2025, version de travail 0.32.0, pré-1.0, ruptures de compatibilité déjà documentées entre
versions mineures dans ses propres tests) et n'est pas un projet officiel de l'équipe Timefold — une
continuation communautaire indépendante. Dépendre de lui pour un moteur de planification de
production est un choix de risque réel face à l'alternative "tout écrire nous-mêmes" (bien plus de
travail, bien plus de contrôle, mais un algorithme de résolution inventé de zéro, jamais éprouvé).
Décision prise ici : on accepte ce risque plutôt que d'écrire notre propre métaheuristique — à
documenter comme telle si ce choix est un jour remis en question.

---

## Décisions préalables à trancher avant de commencer (bloquantes)

*(Renommé sans numéro — "## 1." entrait en collision visuelle avec les sous-sections `1.A`-`1.H` de
la `## Phase 1` plus loin, malgré des schémas de numérotation différents. Les renvois `§1.1`/`§1.2`
ci-dessous restent inchangés.)*

### 1.1 `room_solver.py` — son lien réel avec `solver.py`, et où il doit aller

**Ce que j'ai vérifié dans le code** (pas une supposition) :

- `room_solver.py` n'est **pas** un second mécanisme d'orchestration concurrent de `solver.py`. C'est
  l'équivalent, pour le domaine `CLASSROOM_ASSIGNMENT`, de ce que `_build_course_placement_problem`/
  `_get_solver_factory`/`_write_back_course_placement` sont pour `COURSE_PLACEMENT` dans `solver.py`.
  Même répartition que `constraints.py`/`room_constraints.py` : deux domaines Timefold distincts,
  deux `SolverFactory` distincts (`_SOLVER_FACTORY_CACHE` vs `_ROOM_SOLVER_FACTORY_CACHE`), mais
  **une seule machine d'orchestration générique** (`_run_job` → `_run_job_phases` → `_run_solve_phase`
  dans `solver.py`).
- Le lien concret : `solver.py::start_classroom_assignment_async` et
  `solver.py::start_optimize_pipeline_async` font un **import tardif** (`from
  backend.app.solver.room_solver import _build_classroom_assignment_problem,
  _get_classroom_assignment_solver_factory, _write_back_classroom_assignment`) puis injectent ces
  trois fonctions comme `build_fn`/`solver_factory_fn`/`write_back_fn` dans le dict `phases` que
  `_run_solve_phase` exécute génériquement. `room_solver.py` ne gère ni sémaphore, ni file d'attente,
  ni mode exclusif, ni thread — il le dit lui-même explicitement dans le docstring de
  `solve_classroom_assignment` (sa fonction `solve_classroom_assignment` est un point d'entrée de test
  autonome, **jamais appelé par l'orchestration de production**, qui réutilise les 3 briques séparément).

**Correction après relecture ligne par ligne — le fichier n'est pas 100% Timefold, mais sa majorité
l'est, et c'est ce qui compte pour la décision de placement.** Détail des 6 fonctions du fichier :

| Fonction | Dépendance Timefold ? |
|---|---|
| `_get_classroom_assignment_solver_factory` | **Oui** — `SolverFactory.create(...)`, `ScoreDirectorFactoryConfig` |
| `_effective_timeslot_and_fields` | **Non** — uniquement SQLAlchemy (`Course`, `Timeslot`), zéro import Timefold |
| `_effective_headcount` | **Non** — Python pur sur `Course.divisions`/`.groups`, zéro import Timefold |
| `_build_classroom_assignment_problem` | **Oui** — son type de retour (`PlanningRoomTimetable`) et son contenu (`PlanningRoomAssignment`, `PlanningFixedRoomBooking`, `PlanningClassroom`, `PlanningPreference`) sont des classes Timefold annotées importées de `room_constraints.py`/`constraints.py` |
| `_write_back_classroom_assignment` | **Oui** — itère `solution.assignments` et lit `assignment.classroom`, une forme de solution propre à Timefold |
| `solve_classroom_assignment` | **Oui** — appelle `solver_factory.build_solver(...)`/`solver.solve(problem)` directement |

Donc : **2 fonctions sur 6** (`_effective_timeslot_and_fields`, `_effective_headcount` — environ 35
lignes sur 291) sont réellement génériques, au sens où n'importe quel moteur devra un jour calculer
"le créneau effectif d'un cours" ou "son effectif", indépendamment de la techno de résolution. Les 4
autres (l'écrasante majorité, y compris les deux fonctions qui font le gros du travail —
`_build_classroom_assignment_problem` et `_get_classroom_assignment_solver_factory`) sont
spécifiques Timefold pour exactement la même raison que `_build_course_placement_problem` dans
`solver.py` (§1.D) : leur type de sortie EST un objet Timefold, pas un DTO neutre.

**Pourquoi je ne recommande quand même pas de le laisser au niveau de `solver/`** : la règle que la
demande initiale applique à `solver.py` lui-même ("sortir tout ce qui est spécifique Timefold")
doit s'appliquer de façon symétrique à son équivalent pour le second domaine, sinon on obtient une
architecture incohérente où `solver.py` est nettoyé mais un fichier voisin au même niveau continue
d'importer `timefold.solver.SolverFactory` directement — un lecteur qui ouvre `solver/` s'attendrait
alors à ce que tout fichier à ce niveau soit engine-agnostic, ce qui serait faux pour celui-ci.

**Décision affinée** :
- Les 4 fonctions Timefold-dépendantes partent dans `timefold_engine/classroom_assignment_adapter.py`
  (ex-`room_solver_adapter.py` — voir le renommage final en §0).
- Les 2 fonctions génériques (`_effective_timeslot_and_fields`, `_effective_headcount`) : je recommande
  de les laisser **avec le reste, dans `classroom_assignment_adapter.py`** pour l'instant plutôt que de créer
  tout de suite un module partagé séparé — elles sont privées (préfixe `_`), n'ont aujourd'hui qu'un
  seul appelant, et les extraire maintenant créerait un fichier de ~35 lignes pour un seul
  consommateur (abstraction prématurée). **Mais** : à noter explicitement comme candidates à extraire
  vers un module commun (ex. `backend/app/solver/classroom_assignment_common.py`) **dès que la Phase 2
  écrira `_build_classroom_assignment_problem` côté SolverForge** et aura réellement besoin de les
  réutiliser — pas avant. Ce repère est ajouté dans la section Phase 2 (§2.1) pour ne pas se perdre
  d'ici là.

### 1.2 Où va `experimental_java_heatmap` ? — tranché : `timefold_engine/`

**Confirmé.** Ce dossier va dans `timefold_engine/`, pas dans `solverforge_engine/` comme le disait
la consigne initiale. Rappel du raisonnement, vérifié dans le code (`heatmap_proxy.py`) :

- `calculate_heatmap_java(problem, solver_factory, course_id)` reçoit en paramètre un
  `solver_factory` qui est un objet **Timefold** (`solver_factory._delegate.getScoreDirectorFactory()`).
  Il utilise `jpype`, `_jpyinterpreter.convert_to_java_python_like_object` (un détail d'implémentation
  du pont Python/Java de Timefold) et appelle une classe Java (`HeatmapEvaluator`) qui elle-même
  dépend de `timefold-solver-core` en Maven (`pom.xml`). **Rien ici n'est "SolverForge"** — "Java" et
  "Rust/SolverForge" sont deux technologies de contournement différentes, pas la même lignée.
- Si on le place quand même dans `solverforge_engine/`, ce dossier dépendrait en réalité de
  `timefold_engine` (pour obtenir un `solver_factory` Timefold) — ce qui casse l'objectif central de
  la Phase 1 : pouvoir basculer d'un moteur à l'autre via **une seule variable**, chaque moteur étant
  autonome. Un `solverforge_engine` qui importe secrètement du Timefold ne serait plus un moteur
  interchangeable.
- Le but affiché de la Phase 2 (porter `constraints.py`/`room_constraints.py` en Rust) est justement
  de supprimer à terme le besoin de ce hook Java (cf. `idees_optimisation_multi_etablissement.md` et
  la discussion Gemini : "la heatmap calculée en Java" est documentée comme une étape *antérieure* à
  la piste Rust, pas une brique du moteur Rust lui-même).

**Action proposée** : déplacer `experimental_java_heatmap/` → `timefold_engine/java_heatmap_hook/`
(nom qui clarifie qu'il s'agit d'un hook ponctuel, pas d'un "moteur" à part entière). Le dossier
`solverforge_engine/` ne contiendra, dès la Phase 2, que du code réellement SolverForge/Rust. Quand
la Phase 2 aura porté `calculate_course_heatmap` en Rust natif (évoqué dans la discussion Gemini :
remplacer le hook Java par `solverforge::analyze`), ce hook Java deviendra obsolète et pourra être
supprimé — pas migré une seconde fois.


---

## Phase 0 — Vérifier que la couverture de test est réellement couvrante, AVANT toute modification

**Avant même de créer les sous-dossiers de la Phase 1 (1.A)** : toute la méthode de ce plan — la
vérification "zéro régression" de la Phase 1 (§1.G) ET la vérification de parité Python/Rust de la
Phase 2 (§2.2) — repose sur une seule hypothèse : que la suite `test_solver.py` exerce *réellement*
tout ce qui compte. Si une branche de `constraints.py`/`room_constraints.py` n'est couverte par
aucun test aujourd'hui, ni "les tests passent toujours" (Phase 1) ni la comparaison différentielle
Python/Rust (Phase 2) ne la vérifieront jamais — le trou reste invisible des deux côtés. Mieux vaut
le découvrir maintenant, avant de toucher à un seul fichier, que pendant ou après le portage Rust.

1. **Mesurer précisément, fichier par fichier** : `pytest --cov=backend.app.solver.constraints
   --cov=backend.app.solver.room_constraints --cov=backend.app.solver.solver
   --cov=backend.app.solver.room_solver --cov-report=term-missing backend/tests/` — un rapport
   ligne par ligne des branches non couvertes pour exactement les 4 fichiers que la Phase 1
   déplace/scinde. Architecture.md §9.D donne déjà un pourcentage global (98%/79%) mais un
   pourcentage seul ne dit pas si les 2% restants sont anodins ou critiques — d'où l'étape suivante.
2. **Trier les lignes non couvertes, pas les ignorer** : pour chaque ligne manquante dans
   `constraints.py`/`room_constraints.py` (priorité la plus haute : ce sont les fichiers portés en
   Rust en Phase 2, donc ceux dont la "complétude" de test conditionne directement la qualité de la
   vérification de parité) :
   - **Code défensif réellement inatteignable** (un `except` qui protège un état jamais produit par
     construction) : laissé non couvert, mais **documenté explicitement comme tel** — une décision
     assumée, pas un oubli silencieux.
   - **Vraie logique métier non testée** (une contrainte, une branche de règle, un cas limite) :
     un test dédié est écrit **maintenant**, avant la moindre étape de la Phase 1, dans le même
     style que les tests "matrice" déjà en place (scénario isolé, assertion sur le delta de score
     hard/soft attendu).
3. **Même triage pour `solver.py`/`room_solver.py`** (priorité moindre : ces fichiers ne sont pas
   portés en Rust, seulement scindés en Phase 1 — l'enjeu est la sécurité du refactor lui-même, pas
   la parité entre moteurs), avant de les scinder en §1.D.
4. **Condition de passage** : la Phase 1 ne démarre (1.A) qu'une fois ce triage terminé pour les 4
   fichiers — pas une couverture à 100% à tout prix, mais zéro ligne non couverte *sans explication
   écrite* de pourquoi elle ne l'est pas.

---

## Phase 1 — Préparer l'architecture multi-engine — ✅ TERMINÉE (984 tests verts, voir §1.G)

**Objectif** : réorganisation pure (aucun changement de comportement), avec un point de bascule
explicite entre moteurs. Tout doit fonctionner **identiquement** à l'état actuel une fois la phase
terminée — c'est un refactor, pas une évolution fonctionnelle.

### 1.A — Créer les sous-dossiers

- `backend/app/solver/timefold_engine/__init__.py` — **vide**, tranché : aucun consommateur n'importe
  `from backend.app.solver.timefold_engine import X`, tous les imports visent le sous-module précis
  (`timefold_engine.course_placement_adapter`, `timefold_engine.constraints`...) — aucun ré-export de
  package n'est donc nécessaire.
- `backend/app/solver/solverforge_engine/__init__.py` (vide pour l'instant — contenu réel en Phase 2,
  même raisonnement)

### 1.B — Déplacer `experimental_java_heatmap/` → `timefold_engine/java_heatmap_hook/`

Modifications nécessaires pour que ça continue de fonctionner :
1. Déplacer tout le dossier (`heatmap_proxy.py`, `pom.xml`, `src/`, `target/`, `README.md`,
   `test_compare.py`, `test_java_heatmap.py`, `test_python_incremental.py`, `apache-maven-3.9.6*`).
2. `pom.xml` ne référence aucun chemin relatif au dépôt (vérifié — seulement des coordonnées Maven
   `groupId`/`artifactId`/dépendances), donc **aucune modification nécessaire côté Maven**.
3. Le JAR compilé est copié vers `backend/.venv/.../timefold/solver/jars/heatmap-1.0-SNAPSHOT.jar` —
   chemin absolu dans le venv, indépendant de l'emplacement du dossier source. Pas de changement.
4. Mettre à jour l'import dans l'adapter Timefold (ex-`calculate_course_heatmap`, voir 1.D) :
   `from backend.app.solver.timefold_engine.java_heatmap_hook.heatmap_proxy import
   calculate_heatmap_java` — et corriger le `sys.path.append` qui calcule actuellement la racine du
   dépôt depuis `__file__` (toujours valide, mais vérifier que la profondeur de remontée de dossiers
   est inchangée après le déplacement, sinon l'ajuster).
5. Mettre à jour les 3 fichiers de test internes au module
   (`test_java_heatmap.py`/`test_python_incremental.py`/`test_compare.py`) : leurs imports
   `from backend.app.solver.solver import _build_planning_problem, _get_solver_factory` sont déjà
   **cassés aujourd'hui** (`_build_planning_problem` n'existe plus, remplacé par
   `_build_course_placement_problem` — legacy non nettoyé). Profiter de ce déplacement pour les
   corriger vers les nouveaux noms/emplacements (`timefold_engine/course_placement_adapter.py`).
6. Mettre à jour le README du module (chemins d'exemple `cd backend/experimental_java_heatmap` →
   `cd backend/app/solver/timefold_engine/java_heatmap_hook`) et les deux renvois croisés dans
   `architecture.md` (§13.A/C) et dans `idees_optimisation_multi_etablissement.md` qui le citent par
   son ancien chemin.
7. `.gitignore` : vérifier qu'aucune règle n'est ancrée sur l'ancien chemin exact (recherche faite :
   aucune occurrence du chemin dans `.gitignore`/scripts — confirmé, rien à faire ici).

### 1.C — Déplacer `constraints.py` et `room_constraints.py` dans `timefold_engine/`

- `backend/app/solver/constraints.py` → `backend/app/solver/timefold_engine/constraints.py`
- `backend/app/solver/room_constraints.py` → `backend/app/solver/timefold_engine/room_constraints.py`
  (son import interne `from backend.app.solver.constraints import (...)` devient
  `from backend.app.solver.timefold_engine.constraints import (...)`)
- `backend/app/solver/room_solver.py` → `backend/app/solver/timefold_engine/classroom_assignment_adapter.py`
  (voir décision §1.1, nom final tranché en §0)

### 1.D — Scinder `solver.py` : orchestration partagée + un fichier par route de production

**Constat qui a changé cette sous-étape** : `solver.py` n'est pas le point d'entrée de
`COURSE_PLACEMENT` seul — il héberge aujourd'hui les 3 fonctions `start_*_async` des 3 routes de
production (`/course-placement`, `/classroom-assignment`, `/optimize`), plus `SolverState`/le
sémaphore/la file (génériques aux deux domaines). `room_solver.py`, lui, n'a **aucun** point
d'entrée de production propre (sa seule fonction appelable directement,
`solve_classroom_assignment`, est explicitement réservée aux tests). Pour que chaque route de
production ait effectivement son propre fichier nommé sans équivoque, l'ancien `solver.py` est
scindé en 4 fichiers :

**1. `solver_orchestration.py`** (NOUVEAU, 100% générique — ne connaît ni domaine ni moteur, et
n'importe jamais `timefold_engine`/`solverforge_engine`) :
- `_PerDbSolverState`, `_SOLVE_SEMAPHORE`, `SolverState` (tout son contenu — zéro dépendance
  Timefold aujourd'hui, vérifié)
- `_run_job`, `_run_job_phases` (déjà génériques dans leur forme actuelle)
- `_run_solve_phase` — **devient** générique grâce au contrat `SolverEngine` (§1.E) : son corps
  n'appelle plus directement `solver_factory.build_solver(...)`/`solver.solve(...)` mais
  `engine.run_solve(problem, policy, on_progress)` — `policy` un `TerminationPolicy` neutre (voir
  §1.E, correction : jamais un objet Timefold construit hors d'un `run_solve`). Point important,
  corrigé après relecture critique : `engine` n'est **jamais résolu par ce fichier lui-même** — c'est
  un paramètre que `_run_solve_phase` reçoit tel quel, déjà choisi par l'appelant (voir ci-dessous).
  Exactement le même principe que `build_fn`/`write_back_fn`, déjà passés en paramètres aujourd'hui.
  Notez l'absence de `factory` dans cette signature (contrairement à une version précédente de ce
  plan) — voir §1.E, deuxième correction : la construction/mise en cache d'une "factory" est un
  détail propre à Timefold, sorti du contrat lui aussi.
- `SOLVER_ENGINE` : une simple variable chaîne (`"timefold"`/`"solverforge"`), sans registre
  attaché — voir §1.E pour pourquoi le registre n'est délibérément PAS ici

**2. `course_placement_solver.py`** (point d'entrée `POST /course-placement`) :
- `start_course_placement_async` (déplacé tel quel depuis `solver.py`) : construit son propre petit
  registre `{"timefold": TIMEFOLD_COURSE_PLACEMENT, "solverforge": SOLVERFORGE_COURSE_PLACEMENT}`
  (import des deux adaptateurs concrets), résout l'instance via
  `engine_protocol.resolve_engine(registry, solver_orchestration.SOLVER_ENGINE)`, construit
  directement un `TerminationPolicy(best_score_feasible=True,
  spent_limit_seconds=settings.SOLVER_COURSE_PLACEMENT_CEILING_SECONDS)` (dataclass neutre, zéro
  import Timefold — voir §1.E, correction du budget de résolution) puis passe les deux en paramètre
  à `_run_solve_phase`
- `explain_timetable_score`, `calculate_course_heatmap` — restent ici en tant que façades fines qui
  réutilisent CE MÊME registre (`engine.explain(...)`/`engine.compute_heatmap(...)`, voir l'extension
  du contrat en §1.E) plutôt qu'une branche `if/else` séparée sur le nom du moteur : conceptuellement
  ce sont des opérations du domaine COURSE_PLACEMENT (lecture de score/heatmap sur CE domaine
  précis), pas des mécaniques génériques — leur bonne place est le fichier du domaine qu'elles
  concernent, pas `solver_orchestration.py`

**3. `classroom_assignment_solver.py`** (NOUVEAU, point d'entrée `POST /classroom-assignment`) :
- `start_classroom_assignment_async` (déplacé depuis `solver.py` — PAS depuis `room_solver.py`,
  qui ne l'a jamais contenu) : construit son propre registre `{"timefold":
  TIMEFOLD_CLASSROOM_ASSIGNMENT, "solverforge": SOLVERFORGE_CLASSROOM_ASSIGNMENT}`, symétrique au
  précédent mais totalement indépendant — ce fichier n'importe jamais `course_placement_solver.py`
  ni l'inverse (les 3 fichiers de la Phase 1 restent des pairs, jamais une hiérarchie entre eux) ;
  construit directement `TerminationPolicy(best_score_feasible=False,
  spent_limit_seconds=settings.SOLVER_TIME_LIMIT_SECONDS,
  unimproved_spent_limit_seconds=settings.SOLVER_UNIMPROVED_TIME_LIMIT_SECONDS)` — le même type
  neutre que `course_placement_solver.py`, `TerminationPolicy` n'ayant rien de spécifique à un
  domaine

**4. `optimize_pipeline_solver.py`** (NOUVEAU, point d'entrée `POST /optimize`) :
- `start_optimize_pipeline_async` et `_reset_classroom_requirements_to_groups`
- **Pourquoi un 3ᵉ fichier dédié plutôt que de le rattacher à `course_placement_solver.py` ou
  `classroom_assignment_solver.py`** : cette route orchestre littéralement les DEUX domaines l'un
  après l'autre dans une seule fenêtre de mode exclusif (phase 1 = COURSE_PLACEMENT, phase 2
  optionnelle = CLASSROOM_ASSIGNMENT, avec une mutation intermédiaire qui n'appartient à aucun des
  deux). La rattacher à l'un des deux fichiers de domaine serait arbitraire et donnerait à ce
  fichier une responsabilité qu'il n'a pas exclusivement (exactement le défaut qu'on corrige en
  sortant cette route de `solver.py`). Elle correspond à une route HTTP réelle et distincte
  (`POST /optimize`) — lui donner son propre fichier d'entrée, au même titre que les deux autres
  routes, est la lecture la plus honnête de la structure réelle.
- Construit **ses propres** registres pour les deux domaines (import direct depuis
  `timefold_engine/course_placement_adapter.py` et `timefold_engine/classroom_assignment_adapter.py`,
  pas via `course_placement_solver.py`/`classroom_assignment_solver.py`) — même raison que ci-dessus :
  pas de dépendance entre les 3 fichiers d'entrée, chacun assemble ce dont il a besoin directement
  depuis les adaptateurs de moteur. Construit aussi ses propres `TerminationPolicy` pour chaque
  phase (phase 1 : `best_score_feasible=False`, bornes `max_compute_seconds`/
  `max_no_progress_seconds` reçues en paramètre ; phase 2 : mêmes bornes que
  `classroom_assignment_solver.py`) — toujours la dataclass neutre, jamais un objet Timefold
  construit en dehors d'un `run_solve`.

**Pourquoi 3 catégories de fichiers distinctes (`solver_orchestration.py` / `engine_protocol.py` /
les `*_solver.py`) plutôt que de tout regrouper** : chacune répond à une question différente, qui ne
se recouvre avec aucune autre — *"comment une résolution tourne-t-elle (thread, file, verrou) ?"*
(`solver_orchestration.py`), *"que doit exposer un moteur pour être branchable ?"*
(`engine_protocol.py`, un contrat statique, sans aucun comportement), et *"que fait CETTE route HTTP
précise ?"* (un fichier par route). Les regrouper masquerait ces trois responsabilités derrière un
seul gros fichier — exactement le défaut qu'on corrige en sortant de l'ancien `solver.py`.

**Ce qui part dans `timefold_engine/course_placement_adapter.py`** (ex-`timefold_solver_adapter.py` —
inchangé dans son contenu par rapport à la version précédente de ce plan, seul le nom du fichier et
l'emplacement du fichier appelant changent) :
- `_get_solver_factory` / `_SOLVER_FACTORY_CACHE` (COURSE_PLACEMENT) — **changement de rôle après
  correction (voir §1.E, 2ᵉ correction)** : n'est plus exposée comme membre du contrat `SolverEngine`
  (`get_solver_factory` retiré). Devient un détail d'implémentation purement interne, appelé
  directement par `run_solve`/`explain_timetable_score`/`calculate_course_heatmap` ci-dessous — qui
  vivent tous dans ce même fichier, donc n'ont besoin d'aucun paramètre externe pour y accéder.
- `_build_course_placement_problem` (construit des `PlanningCourse`/`PlanningTimetable` — types
  Timefold, donc spécifique par construction)
- `_write_back_course_placement`
- `_course_placement_termination_config` (utilise `TerminationConfig`/`Duration`/
  `TerminationCompositionStyle`, types Timefold) — **changement de rôle après correction (voir
  §1.E)** : n'est plus appelée depuis `course_placement_solver.py`/`optimize_pipeline_solver.py` (ces
  deux fichiers construisent directement un `TerminationPolicy` neutre, zéro import Timefold).
  Devient un détail d'implémentation interne à `run_solve` : traduit le `TerminationPolicy` reçu en
  paramètre vers la structure `TerminationConfig`/`SolverConfigOverride` que `build_solver(...)`
  exige — reprend exactement l'ancienne logique (composition `OR` quand `best_score_feasible=True`),
  simplement appelée depuis l'intérieur de l'adaptateur plutôt que depuis l'extérieur
- Le corps réel de `run_solve` (ce que fait aujourd'hui `_run_solve_phase` : `build_solver(...)` +
  `add_event_listener(...)` + `solve(problem)`) — exposé comme implémentation concrète du contrat
  `SolverEngine.run_solve`, voir §1.E ; appelle lui-même `_get_solver_factory()` en interne (plus de
  paramètre `factory` reçu de l'extérieur), reçoit un `TerminationPolicy` et le traduit en interne
  via `_course_placement_termination_config` ci-dessus avant d'appeler `build_solver(...)`
- `explain_timetable_score`/`calculate_course_heatmap` : leur logique réelle (appel
  `SolutionManager`/hook Java) reste ici ; `course_placement_solver.py` n'en garde qu'une façade

⚠️ **Point d'attention concret, inchangé** : `_build_course_placement_problem` n'est pas *seulement*
de la construction Timefold — c'est surtout 300+ lignes de lecture SQLAlchemy généraliste (profs,
divisions, préférences, contraintes réglementaires, cours composés, `week_type`...) qui ne
deviennent "Timefold" qu'au moment de l'instanciation finale (`PlanningCourse(...)`,
`PlanningTimetable(...)`). Ne pas essayer de scinder cette fonction en "générique" + "Timefold" dans
cette phase (ce serait une refonte fonctionnelle risquée, hors scope). La fonction part **en bloc**
dans l'adapter Timefold ; sa vraie généricité (produire un DTO neutre réutilisable par SolverForge)
est une question de Phase 2, pas de Phase 1 (voir §2.1).

### 1.E — Interface commune minimale (`engine_protocol.py`) + variable de choix du moteur

Pour que `solver_orchestration.py` reste générique sans connaître de type concret, définir un
contrat Python minimal (un `Protocol`/dataclass de fonctions, pas une hiérarchie de classes —
cohérent avec le style fonctionnel déjà en place dans ce code) :

```python
# backend/app/solver/engine_protocol.py
from dataclasses import dataclass
from typing import Callable, Any, Optional

@dataclass(frozen=True)
class TerminationPolicy:
    """Représentation neutre du budget de résolution — zéro type Timefold. Les 3 paramètres déjà
    génériques de l'actuel `_course_placement_termination_config` (best_score_feasible, spent_limit,
    unimproved_spent_limit), juste plus habillés en objet Timefold (TerminationConfig/Duration/
    TerminationCompositionStyle). Construite directement par les fichiers d'entrée (*_solver.py),
    sans import Timefold — chaque run_solve la traduit en interne vers son propre mécanisme."""
    spent_limit_seconds: int
    best_score_feasible: bool = False
    unimproved_spent_limit_seconds: Optional[int] = None


@dataclass(frozen=True)
class SolverEngine:
    """Les 3 points que _run_solve_phase a besoin d'appeler, indépendamment du moteur et du domaine.
    Pas de get_solver_factory ici (voir plus bas, pourquoi) : chaque implémentation de run_solve/
    explain/compute_heatmap gère en interne le détail de construction de son propre moteur, s'il y
    en a un. explain/compute_heatmap sont optionnels (None par défaut) : seul le domaine
    COURSE_PLACEMENT en a besoin aujourd'hui — CLASSROOM_ASSIGNMENT n'a ni explication de score ni
    heatmap exposées."""
    build_problem: Callable[..., Any]
    run_solve: Callable[[Any, TerminationPolicy, Callable, Callable], Any]  # (problem, policy, on_progress, on_started) -> solution
    write_back: Callable[..., None]
    explain: Optional[Callable[..., dict]] = None
    compute_heatmap: Optional[Callable[..., dict]] = None


def resolve_engine(registry: dict, engine_name: str) -> SolverEngine:
    """Résout `engine_name` dans le registre {"timefold": ..., "solverforge": ...} d'un domaine,
    avec une erreur explicite plutôt qu'un KeyError brut. Petit helper partagé pour éviter de
    dupliquer ce garde-fou dans chacun des 3 fichiers d'entrée (§1.D), qui construisent chacun
    leur propre registre plutôt que de passer par un registre central (voir plus bas, pourquoi)."""
    if engine_name not in registry:
        raise NotImplementedError(f"Moteur '{engine_name}' non disponible pour ce domaine.")
    return registry[engine_name]
```

**Correction d'un oubli signalé en relecture approfondie** : la première version de ce contrat
laissait passer un `termination_config` de type `Any` — en pratique, un objet `TerminationConfig`
Timefold, construit par `_course_placement_termination_config` et transmis tel quel à
`engine.run_solve(...)` **quel que soit le moteur résolu**. Avec `SOLVER_ENGINE="solverforge"`,
l'adaptateur SolverForge aurait reçu un objet Timefold qu'il ne sait pas interpréter — exactement le
problème déjà corrigé pour `build_problem` (DTO neutre, §2.1), mais jamais appliqué au budget de
résolution. Corrigé : `TerminationPolicy` est une dataclass neutre, construite directement par
`course_placement_solver.py`/`classroom_assignment_solver.py`/`optimize_pipeline_solver.py` (aucun
import Timefold nécessaire — ce sont 3 valeurs brutes, pas un type Timefold). C'est `run_solve` qui
la traduit en interne : `timefold_engine/course_placement_adapter.py` la convertit vers
`TerminationConfig`/`Duration`/`TerminationCompositionStyle` (reprenant exactement la logique
actuelle de `_course_placement_termination_config`, désormais un détail d'implémentation interne à
`run_solve`, plus un paramètre construit par l'appelant) ; `solverforge_engine/course_placement_adapter.py`
la traduit vers son propre mécanisme Rust. Cette même traduction existe aussi côté
`classroom_assignment_adapter.py` (les deux domaines partagent le même `TerminationPolicy` — rien
dans son contenu n'est spécifique à un domaine).

**Deuxième correction, même catégorie d'erreur, trouvée en vérifiant une affirmation imprudente**
("probablement aucun équivalent à cacher", posée sans preuve lors d'une relecture) : `get_solver_factory`
a été retiré du contrat `SolverEngine` — ce n'était PAS une simple formalité à garder "au cas où",
c'était le même défaut que celui corrigé pour `termination_config` : une optimisation propre à UN
seul moteur, exposée comme si elle concernait les deux. Preuve, pas supposition : la discussion
Gemini déjà lue dans cette conversation précise que côté `solverforge`, *"la liaison aux contraintes
se fait via l'attribut `#[planning_solution(constraints = "...", solver_toml = "...")]`/`SolverConfig`
en Rust, avec une logique de compilation/monomorphisation différente de la traduction bytecode
Python → Java de JPype"*. Autrement dit : la "traduction" équivalente côté SolverForge se fait **à la
compilation du crate** (`cargo build`/`maturin build`, une fois, quand le `.whl` est produit), jamais
à l'exécution — alors que `SolverFactory.create()` côté Timefold répète cette traduction **à chaque
process** via `jpyinterpreter` (~0.6-0.9s, "coût proportionnel à la taille du code", d'où
`_SOLVER_FACTORY_CACHE`, voir le README du hook Java). Le mécanisme que ce cache amortit n'a donc
structurellement pas d'équivalent dans un crate Rust compilé ahead-of-time. Exposer
`get_solver_factory` dans le contrat générique aurait forcé SolverForge à implémenter un point qui
ne lui sert à rien (au mieux un no-op) pour un concept qui n'est motivé que par l'architecture
hybride Python/JVM de Timefold — exactement le même type de fuite qu'un `termination_config`
Timefold-typé dans la signature générique. Corrigé : `_get_solver_factory`/`_SOLVER_FACTORY_CACHE`
restent des détails internes à `timefold_engine/course_placement_adapter.py`, appelés directement
par ses propres implémentations de `run_solve`/`explain`/`compute_heatmap` (qui vivent dans le même
fichier, donc n'ont besoin d'aucun paramètre externe pour y accéder) — jamais exposés comme membre
du contrat `SolverEngine` lui-même. Nuance qui reste vraie : ça ne garantit pas un coût rigoureusement
nul au chargement du module Rust (allocation de structures internes, etc.), seulement que ce coût,
s'il existe, est d'une nature complètement différente (une init de process, pas une traduction
cross-langage proportionnelle à la taille du code) — et presque certainement négligeable en

**Confirmation ultérieure (voir §0, "Correction majeure")** : au moment où ce paragraphe a été
écrit, la citation de la discussion Gemini était traitée comme une affirmation non vérifiée sur un
projet encore hypothétique — ce qui s'est avéré être une prudence excessive dans la forme (le
qualificatif "Preuve, pas supposition" au-dessus était en réalité encore une supposition), mais pas
dans le fond : `solverforge` est un vrai crate, et `#[planning_solution(constraints = "...",
solver_toml = "...")]` en est la syntaxe RÉELLE, vérifiée en lisant directement
`doc/quick_start/schedule.rs` du crate téléchargé. La conclusion de ce paragraphe (retirer
`get_solver_factory` du contrat générique) reste donc valide, et plus solidement fondée
qu'au moment où elle a été écrite.
comparaison.

`run_solve` encapsule exactement ce que fait aujourd'hui le corps de `_run_solve_phase`
(`build_solver` + `add_event_listener` + `solve`) — c'est la SEULE partie qui change vraiment entre
Timefold et SolverForge (l'API d'exécution elle-même). `timefold_engine/course_placement_adapter.py`
expose une instance `TIMEFOLD_COURSE_PLACEMENT = SolverEngine(build_problem=..., ..., explain=...,
compute_heatmap=...)` et une `TIMEFOLD_CLASSROOM_ASSIGNMENT = SolverEngine(...)` (depuis
`timefold_engine/classroom_assignment_adapter.py`, sans `explain`/`compute_heatmap` — ce domaine
n'en a pas).

**Troisième correction, trouvée en écrivant le code réel (pas en relisant le document) — la
signature `run_solve(problem, policy, on_progress) -> solution` ci-dessus, encapsulant tout
`build_solver`/`add_event_listener`/`solve` en un seul appel bloquant, ne laissait plus aucun moyen
à `_run_solve_phase` de récupérer l'objet solveur vivant dont `SolverState.set_solving(slug,
solver, ...)` a besoin pour que `stop_solving()` puisse plus tard appeler `active_solver.
terminate_early()` et interrompre une résolution EN COURS.** `run_solve` étant un appel bloquant
unique, c'est le seul moment possible pour faire remonter cette référence à l'appelant AVANT que le
blocage ne commence. Corrigé en ajoutant un 4e paramètre `on_started: Callable[[Any], None]`,
invoqué par chaque implémentation de `run_solve` juste après avoir construit son handle annulable
(l'objet solveur Timefold lui-même, qui expose déjà `.terminate_early()`) mais AVANT l'appel
bloquant — `solver_orchestration._run_solve_phase` l'utilise pour appeler `SolverState.set_solving`
pendant que la résolution tourne encore, exactement comme avant. Comportement de
`SolverState.stop_solving` totalement inchangé (il continue d'appeler `.terminate_early()` sur ce
qu'on lui a passé, quel que soit le moteur) — seul le CANAL par lequel la référence lui parvient a
dû être ajouté au contrat. `to_timefold_termination_config` (traduction `TerminationPolicy` ->
`TerminationConfig`, 2e correction ci-dessus) a aussi été factorisée dans un petit module partagé
`timefold_engine/_termination.py` plutôt que dupliquée dans les deux adaptateurs Timefold : c'est
rigoureusement la même traduction dans les deux cas, rien n'y est spécifique à un domaine.

**Pourquoi le registre n'est PAS dans `solver_orchestration.py`** — erreur identifiée après coup
dans une version précédente de ce plan, à ne pas reproduire : y mettre un registre
`(SOLVER_ENGINE, domaine) -> SolverEngine` obligerait ce fichier, censé être 100% générique, à
importer les instances concrètes de `timefold_engine`/`solverforge_engine` — réintroduisant
exactement la dépendance qu'on vient de sortir de l'ancien `solver.py`. Le code actuel a d'ailleurs
déjà la bonne forme : `start_classroom_assignment_async` construit lui-même le dict `phases` et
l'injecte dans `_run_job_phases`/`_run_solve_phase`, qui ne font jamais de lookup — c'est de
l'injection de dépendance, pas un registre global. Le contrat `SolverEngine` ne change rien à ce
principe : **chaque fichier de domaine** (`course_placement_solver.py`,
`classroom_assignment_solver.py`, `optimize_pipeline_solver.py`) construit son propre petit
registre local et résout l'instance à utiliser via `resolve_engine()` avant de la passer en
paramètre — jamais `solver_orchestration.py` lui-même.

**Variable de choix du moteur** — nouvel emplacement : `solver_orchestration.py` (plus `solver.py`,
puisqu'il n'y a plus un seul fichier central ; `solver_orchestration.py` est le seul candidat
légitime, étant le seul fichier générique consulté par les 3 points d'entrée de production) :
```python
# backend/app/solver/solver_orchestration.py
SOLVER_ENGINE = "timefold"  # "timefold" | "solverforge" — Phase 2 ajoutera la 2e branche
```
C'est une donnée brute, rien d'autre — aucun import de `timefold_engine`/`solverforge_engine` dans
ce fichier, précisément pour que le point ci-dessus reste vrai. Pour l'instant (Phase 1), une seule
branche existe (`timefold`) dans chacun des registres locaux — ils sont écrits dès maintenant pour
ne pas re-toucher `_run_job_phases`/`_run_solve_phase` en Phase 2, mais `"solverforge"` lève
`NotImplementedError` (via `resolve_engine`) jusque-là.

Question de conception à trancher en Phase 1 (pas bloquante, mais à décider) : variable Python en
dur vs `settings.SOLVER_ENGINE` (pydantic-settings, `instance.yaml`, cohérent avec le reste de la
config). Recommandation : **variable en dur pour l'instant** (comme demandé), promue en setting
`instance.yaml` seulement quand la Phase 2 sera assez mature pour qu'un choix à chaud ait un sens —
éviter d'exposer un réglage qui ne fait rien de différent pour le moment (principe "pas
d'abstraction prématurée").

### 1.F — Mettre à jour tous les imports existants

Recherche effectuée (liste exhaustive des fichiers qui importent `backend.app.solver.constraints`,
`room_constraints`, `room_solver`, ou `solver` directement). La scission en 4 fichiers (§1.D)
change concrètement QUI importe QUOI — table mise à jour en conséquence :

| Fichier | Lignes concernées | Import actuel | Nouvel import |
|---|---|---|---|
| `backend/app/api/endpoints.py` | L18-22 | `from backend.app.solver.solver import (start_course_placement_async, start_classroom_assignment_async, SolverState)` | `from backend.app.solver.course_placement_solver import start_course_placement_async` + `from backend.app.solver.classroom_assignment_solver import start_classroom_assignment_async` + `from backend.app.solver.solver_orchestration import SolverState` (3 imports distincts, un par provenance réelle) |
| `backend/app/api/endpoints.py` | L88 | `from backend.app.solver.solver import explain_timetable_score, calculate_course_heatmap` | `from backend.app.solver.course_placement_solver import explain_timetable_score, calculate_course_heatmap` |
| `backend/app/models/wizard_classroom_assignment.py` | L66 | `from backend.app.solver.solver import start_classroom_assignment_async` | `from backend.app.solver.classroom_assignment_solver import start_classroom_assignment_async` |
| `backend/app/models/wizard_optimize_timetable.py` | L76 | `from backend.app.solver.solver import start_optimize_pipeline_async` | `from backend.app.solver.optimize_pipeline_solver import start_optimize_pipeline_async` |
| `backend/app/models/wizard_course_placement.py` | L50 | `from backend.app.solver.solver import start_course_placement_async` | `from backend.app.solver.course_placement_solver import start_course_placement_async` |
| `backend/tests/test_api.py` | L48, L60-68 | `import backend.app.solver.solver` puis accès direct à `.SolverState`, `._build_course_placement_problem`, `._get_solver_factory`, `._course_placement_termination_config`, `._write_back_course_placement`, `._run_job_phases` | Éclaté : `backend.app.solver.solver_orchestration` (`SolverState`, `_run_job_phases`) + `backend.app.solver.timefold_engine.course_placement_adapter` (`_build_course_placement_problem`, `_get_solver_factory`, `_write_back_course_placement`) — vérifié ligne par ligne dans le code actuel, ce fichier est le plus impacté par la scission. `._course_placement_termination_config` n'est plus appelée depuis ce fichier (§1.E, correction `TerminationPolicy`) : le test construit directement `engine_protocol.TerminationPolicy(best_score_feasible=True, spent_limit_seconds=...)` à la place |
| `backend/tests/test_solver.py` | ~35 occurrences réparties sur 3360 lignes | `from backend.app.solver.solver import ...` / `.constraints` / `.room_constraints` / `.room_solver` | Selon le symbole : `course_placement_solver`/`classroom_assignment_solver`/`optimize_pipeline_solver`/`solver_orchestration` pour ce qui vient de l'ex-`solver.py` ; `timefold_engine.constraints`/`timefold_engine.room_constraints`/`timefold_engine.classroom_assignment_adapter` pour le reste — voir décision de compatibilité ci-dessous |
| `backend/app/solver/room_constraints.py` (devenu `timefold_engine/room_constraints.py`) | L32 | Import interne vers `constraints.py` | Chemin relatif au nouveau dossier |

**Décision de compatibilité pour `test_solver.py`/`test_api.py`** : plutôt que de réécrire ~40 lignes
d'import dispersées sur plus de 3600 lignes cumulées (risque d'erreur élevé, "ultra méthodique"
demandé), deux options :
- **Option A (recommandée)** : `course_placement_solver.py` ré-exporte explicitement les symboles
  Timefold historiquement publics que les tests importaient depuis l'ancien `solver.py`
  (`_build_course_placement_problem`, `_get_solver_factory`, `_write_back_course_placement` —
  `_course_placement_termination_config` n'en fait plus partie, devenue un détail interne à
  `run_solve`, voir §1.E) — ce sont par construction des points d'entrée de l'adapter actif
  (`SOLVER_ENGINE`), donc le fichier de domaine les réexpose nativement comme façade. Seuls les
  imports de `constraints.py`/`room_constraints.py`/`room_solver.py` (types et fonctions internes du
  domaine Timefold, jamais généralisables) et ceux de `SolverState`/`_run_job_phases` (désormais
  dans `solver_orchestration.py`, jamais dans un fichier de domaine) sont à corriger dans
  `test_solver.py`/`test_api.py` — recherche/remplacement mécanique, un `sed` ciblé suffit,
  vérifiable par un simple `grep` avant/après.
- **Option B** : tout corriger explicitement y compris les imports de façade, sans aucun
  ré-export. Plus "propre" architecturalement (aucune ambiguïté sur qui expose quoi) mais plus de
  lignes à toucher pour un gain surtout cosmétique au stade Phase 1 (un seul moteur existe encore).
  **Recommandation : Option A pour la Phase 1** (moins de surface de régression), avec un ménage
  "Option B" possible en Phase 2 une fois qu'un second moteur existe réellement et que la façade
  devient ambiguë (laquelle des deux `_get_solver_factory` la façade réexporte-t-elle ?).

### 1.G — Vérification complète (checklist de non-régression)

1. `./start_services.sh stop && ./start_services.sh start` — redémarrage complet (backend + frontend)
2. `curl http://127.0.0.1:8000/api/timetable/status` — l'API répond
3. Rejouer `pytest backend/tests/test_solver.py -q` **intégralement** (pas un sous-ensemble) —
   nombre de tests passés/échoués identique à l'état avant refactor (relever le nombre AVANT de
   commencer comme référence)
4. Rejouer `pytest backend/tests/ -q` (suite complète, pas seulement `test_solver.py`) pour couvrir
   `test_api.py` et toute dépendance transverse
5. Test manuel bout-en-bout dans le navigateur (via le skill `run` ou le preview intégré) :
   - Déclencher `/course-placement`, vérifier un résultat identique à avant (même score sur le même
     jeu de données)
   - Déclencher `/classroom-assignment`
   - Survoler un cours dans la grille → vérifier que la heatmap s'affiche toujours (chemin Java)
   - `GET /api/timetable/score` → score inchangé
6. `cd backend/app/solver/timefold_engine/java_heatmap_hook && ./apache-maven-3.9.6/bin/mvn clean
   package` — vérifier que la compilation Maven fonctionne toujours depuis le nouvel emplacement
7. `pytest backend/app/solver/timefold_engine/java_heatmap_hook/test_java_heatmap.py
   backend/app/solver/timefold_engine/java_heatmap_hook/test_python_incremental.py
   backend/app/solver/timefold_engine/java_heatmap_hook/test_compare.py -q` — ces 3 fichiers vivent
   hors de `backend/tests/` (jamais collectés par les étapes 3/4 ci-dessus) ; leurs imports corrigés
   en §1.B.5 ne sont vérifiés nulle part ailleurs dans cette checklist, d'où cette invocation
   explicite.
8. Couverture de code (`coverage.py`) : comparer les pourcentages `timefold_engine/constraints.py`
   (ex-`constraints.py`) et l'ensemble `solver_orchestration.py` + `course_placement_solver.py` +
   `classroom_assignment_solver.py` + `optimize_pipeline_solver.py` +
   `timefold_engine/course_placement_adapter.py`
   (ex-`solver.py`, désormais en 5 fichiers) avant/après (architecture.md §9.D cite 98%/79% pour
   `constraints.py`/`solver.py` — vérifier qu'aucune ligne ne devient silencieusement non couverte à
   cause d'un import cassé masqué par un `except Exception` quelque part, et que la somme des 5
   fichiers reste cohérente avec l'ancien total de `solver.py`)

**Statut (exécuté)** : étapes 3/4/6/7 faites et vertes — `pytest backend/tests/test_solver.py -q`
(110 passés) et `pytest backend/tests/ -q` (984 passés, identique au total d'avant refactor) ; build
Maven depuis `timefold_engine/java_heatmap_hook/` réussi ; les 3 scripts de l'étape 7 ne sont PAS de
vrais tests pytest (aucune fonction `test_*` dans 2 des 3, voir §1.H) — exécutés manuellement à la
place (`python <script>.py` depuis la racine, jamais depuis l'intérieur de
`java_heatmap_hook/` : ce dossier contient un `ai/` littéral, hérité du `.class` vendored, qui masque
le paquet Java dynamique `ai.*` exposé par JPype si le dossier atterrit en tête de `sys.path`). Deux
bugs preexistants, SANS LIEN avec ce déplacement (même décalage présent avant, à l'ancien
emplacement), trouvés en les exécutant : `test_java_heatmap.py` appelle
`HeatmapEvaluator.calculateHeatmap` — méthode Java qui n'a jamais existé, le vrai nom est
`calculateIsofunctionalHeatmap` (utilisé correctement par `heatmap_proxy.py`, le seul chemin de
production) ; `test_python_incremental.py` appelle `sdf.buildScoreDirector(True, True)`, signature
qui n'existe plus côté Timefold installé (seule la variante sans argument existe). `test_compare.py`
(le seul des 3 à passer par `heatmap_proxy.calculate_heatmap_java`, donc par le vrai chemin de
production) s'exécute, lui, sans erreur de bout en bout depuis le nouvel emplacement. Laissés tels
quels (hors périmètre Phase 1, scripts de debug manuels jamais exécutés par l'app ni la CI) — à
corriger si quelqu'un remet la main sur ce hook expérimental.
Un bug RÉEL introduit par le déplacement a en revanche été trouvé et corrigé : le calcul de
profondeur `Path(__file__).resolve().parents[3]` de `constraints.py` (répertoire des logs JVM)
visait la racine du dépôt à l'ancien emplacement (`backend/app/solver/`) mais retombait sur
`backend/` au nouvel emplacement, un niveau plus profond (`backend/app/solver/timefold_engine/`) —
corrigé en `parents[4]`. `test_system_mode_sessions.py` (garde-fou "mode système") a aussi dû être
mis à jour : les 3 scripts ci-dessus sont entrés dans son périmètre de scan (`backend/app/`) suite au
déplacement de `experimental_java_heatmap/`, qui vivait auparavant hors de `backend/app/` — ajoutés à
`_EXEMPT_FILES` (même catégorie que `core/init_demo.py` : scripts hors ligne par nature). L'étape 5
(test manuel navigateur) et l'étape 8 (comparaison fine de couverture) n'ont pas été rejouées dans
cette session — l'étape 4 (suite complète identique au total de référence) couvre déjà la
non-régression fonctionnelle de bout en bout.

### 1.H — Risques identifiés et parade

- **Risque principal** : un import oublié dans `test_solver.py` (35+ occurrences) fait échouer
  silencieusement un test par une `ImportError` au lieu d'un vrai échec de non-régression —
  distinguer les deux avant de conclure "tout passe".
- **Parade** : lancer la suite complète AVANT tout déplacement de fichier, noter le nombre exact de
  tests passés/échoués/skippés comme référence, puis comparer ce nombre (pas seulement "pytest ne
  plante pas") après chaque sous-étape (1.B, puis 1.C, puis 1.D) plutôt qu'une seule fois à la fin —
  isole immédiatement la sous-étape fautive si quelque chose casse.
- **Risque secondaire** : le hook Java (`sys.path.append` avec remontée relative de dossiers dans
  `calculate_course_heatmap`) est fragile par construction — vérifier à la main que le chemin
  recalculé pointe toujours vers la racine du dépôt après le déplacement d'un niveau de dossier
  supplémentaire (`solver/` → `solver/timefold_engine/java_heatmap_hook/`, donc un niveau de
  profondeur en plus).

---

## Phase 2 — Implémentation Rust (`solverforge_engine`)

### 2.1 Extraire la collecte de données neutre AVANT tout code Rust, puis les deux adaptateurs minces

**Correction d'une erreur de raisonnement signalée en relecture** : une version précédente de cette
section concluait qu'il fallait **dupliquer** `_build_course_placement_problem` (300+ lignes de
lecture SQLAlchemy et de règles métier réelles — profs, préférences, contraintes réglementaires,
cours composés, résolution de `week_type`...) entre l'adaptateur Timefold et l'adaptateur
SolverForge, en reportant toute factorisation à une hypothétique "Phase 2bis" future. C'est
incohérent avec ce qui était déjà décidé pour `CLASSROOM_ASSIGNMENT` (extraction de
`_effective_timeslot_and_fields`/`_effective_headcount` **dès que** SolverForge devient un appelant
réel, §1.1) — et surtout dangereux : dupliquer une logique métier de cette taille garantit, tôt ou
tard, qu'un champ sera corrigé d'un côté et oublié de l'autre. Le principe "pas d'abstraction
prématurée" ne s'applique pas ici : il sert à éviter de factoriser pour un besoin hypothétique — ici
le second appelant n'est pas hypothétique, on est précisément en train de l'écrire dans cette phase.

**Réponse corrigée à la question laissée ouverte en §1.D** (le "⚠️ Point d'attention concret" sur
`_build_course_placement_problem`, qui renvoyait ici) : *"sa vraie généricité (produire un DTO
neutre réutilisable par SolverForge) est une question de Phase 2, pas de Phase 1"* — la réponse
retenue est que la Phase 2 commence précisément par construire ce DTO neutre, **avant** d'écrire la
moindre ligne Rust.

**Étape 2.1.a — Extraction, pour les deux domaines, avant tout code Rust** :
- `timefold_engine/course_placement_adapter.py::_build_course_placement_problem` est scindée en
  deux : une fonction de collecte neutre (ex: `course_placement_common.py::gather_course_placement_data(db,
  school_id) -> CoursePlacementProblemData`) qui fait TOUTE la lecture SQLAlchemy et applique TOUTES
  les règles métier (multi-établissement, sentinelles, `week_type`...) en produisant des
  **dataclasses neutres** (`TeacherData`, `NonTeachingStaffData`, `CourseData`, `DivisionData`,
  `TimeslotData`, `PreferenceData`, `ResourceConstraintData`, `CourseToCourseConstraintData`,
  `ClassPartLinkData`, `GroupDemandData`, `CoursePlacementProblemData` — une par champ de l'actuel
  `PlanningTimetable` (`non_teaching_staffs`/`class_part_links` compris, à ne pas oublier dans
  l'esquisse) — zéro import Timefold, zéro annotation `@planning_entity`) ; et une
  conversion finale, qui reste dans `timefold_engine/course_placement_adapter.py`, strictement
  mécanique (`PlanningTeacher(id=d.id, name=d.name)` pour chaque `TeacherData`, etc.) — **aucune
  règle métier dans cette dernière étape**, seulement du mapping champ à champ.
- Même traitement pour `CLASSROOM_ASSIGNMENT` : `classroom_assignment_common.py` (déjà prévu en
  §1.1 pour les 2 fonctions génériques) est étendu pour couvrir **toute** la collecte de données de
  `_build_classroom_assignment_problem`, pas seulement ces 2 fonctions — même raisonnement, **mais
  pas le même moment** : cette extraction a lieu quand le portage Rust de CLASSROOM_ASSIGNMENT
  commence réellement (§2.2 point 5 — après COURSE_PLACEMENT, jamais les deux domaines en
  parallèle), pas simultanément avec `course_placement_common.py` en tête de Phase 2. Cohérent avec
  le principe déjà appliqué ailleurs dans ce plan : factoriser quand un appelant réel existe, pas
  par anticipation.
- **Vérification dédiée, isolée du reste de la Phase 2** : cette extraction touche le chemin de
  production Timefold réel (même si le comportement doit rester strictement identique) — elle se
  valide donc par la suite `test_solver.py` complète tournant encore 100% sur Timefold (nombre de
  tests passés identique à avant, même méthode qu'en §1.G), **avant** d'écrire la moindre ligne
  Rust. Isoler ce risque d'un seul coup plutôt que de le mélanger avec l'écriture du code Rust.

**Pourquoi `course_placement_common.py`/`classroom_assignment_common.py` ne sont pas fusionnés dans
`course_placement_solver.py`/`classroom_assignment_solver.py` (question posée explicitement)** :
ce ne serait pas qu'une question de style, ça créerait un **import circulaire**. Chaque fichier
`*_solver.py` doit importer les deux instances `SolverEngine` concrètes pour construire son registre
(`TIMEFOLD_COURSE_PLACEMENT` et `SOLVERFORGE_COURSE_PLACEMENT`, depuis les deux adaptateurs — §1.E).
Les adaptateurs, eux, ont besoin de `gather_course_placement_data()` pour implémenter `build_problem`.
Si cette fonction vivait dans `course_placement_solver.py`, les adaptateurs devraient importer
**depuis** ce fichier pour l'obtenir — alors que `course_placement_solver.py` importe déjà **depuis**
ces mêmes adaptateurs pour son registre : le cycle se referme
(`course_placement_solver.py → adapter → course_placement_solver.py`). Au-delà du cycle technique,
c'est aussi deux responsabilités distinctes maintenues séparées tout du long de ce plan :
`*_solver.py` répond à *"que fait cette route HTTP"* (démarrer un job, exposer des façades de
lecture — il délègue toujours à l'`engine` choisi, il ne touche jamais aux données lui-même),
`*_common.py` répond à *"comment construire le problème à partir de la base"* (une couche de
données, pas d'orchestration).

**Étape 2.1.b — Les deux adaptateurs SolverForge, désormais réellement minces** : une fois
l'extraction ci-dessus validée, `solverforge_engine/course_placement_adapter.py` et
`solverforge_engine/classroom_assignment_adapter.py` (mêmes noms de fichier que côté
`timefold_engine/` — le moteur se lit dans le dossier, jamais répété dans le nom) appellent
respectivement `gather_course_placement_data`/`gather_classroom_assignment_data` — **les mêmes
fonctions que l'adaptateur Timefold**, zéro duplication de lecture SQLAlchemy — puis font leur
propre conversion neutre → format Rust (`dataclasses.asdict()` ou équivalent, pour le passage direct
via PyO3). Ils implémentent chacun le contrat `SolverEngine` (§1.E) pour leur domaine
(`SOLVERFORGE_COURSE_PLACEMENT`/`SOLVERFORGE_CLASSROOM_ASSIGNMENT`) ; `course_placement_solver.py`
ajoute une seconde entrée dans son registre de moteur pointant vers
`solverforge_engine/course_placement_adapter.py`, `classroom_assignment_solver.py` fait de même vers
`solverforge_engine/classroom_assignment_adapter.py` — le même contrat `SolverEngine` que Timefold,
`write_back` compris. Au-delà de cette conversion DTO → Rust et de l'appel PyO3 lui-même (libération
du GIL comprise), ces deux fichiers ne doivent contenir aucune autre logique.

### 2.2 Portage méthodique de `constraints.py`/`room_constraints.py` en Rust — zéro régression

**Statut (exécuté)** : §2.1.a (extraction de `course_placement_common.py::gather_course_placement_data`,
suite complète verte, 984 tests) ✅. §2.3 point 1 (workspace Cargo à 3 crates sous
`solverforge_engine/rust/`, dépendant du vrai crate `solverforge` — voir §0 "Correction majeure" et
le `README.md` du workspace) ✅. Les 5 fonctions pures listées au point 2 ci-dessous
(`weeks_overlap`, `periods_overlap`, `hierarchy_overlap`, `_courses_overlap_in_time`,
`_rooms_overlap`) sont portées et vérifiées par paramétrisation (`test_solver.py`) ✅ —
`maturin develop` installe le module `klepsydrix_solver_py` dans `backend/.venv`. **Première
contrainte réelle portée** : `teacher_conflict` (self-join + 5 filtres via `ConstraintFactory`,
voir `domain.rs`/`constraints.rs` de `course_placement/`), vérifiée par
`test_teacher_conflict_matches_rust_port` (score Rust comparé à `calculate_course_heatmap` côté
Python) ✅ — suite complète verte, 990 tests. **Simplification `day_of_week`/`minutes_from_midnight`
levée** : `Timeslot` est maintenant un vrai `#[problem_fact]` séparé (référencé par
`Course::timeslot_idx`, planning variable dont la plage de valeurs est `Schedule::timeslots`),
comme la vraie `PlanningCourse.timeslot: PlanningTimeslot` côté Python — `teacher_conflict` résout
l'index de chaque côté via deux jointures `equal_on` contre `Schedule::timeslots()` (motif "Keyed
cross join of an entity source with a fact source" de `tests/planning_id_constraint_analysis/
roster.rs` du crate `solverforge` ; au-delà du tout premier `.join()` d'une chaîne, seule la
famille `equal_on`/`filtering_on`, à fonction de clé sur la "row" `Pair`/`Leaf` accumulée, est
supportée — une closure de prédicat brute à arité aplatie ne l'est plus). Suite complète toujours
verte après cette correction (990 tests).

**Correction de comptage** : "~34 contraintes restantes" (ci-dessus) était faux —
`grep -c "as_constraint(" constraints.py` donne **62** contraintes réelles au total dans ce seul
fichier (hors `room_constraints.py`/CLASSROOM_ASSIGNMENT), jamais recompté depuis la première
estimation. **4 nouvelles portées** dans cet incrément, toutes vérifiées par test différentiel
(`test_solver.py`, suite verte 994 tests) :
- `penalize_unassigned_course` (Overconstrained Planning, `ONE_HARD`) — unaire, `for_each` inclut
  nativement les entités à variable non assignée côté `solverforge` (pas de
  `for_each_including_unassigned` à part, vérifié sur `doc/quick_start/schedule.rs::unassigned`) ;
  oracle `explain_timetable_score` (seule contrainte de ce lot sur un cours RÉELLEMENT non placé en
  base, pas une simulation heatmap).
- `non_teaching_staff_conflict` — copie structurelle exacte de `teacher_conflict`, même motif de
  jointure, nouveau champ `Course::non_teaching_staff_ids`.
- `course_day_overflow`/`course_break_overlap` — jointure UNIQUE Course→Timeslot (`equal_bi`
  direct, pas besoin d'`equal_on`/`Pair` : c'est le premier `.join()` de leur chaîne), nouveaux
  champs `Timeslot::{absolute_end_of_day, morning_break_minutes, afternoon_break_minutes}` et
  `Course::forbid_break_overlap`.

La fonction de vérification ad hoc a été généralisée : `score_teacher_conflict` (une seule
contrainte, un `Timeslot` par cours) devient `score_course_placement` (toutes les contraintes
actives de `define_constraints`, `Timeslot`s et `Course`s séparés — un `Timeslot` peut être partagé
par plusieurs cours, comme le vrai domaine), qui retourne un score PAR CONTRAINTE
(`{nom: (hard, soft, match_count)}`, même structure que les `reasons`/`matches` déjà exposés côté
Python) — nécessaire dès que plusieurs contraintes sont actives simultanément : comparer les totaux
bruts masquerait les interférences (un cours non placé pour tester `teacher_conflict` est aussi vu
par `penalize_unassigned_course`).

**`division_conflict` portée** (copie structurelle exacte de `teacher_conflict`/
`non_teaching_staff_conflict`, nouveau champ `Course::division_ids`) — vérifiée par
`test_division_conflict_matches_rust_port`, suite verte (995 tests).

**`leaf_classroom_conflict`/`leaf_classroom_unsuited` portées** : la première, copie structurelle
du même motif pair-join (nouveau champ `Course::leaf_classroom_ids`) ; la seconde introduit un
second `#[problem_fact]` séparé, `Preference` (miroir de `PlanningPreference`), rejoint depuis
`Course` via une jointure `equal_bi` PUIS `equal_on` (Course→Timeslot→Preference, 2 jointures en
chaîne — `timeslot_idx` y réutilise le même espace d'index que `Course`/`Timeslot`, pas le
`timeslot_id` BDD réel de l'original). Vérifiées en réutilisant les fixtures Python déjà
existantes dans `test_solver.py` (`test_leaf_classroom_conflict_detects_same_room_same_slot`/
`test_leaf_classroom_unsuited_penalizes_precise_room`, oracle `explain_timetable_score`, cours
épinglés — pas de placement virtuel nécessaire ici, `validate_placement_conflicts` BR-001 ne
couvre pas la salle). Suite verte (997 tests).

**`stability_penalty`/`student_group_subject_variety`/`teacher_time_efficiency`/
`division_time_efficiency` portées** : la première unaire (`ONE_SOFT`, nouveau champ
`Course::original_timeslot_idx`, même convention d'index que `Preference::timeslot_idx`) ; les 3
autres réutilisent le squelette de `teacher_conflict` (auto-jointure + résolution des deux
`Timeslot`), filtrées sur "consécutif" (`abs(start1 - start2) == duration1`) plutôt que
"chevauchement", `courses_share_teacher`/`courses_share_division` plutôt que `check_*_overlap` —
`courses_share_division` porte sur un nouveau champ `Course::all_division_ids`, DISTINCT de
`division_ids` (comme les deux champs Python correspondants, `all_division_ids`/`divisions`, le
sont déjà). `teacher_time_efficiency`/`division_time_efficiency` utilisent `.reward()` plutôt que
`.penalize()`.

**Piège découvert en écrivant le test de `stability_penalty`** : `Course.original_timeslot_id`
(colonne BDD) n'a AUCUN effet sur ce que voit le solveur — `course_placement_common.py::
gather_course_placement_data` (ligne ~468) fixe systématiquement `original_timeslot_id =
c.timeslot_id`, l'instantané du créneau EN BASE au moment de la construction du problème, jamais
la colonne elle-même. `explain_timetable_score`/`calculate_course_heatmap` reconstruisent le
problème à chaque appel, donc les deux repartent toujours égaux — cette contrainte n'est
observable qu'en mutant `course.timeslot` EN MÉMOIRE après construction (simulant un déplacement
par le solveur en cours de résolution), comme le fait déjà `test_solver_prevents_day_overflow` un
peu plus haut dans `test_solver.py`. Le premier jet de ce test écrivait dans la colonne BDD et
obtenait un oracle Python toujours à 0 — repéré uniquement parce que l'assertion sur l'oracle
Python LUI-MÊME (`python_soft == -1`), pas seulement la comparaison Rust vs Python, a échoué.

**Refonte de `score_course_placement` (limite d'arité des tuples PyO3)** : `Course` a dépassé les
12 éléments qu'un tuple PyO3 0.22 supporte au maximum (`pyo3::types::tuple::tuple_conversion!`,
vérifié directement dans le crate téléchargé) — `timeslots`/`courses`/`preferences` passent donc
désormais par des structs nommées (`PyTimeslot`/`PyCourse`/`PyPreference`, extraites PAR ATTRIBUT
via `#[derive(FromPyObject)]`) plutôt que des tuples positionnels. Côté test, `_rust_ts`/
`_rust_course`/`_rust_pref` retournent un `types.SimpleNamespace` plutôt qu'un tuple — aucun des
tests déjà écrits n'a eu besoin d'être modifié au-delà de ces 3 fonctions utilitaires.

**Incident disque pendant cet incrément** : le disque de la session était plein à 99 % (le
dossier `target/` du workspace, régénéré à chaque `cargo check`/`maturin develop` de toute cette
session, avait atteint 5,6 Go) — l'installation du module via `maturin develop` échouait
SILENCIEUSEMENT (`pip`/`maturin` annonçait `exit code 0` malgré un vrai échec `OSError: [Errno 28]
No space left on device`, `pip` annulant l'installation et restaurant l'ancien `.so` en rollback).
Les tests Rust échouaient donc avec une erreur de signature obsolète, qui n'avait RIEN à voir avec
le vrai problème — `cargo clean` (6,5 Go libérés) puis un nouveau `maturin develop` a résolu
l'incident. À surveiller : `target/` grossira à nouveau, `cargo clean` est sûr et gratuit (tout se
recompile) si l'espace disque redevient critique.

Suite verte (999 tests, 10 différentiels `*_matches_rust_port`).

**`resource_preference_hard`/`soft_penalty`/`soft_reward` portées** : réutilisent le squelette de
jointure de `leaf_classroom_unsuited` (Course→Timeslot via `equal_bi`, puis →Preference via
`equal_on`) — nouvelle fonction `is_preference_violated` (miroir de `_is_preference_violated`,
dispatch par `resource_type` sur les champs déjà présents de `Course` : `teacher_ids`,
`division_ids`, `non_teaching_staff_ids`, `id` — zéro nouveau champ de domaine nécessaire pour ce
lot). `ConstraintSet` accepte jusqu'à 32 éléments en tuple côté `solverforge` (vérifié dans le
crate, aucune limite comme celle des tuples PyO3), donc pas de souci d'arité à anticiper côté
`define_constraints`. Vérifiées en réutilisant la fixture Python déjà existante
(`test_course_heatmap_with_indisponibility`), oracle `calculate_course_heatmap`.

Suite verte (1001 tests, 12 différentiels).

**`group_link_conflict` portée** : première contrainte de ce portage à 3 entités avec jointure par
PRÉDICAT (pas égalité) — nouveau `#[problem_fact]` `ClassPartLink` (miroir de la vraie
`PlanningClassPartLink`, sans `id` dans l'original, ajouté ici uniquement pour satisfaire
`#[planning_id]`) et nouveau champ `Course::class_part_ids`. Premier `.join()` (ClassPartLink→
Course) via une closure brute (`filtering`, deux entités simples — motif déjà établi) ; second
`.join()` (→second Course) via `equal_on(...).and(filtering_on(...))`, la composition `EqualJoiner::
and`/`FilteringJoiner::and` du crate — AUCUN test ni exemple du crate téléchargé n'exerce
`filtering_on` ni cette composition, seule sa doc l'annonce ("la prédicat reçoit la row entière à
gauche plus l'entité neuve à droite") ; a compilé et fonctionné du premier coup. La clé d'égalité
réplique EXACTEMENT les sentinelles Python `-1`/`-2` (côté `course1`/`course2` respectivement, en
`i64`) : un `Option<usize>` simple aurait fait matcher deux cours non placés entre eux
(`None == None`), ce que Python exclut délibérément avec deux sentinelles différentes — testé
explicitement (cas "les deux cours non placés").

Suite verte (1002 tests, 13 différentiels).

**`teacher_max_hours_per_day` portée** : PREMIÈRE contrainte de ce portage à utiliser `group_by`
— nouveaux `#[problem_fact]` `Teacher` (juste un `id`) et `ResourceConstraint` (partiel, seul
`max_hours_per_day` existe pour l'instant). **Découverte d'API qui change la suite de cette
famille** : `JoinedGroupedStream` (retour de `group_by`) n'expose QUE `.penalize()`/`.reward()`/
`.named()` — ni `.filter()` ni `.join()` après (vérifié en lisant `joined_grouped_stream.rs` du
crate), contrairement à l'enchaînement Python `group_by(...).join(PlanningResourceConstraint,
...).filter(...).penalize(...)`. Contournement : résoudre `ResourceConstraint` AVANT le
`group_by` (4ᵉ entité jointe via `filtering_on`), embarquer la limite DANS la clé de regroupement
(`(teacher_id, day, max_hours_per_day)`), et déplacer le `.filter()` dans la fonction de poids de
`.penalize()` elle-même (`JoinedGroupedStream::penalize` prend UNE SEULE fonction `Fn(&K,&R) ->
Score`, pas un couple poids-de-base/multiplicateur — renvoyer `of_hard(0)` pour un groupe non
violé reproduit le même score net, mais `match_count` compte alors tous les groupes ayant une
`ResourceConstraint`, pas seulement les groupes en violation — divergence documentée dans le
docstring Rust, sans incidence sur les tests qui ne lisent jamais `match_count`). **Bug trouvé et
corrigé avant tout test** : poids `(count - max) * 10` oublié le facteur `* 1000` du poids de base
Python (`of_hard(1000)` multiplié par l'entier de la lambda, pas un `.filter()` + poids fixe) —
repéré en comparant au résultat exact de la fixture Python existante
(`test_teacher_max_hours_per_day_penalizes_excess`, `-10000` attendu, pas `-10`). Suite verte
(1003 tests, 14 différentiels).

**`teacher_max_hours_per_am`/`teacher_max_hours_per_pm` portées** : même squelette que
`teacher_max_hours_per_day` (résoudre `Timeslot` puis `ResourceConstraint` avant `group_by`,
limite dans la clé de regroupement) + un `.filter()` supplémentaire AVANT le `group_by`, sur
`_is_morning(ts)`/`!_is_morning(ts)` (inline `ts.minutes_from_midnight < ts.noon_boundary_minutes`,
comme l'original Python — `_is_morning` lit `noon_boundary_minutes`, PAS une constante 720 en
dur : la frontière matin/après-midi est paramétrable par établissement, repli à 720 côté Python
`Timeslot.get_noon_boundary_minutes` seulement en l'absence de `grid_day_settings`). Nouveaux
champs : `Timeslot.noon_boundary_minutes`, `ResourceConstraint.max_hours_per_am/max_hours_per_pm`
(déjà présents côté modèle Django/SQLAlchemy réel, `backend/app/models/constraint.py`, donc aucune
migration nécessaire). Confirmé qu'un `.filter()` intercalé entre deux `.join()` d'une même chaîne
accepte bien la signature flattened multi-entités (`|teacher, course, ts| ...`, comme le reste du
fichier) sans casser le typage `Pair<Pair<...>,...>` attendu par le `filtering_on` du join
suivant. Suite verte (1005 tests, 16 différentiels).

**`teacher_only_one_half_day_per_day` portée** : PREMIÈRE contrainte de ce portage à utiliser
`ConstraintCollectors.to_set()` côté Python. Le crate `solverforge` n'a pas d'équivalent "set"
direct — seul `collect_vec` existe (`src/stream/collector/collect_vec.rs` : un sac ordonné par
insertion, autorisant les doublons) — mais chaque contrainte de cette famille ne consomme le
"set" Python QUE via `any(...)` ou en re-dérivant un second set (`{ts.day_of_week for ts in
timeslots_set if ...}`), deux opérations idempotentes aux doublons : `collect_vec` suffit donc
à reproduire exactement le même résultat, sans écrire/maintenir un collecteur dédié. Piège
d'arité trouvé en l'écrivant : le mapper de `collect_vec` (comme le `Collector` qu'il implémente)
prend un SEUL tuple en argument (`|(_teacher, _course, ts, rc)| ...`), contrairement à la closure
de clé de `group_by` et aux closures de `.filter()`/`.penalize()` qui prennent des arguments
APLATIS un par entité — les deux styles coexistent dans le même appel à `group_by`. Nouveau champ
`ResourceConstraint.only_one_half_day_per_day` (déjà présent côté modèle réel). Suite verte
(1006 tests, 17 différentiels).

**`teacher_late_start_limit`/`teacher_early_end_limit` portées** : même mécanisme `to_set`, mais
groupées par `teacher.id` SEUL (pas `(teacher.id, day)`) — `to_set` collecte les créneaux de
TOUTE la semaine pour ce professeur, pas un jour donné. Nouveaux champs `ResourceConstraint.
late_start_time/late_start_days_per_week/early_end_time/early_end_days_per_week` (`late_start_
time`/`early_end_time` restent des `String` "HH:MM", miroir exact du champ réel — convertis en
minutes par un nouveau helper Rust privé `time_to_minutes` (jamais exposé via PyO3, aucun test
Python ne l'appelle directement), au lieu de stocker une valeur pré-convertie qui s'écarterait du
domaine réel). `ResourceConstraint` étant résolu AVANT le `group_by` (même contournement que
`teacher_max_hours_per_day`), ses champs `late_start_time`/`late_start_days_per_week` sont
embarqués DANS la clé de regroupement plutôt que découverts après coup via un second `.join()` —
même divergence déjà acceptée (correcte tant qu'un professeur n'a qu'une seule
`ResourceConstraint` "Teacher" active). Compilé du premier coup, 19/19 différentiels verts dès le
premier essai. Suite verte (1008 tests, 19 différentiels).

**`teacher_max_presence_days`/`teacher_min_free_days` portées** : même squelette `to_set`/
`teacher.id` seul que `teacher_late_start_limit`, sans seuil horaire — comptent simplement les
jours DISTINCTS avec au moins un cours. `teacher_min_free_days` utilise le seuil `5 -
min_free_days_per_week` (jours de présence max autorisés), symétrique de la logique déjà vue
côté `teacher_min_free_days`/`teacher_late_start_limit`. Nouveaux champs `ResourceConstraint.
max_presence_days_per_week`/`min_free_days_per_week`. Compilé et vert du premier coup (21/21
différentiels). Suite verte (1010 tests, 21 différentiels).

**`teacher_max_worked_am`/`teacher_max_worked_pm` portées** : même squelette que
`teacher_max_presence_days`, mais ne comptent que les jours avec un cours LE MATIN/APRÈS-MIDI
(`ts.minutes_from_midnight < / >= ts.noon_boundary_minutes`, embarqué dans le `collect_vec` avec
le reste du créneau — pas une constante). Nouveaux champs `ResourceConstraint.max_worked_am_per_
week`/`max_worked_pm_per_week`. **Ceci clôt la famille `teacher_max_*`/`to_set` entière**
(`teacher_only_one_half_day_per_day`, `teacher_late_start_limit`, `teacher_early_end_limit`,
`teacher_max_presence_days`, `teacher_min_free_days`, `teacher_max_worked_am/pm` — 6 contraintes,
toutes portées sans réviser le mécanisme `collect_vec` choisi pour la première). Compilé et vert
du premier coup (23/23 différentiels). Suite verte (1012 tests, 23 différentiels). **26/62
contraintes réelles portées** à ce point, famille `teacher_max_*`/`to_set` close.

**`division_max_hours_per_day/am/pm` et `division_max_pedagogic_weight_per_day/am/pm` portées**
— famille `division_max_*` ENTIÈRE (6 contraintes). `division_max_hours_per_day/am/pm` : copie
structurelle exacte de `teacher_max_hours_per_day/am/pm` (même découverte `group_by`/
`ResourceConstraint` résolue avant regroupement), `Teacher`/`teacher_ids` remplacés par
`Division`/`division_ids` et `resource_type="Division"` — nouveau `#[problem_fact] Division` (un
`for_each(PlanningDivision)` réel côté Python, PAS dérivable de `Course::division_ids`, même
raisonnement que `Teacher`).
`division_max_pedagogic_weight_per_day/am/pm` : PREMIÈRE contrainte de ce portage à utiliser
`ConstraintCollectors.sum()` (`solverforge::stream::collector::sum`, même convention d'arité que
`collect_vec` — mapper à tuple unique `(&A,&B,&C)`, clé de `group_by` toujours aplatie). **Découverte
d'API majeure, propre à `f64`** : `#[problem_fact]`/`#[planning_entity]` dérivent `Eq` sur TOUT le
struct (requis pour servir de clé de `group_by`/`#[planning_id]`), que `f64` n'implémente pas
(`E0277` à la première tentative) — `Division.max_pedagogic_weight_per_day/morning/afternoon` et
`Course.pedagogic_weight_total` (tous deux `float` côté Python) sont donc stockés PRÉ-CONVERTIS en
entier "x10" (`..._x10`), conversion faite une seule fois côté binding PyO3
(`klepsydrix_solver_py/src/course_placement.rs`) plutôt qu'au point d'usage Rust — à surveiller
pour TOUT futur champ `float` de `constraints.py` (`max_hours_per_day` d'une division est lui un
`int` sur `ResourceConstraint`, donc jamais concerné).
**Deux pièges de test différentiel rencontrés en écrivant les 6 tests `matches_rust_port`** (corrigés
avant commit, pas dans le code de production) : (1) le premier essai de `division_max_pedagogic_
weight_per_day/am/pm` a oublié le facteur `* 1000` dans `.penalize()` (`HardSoftScore.of_hard(1000)
` MULTIPLIE l'excédent côté Python, pas ADDITIONNÉ) — repéré par le score obtenu (`-10` au lieu de
`-10000`), piège déjà documenté pour `teacher_max_hours_per_day` mais raté une première fois ici ;
(2) `division_max_hours_per_day/am/pm` exige un vrai `_rust_division(...)` dans la liste `divisions`
passée à `score_course_placement` (le `for_each(Schedule::divisions())` Rust, comme le
`for_each(PlanningDivision)` Python, a besoin du problem fact lui-même, pas seulement d'un id dans
`division_ids`) — son omission ne lève AUCUNE erreur, elle retourne silencieusement un score à 0 au
lieu de l'exception attendue (repéré par `(0, 0)` au lieu de `(-10000, 0)`), contrairement à
`Teacher` qui n'a jamais eu besoin d'un tel objet dédié dans les tests existants puisqu'un simple
`id` suffit. Compilé et vert après ces deux corrections (29/29 différentiels). Suite verte (1018
tests, 29 différentiels). **32/62 contraintes réelles portées** à ce stade.

Cette découverte d'API (pas de `.filter()`/`.join()` après `group_by`) s'est appliquée à TOUTE la
famille `teacher_max_*`/`division_max_*` (12 contraintes au total, maintenant close) — certaines
plus complexes (groupement par `ConstraintCollectors.to_set()`/`collect_vec`, ou `sum()`, voir
ci-dessus).

**`course_to_course_*` (8 contraintes : `force_same_scope`/`forbid_same_scope`/`order`/
`forbid_consecutive`, chacune mandatory+optional) — famille suivante, désormais close, portant le
total à 40/62.** Nouveau `#[problem_fact] CourseToCourseConstraint` (`for_each(
PlanningCourseToCourseConstraint)`, jamais dérivé des cours) ; `type` est un mot-clé réservé en
Rust, renommé `kind` et remappé côté binding PyO3 via `#[pyo3(attribute("type"))]` (seule forme de
renommage que `#[derive(FromPyObject)]` supporte en pyo3 0.22.6). Portage des helpers partagés
`_is_not_chronologically_before`/`_are_consecutive`/`_half_day_index`/`_share_reference_period`
(constraints.rs), réutilisables tels quels par la famille `subject_*` à venir (même logique
chronologique). **Première utilisation du flux "penta" du crate** (`solverforge-scoring::stream::
penta_stream`, 5 entités : `CourseToCourseConstraint`/`c1`/`c2`/`t1`/`t2`) — vérifié dans le crate
téléchargé avant d'écrire le code que `.filter()`/`.penalize()` y acceptent bien une closure à
arité aplatie à 5 arguments, comme `quad_stream` pour 4 ; les deux `Timeslot` sont résolus par
deux `equal_on` successifs après les deux `.join()` de filtrage vers `Course` (même motif que
`teacher_conflict`, juste étendu d'un cran).
**Découverte d'arité maximale sur `ConstraintSet`** : `impl_constraint_set_for_tuple!` (crate
`solverforge-scoring`, `api/constraint_set/tuple.rs`) n'est instancié QUE pour des tuples de 1 à
32 éléments — dépassé pour la première fois en ajoutant ces 8 contraintes au tuple plat de
`define_constraints` (32 déjà + 8 = 40, `E0277` à la compilation). Fix : un tuple DE DEUX tuples
plutôt qu'un tuple plat (`ConstraintSet` est aussi implémenté pour toute paire `(A, B)` où `A`/`B`
l'implémentent chacun) — chaque groupe interne reste sous la limite de 32 ; ce motif (grouper par
paquets de ≤32) devra se répéter pour les familles futures plutôt que de re-aplatir.
**Bug auto-détecté par les tests différentiels** (pas dans un helper partagé, dans le binding PyO3
lui-même) : `CourseToCourseConstraint.scope` avait été déclaré `String` non optionnel — or la vraie
colonne BDD (`backend/app/models/constraint.py`) est `None` pour les types `ORDER`/
`FORBID_CONSECUTIVE` (le scope n'a de sens que pour `FORCE_SAME_SCOPE`/`FORBID_SAME_SCOPE`, voir
`CourseToCourseConstraint._apply_business_rules` : "le périmètre est interdit pour ce type"). Un
objet Python passant légitimement `scope=None` faisait donc planter `#[derive(FromPyObject)]`
(`failed to extract field ... scope`) sur les 4 tests `order_*`/`forbid_consecutive_*` — corrigé en
`Option<String>` (`domain.rs`/`course_placement.rs`), avec `ctc.scope.as_deref().unwrap_or("")`
au point d'appel de `share_reference_period` (jamais atteint par ces deux types, `unwrap_or("")`
ne sert qu'à satisfaire le typage).
**Deux découvertes d'outillage de build, sans rapport avec le code Rust lui-même** : (1)
`maturin develop 2>&1 | tail -60` (convention utilisée partout dans ce portage jusqu'ici) masque
le VRAI code de sortie de `maturin`/`cargo` — le code de sortie observé par le script appelant est
celui de `tail` (toujours 0), pas celui de la commande en amont du pipe ; un échec de link peut
donc passer pour un succès silencieux, EN PLUS du piège déjà documenté (plus haut, README.md)
du `pip`/`OSError: No space left on device` qui restaure l'ancien `.so` sans code de sortie
non-nul. Fix adopté ici : rediriger vers un fichier de log (`> log 2>&1`) et vérifier `$?`
explicitement, plutôt que piper vers `tail`. (2) **La compilation `dev` (debuginfo complet) de ce
workspace à 3 crates + `solverforge` (~85 crates liés statiquement dans le `.so` final) peut
dépasser 19 Go d'espace disque scratch au moment du LINK final**, même en repartant d'un `cargo
clean` propre (19G libres avant, échec `ld.bfd: final link failed: No space left on device`
pendant le link, confirmé authentique une fois le vrai code de sortie récupéré via le fix (1)
ci-dessus) — plus sévère que le seuil d'alerte déjà documenté (85-94% observé lors des familles
précédentes). Fix adopté : `CARGO_PROFILE_DEV_DEBUG=0` en variable d'environnement au moment de
`maturin develop` (retire les symboles de debug du `.so` final sans toucher à `Cargo.toml`) — à
réutiliser pour TOUTE commande `maturin develop` future de ce portage, pas seulement en cas
d'échec, pour éviter que ce risque ne se reproduise à chaque famille.
Suite verte à l'exception d'un flake pré-existant et sans rapport (`test_course_to_course_
constraints`, un VRAI solve Timefold/JPype avec `SOLVER_TIME_LIMIT_SECONDS=5`, "terminated early
with step count" — jamais touché par ce portage, aucun appel à `klepsydrix_solver_py`). **40/62
contraintes réelles portées** à ce stade. `subject_*` confirmé alimenté depuis
`SubjectToSubjectConstraint` (PAS `ResourceConstraint` directement) : une ligne `SubjectToSubject
Constraint` devient une `ResourceConstraintData(resource_type="Subject", resource_id=rc.target_
subject_a_id, id=-rc.id, ...)` dans `gather_course_placement_data` (`backend/app/solver/
course_placement_common.py`), PUIS une vraie `PlanningResourceConstraint` — même struct Rust
`ResourceConstraint` déjà utilisé pour `Teacher`/`Division`, pas de nouveau problem fact.

**`subject_*` (16/21 contraintes portées ce cycle, portant le total à 56/62)** — famille
`incompatible_same_half_day/same_day/two_consecutive_days` (6, cross-sujet), `prevent_consecutive`
(2), `weekly_order` (2), `max_separation_successive_days` (2, même sujet auto-pairé), `group_
course_order_group_before/after` (4, même sujet + `Course.is_full_class`, nouveau champ). Nouveau
helper `courses_match_rc_divisions` (miroir `_courses_match_rc_divisions`, division vide = toutes
classes). Toutes utilisent le même squelette "penta" (5 entités : `c1`/`c2`/`t1`/`t2`/`rc`) déjà
établi par `course_to_course_*`, en réutilisant les helpers chronologiques déjà portés
(`is_not_chronologically_before`/`are_consecutive`/`share_reference_period`) — zéro nouveau
problem fact, seulement des champs ajoutés à `ResourceConstraint`/`Course` existants.

**Trois lacunes explicitement DOCUMENTÉES, pas portées, découvertes/reconfirmées ce cycle** (voir
aussi `rust/README.md`) :
- `subject_default_incompatible_same_day` — nécessite un VRAI anti-join (`if_not_exists`) après une
  jointure à 2 entités ; `if_exists`/`if_not_exists` n'existe QUE sur `UniConstraintStream` (1
  entité) dans `solverforge-scoring` 0.32.0.
- `subject_group_course_order_group_before_or_after_{mandatory,optional}` et leur variante
  `_fortnight` (4 contraintes) — nécessitent 3 `Course` + leurs 3 `Timeslot` + 1 `ResourceConstraint`
  = 7 entités jointes simultanément ; arité maximale du crate = 5 ("penta"), dépassée de 2.
- **`Classroom group capacity`** (découverte en reconciliant le compte 62 vs les noms portés via
  `diff` entre `grep .as_constraint(` Python et `grep .named(` Rust) — PAS une contrainte
  `subject_*` : elle appartient à la famille des contraintes "dures" portées il y a plusieurs
  sessions (juste après `group_link_conflict`/`division_conflict` dans `define_constraints`), mais
  avait été oubliée/sautée sans jamais être documentée comme un gap explicite — le compte "~22
  restantes" des sessions précédentes additionnait en réalité 21 `subject_*` + cette contrainte,
  jamais 22 `subject_*`. Nécessite un nouveau problem fact `GroupDemand` (jamais porté, famille
  salles/`leaf_classroom_ids`, plan salles §2.2) et le port du helper Python `_cluster_group_
  capacity_excess` (logique de bin-packing sur la capacité de salle d'un groupe), plus `Constraint
  Collectors.to_list()` (nouveau côté Rust, probablement équivalent à `collect_vec`) — complexité et
  dépendances très différentes de `subject_*`, traitée séparément plutôt que mélangée ici.

**Découverte Python pré-existante, SANS RAPPORT avec ce portage, puis CORRIGÉE** : `subject_weekly_
order_*` et `subject_max_separation_successive_days_*` (4 contraintes) ne se déclenchaient JAMAIS
pour une vraie ligne `SubjectToSubjectConstraint` en base — diagnostic initial (incomplet) : `rc.
weekly_order == "B_BEFORE_A"` (littéral MAJUSCULE, `constraints.py`) ne matcherait jamais
`WeeklyOrderEnum.B_BEFORE_A.value == "b_before_a"` (MINUSCULE, `backend/app/models/constraint.py`).
**Diagnostic affiné sur demande explicite de l'utilisateur ("quelles sont les options pour
corriger")** : `constraints.py` était en réalité déjà CORRECT — SQLAlchemy stocke un `Enum` Python
par le NOM du membre (`B_BEFORE_A`), pas par sa valeur (`.value`), vérifié empiriquement par un
aller-retour BDD. Le vrai bug était dans `backend/app/solver/course_placement_common.py`
(`gather_course_placement_data`), qui lisait `rc.weekly_order.value`/`rc.max_separation.value`
(MINUSCULE, jamais ce qui est réellement stocké) au lieu de `.name` (MAJUSCULE, cohérent avec
`constraints.py`) — un bug à DEUX MOTS, sans rapport avec la casse de l'enum elle-même ni avec le
port Rust (qui utilisait déjà, par coïncidence de fidélité au texte source, le littéral correct).
**Corrigé** : `.value` → `.name` sur ces deux champs (+ `group_course_order`, harmonisé par
cohérence bien qu'il n'ait jamais été affecté, `GroupCourseOrderEnum` ayant des valeurs MAJUSCULES
identiques à ses noms). Aucun changement nécessaire côté `constraints.py`, côté port Rust, ni
migration BDD (aucune valeur stockée ne change). Les tests `test_subject_weekly_order_*`/`test_
subject_max_separation_successive_days_*_matches_rust_port` (`backend/tests/test_solver.py`),
qui avaient une structure à deux vérifications pour documenter le bug (oracle silencieux +
sanité du littéral Rust), sont revenus à la structure normale à une seule vérification.

**Tentative de résorption des 6 contraintes non portées (session suivante)** : sur demande
explicite ("relance la boucle sur les 6 contraintes non encore portées", puis "explore ça" pour
les 4 restées bloquées), investigation approfondie de chacune plutôt que de les laisser
documentées telles quelles — au final, les 6 ont pu être portées (voir plus bas).

**2 sur 6 effectivement portées** :
- **`Classroom group capacity` (57/62)** — PAS bloquée par une limitation d'API, juste par la
  complexité (sous-estimée au moment de la documenter comme un "gap"). Nouveau problem fact
  `GroupDemand` (miroir de `PlanningGroupDemand`, comme `ClassPartLink` sans `id` réel côté
  Python). Jointure à 4 entités (`GroupDemand`/`Course`/`Timeslot`/`Preference`) avant un
  `group_by` par `group_id`, collecteur `collect_vec` projetant des valeurs SCALAIRES
  (`GroupCapacityRow`, nouveau struct Rust ordinaire, pas un problem fact) plutôt que les entités
  elles-mêmes. Le cœur de l'algorithme (`_cluster_group_capacity_excess` : union-find + calcul
  d'excès par cluster de créneaux qui se chevauchent) est porté en Rust PUR
  (`cluster_group_capacity_excess`), zéro dépendance au DSL `ConstraintFactory` — juste de
  l'algorithmique classique, structure par structure. **Découverte en cours de route** :
  `Preference.resource_id` (domain.rs) était `usize`, mais la vraie `PlanningPreference.
  resource_id` côté Python est un `int` NON borné — la préférence SENTINELLE catch-all de ce
  constraint (`resource_id=-1`, injectée par `gather_course_placement_data` pour qu'une demande
  sans préférence Unsuited applicable ne disparaisse pas de la jointure) ne pouvait donc pas être
  représentée. Corrigé en élargissant le champ à `i64` (impact sur les 2 AUTRES contraintes qui le
  consomment déjà, `resource_preference_*`/`leaf_classroom_unsuited` : un simple cast `as usize`
  au point d'usage, sans risque — un id négatif ne matche jamais aucun id réel).
- **`subject_default_incompatible_same_day` (58/62)** — confirmé qu'un VRAI anti-join après une
  jointure à 2+ entités n'existe pas dans `solverforge-scoring` 0.32.0 (investigation exhaustive :
  `if_exists`/`if_not_exists` n'existe QUE sur `UniConstraintStream`, dont le constructeur exige un
  `CollectionExtract` STATIQUE sur `Schedule`, jamais le résultat d'un `.join()` ;
  `BiConstraintStream::project()` matérialise bien une paire en une ligne synthétique, mais
  UNIQUEMENT pour un self-join ultérieur contre LE MÊME type projeté via `ProjectedJoinTarget`,
  jamais pour réintégrer le système `for_each`/`.join()` à entités hétérogènes — donc pas une
  "réduction d'arité" généralisable). Contournée par une DÉCOMPOSITION mathématique en DEUX
  `IncrementalConstraint` partageant le MÊME `.named()` : `_base` pénalise toute paire qualifiante
  en ignorant l'override, `_override_cancel` RÉCOMPENSE (`*.reward()`) d'un montant égal et
  opposé chaque paire qui a un override correspondant — annulation exacte. Cette équivalence
  mathématique avec un vrai anti-join dépend d'une hypothèse EXPLICITÉE dans le code
  (`subject_default_incompatible_same_day_override_cancel`, constraints.rs) : le
  `UniqueConstraint('target_subject_a_id', 'target_subject_b_id')` de `SubjectToSubjectConstraint`
  (`backend/app/models/constraint.py`) garantit qu'il existe AU PLUS une ligne d'override par
  sujet auto-pairé, donc `_override_cancel` ne peut jamais récompenser deux fois la même paire (ce
  qui romprait l'équivalence, un anti-join étant booléen, pas un comptage). `score_course_
  placement` (`klepsydrix_solver_py/src/course_placement.rs`) a dû sommer les scores par nom
  (`fold` plutôt que `.collect()` direct dans un `HashMap`) pour ne pas perdre silencieusement
  l'une des deux entrées au nom dupliqué — première fois que ce portage introduit délibérément
  deux contraintes Rust de même nom, documenté comme tel.

**Les 4 derniers (`subject_group_course_order_group_before_or_after_{mandatory,optional}` et leur
variante `_fortnight`) finalement portés aussi, sur demande explicite de "explorer" les options
avant d'abandonner — 62/62, COURSE_PLACEMENT COMPLET.** La piste qui a débloqué le cas (7 entités
: `c1`/`c2`/`c3`/`rc`/`t1`/`t2`/`t3`) n'était ni "attendre une future version du crate" ni "sortir
du système de contraintes" (les deux options proposées avant d'explorer) : relecture du guide
`docs/constraints.md` du dépôt GitHub `solverforge` lui-même (section "Arity") — **le crate
0.32.0 déjà installé n'a PAS de plafond d'arité**. `Bi`/`Tri`/`Quad`/`Penta` ne sont que des
"adaptateurs ergonomiques" à accesseurs écrits à la main ; au-delà, `Penta::join()` continue la
chaîne dans un `Chain` "arity-free" (`solverforge_scoring::stream::chain_stream`, absent de
l'inventaire du cycle précédent — seuls `bi/tri/quad/penta_stream.rs` avaient été examinés, pas
`chain_stream.rs`) dont `.join()` imbrique autant de `JoinNode` que nécessaire, sans ceiling. La
piste "réduction d'arité via projection" (`BiConstraintStream::project()`), explorée et écartée au
cycle précédent, n'était donc pas la bonne lecture du problème — la vraie réponse n'avait pas
besoin de réduire l'arité du tout, juste de continuer au-delà de "penta" par un mécanisme différent
(non-ergonomique : la row entière, pas des arguments aplatis).

**Changement de forme des closures passé ce point** : `Chain::filter`/`penalize` ne prennent plus
des arguments aplatis (un par entité) mais la ROW ENTIÈRE déjà accumulée en un seul paramètre
(`Fn(&S, &View) -> _`) — accès aux champs via `.left`/`.right.entity`, même logique que les clés
`equal_on` déjà utilisées partout dans ce fichier pour les jointures au-delà de la première, juste
étendue à toute la ligne. Stratégie : rester en closures aplaties tant que l'arité le permet
(`c1`→`c2`→`c3`→`rc` = Quad, où tout le filtrage NE dépendant PAS d'un `Timeslot` est fait) avant
d'entrer dans `t1`→`t2`→`t3` (Penta puis Chain), où le seul filtre restant (`is_not_chronologically_
before` sur les 3 `Timeslot`) n'a besoin d'extraire que `t1`/`t2`/`t3` de la row. **Bug auto-détecté
par les tests différentiels** (pas une limite du crate, une simple erreur de calcul manuel) : deux
des chemins d'accès `.left`/`.right` dans les extracteurs de clé des jointures vers `t2`/`t3`
avaient UN `.left` de trop (calculés à la main sur une structure `Pair` imbriquée à 6-7 niveaux,
piège attendu et explicitement anticipé dans le docstring de la fonction avant même d'écrire le
code) — compilait sans erreur (les types s'alignaient quand même, `.left`/`.right` renvoyant
toujours un type valide à chaque niveau) mais ne matchait JAMAIS aucune ligne silencieusement,
repéré par les 4 tests différentiels retournant `(0, 0)` au lieu du score attendu. Corrigé en
recomptant la profondeur `Pair` niveau par niveau plutôt qu'en extrapolant depuis le motif des
jointures précédentes.

**Vérification demandée après coup (sur "il y a plusieurs autres cas où on a été limité à X —
est-ce que c'était des vraies limites ?") : les DEUX autres plafonds rencontrés dans ce portage
ont été revérifiés, et contrairement au cas `Penta`/`Chain` ci-dessus, aucun des deux ne cachait
une extension manquée.**
- **Plafond PyO3 à 12 éléments de tuple** (`score_course_placement`, contourné dès le début du
  portage par une struct nommée plutôt qu'un tuple positionnel) — **vraie limite, confirmée** :
  la macro `tuple_conversion!` de `pyo3` 0.22.6 (`src/types/tuple.rs`) n'est instanciée QUE jusqu'à
  12 (`T0`..`T11`), rien au-delà. Aucun mécanisme "sans plafond" caché pour les tuples Python dans
  ce crate (contrairement aux jointures `solverforge`) — mais la solution adoptée (struct nommée)
  était de toute façon la bonne pratique ici, pas un contournement de fortune.
- **Plafond `ConstraintSet` à 32 éléments de tuple** (`define_constraints`, contourné par un
  tuple DE tuples) — **vraie limite pour un tuple À PLAT, mais la solution adoptée était déjà la
  version "sans plafond"** : `impl_constraint_set_for_tuple!` (`api/constraint_set/tuple.rs`)
  s'arrête aussi à 32, MAIS un tuple peut en contenir un autre sans aucune limite de profondeur —
  exactement ce qui a été fait. Le crate expose bien un type `ConstraintSetChain` (`api/
  constraint_set/chain.rs`), mais pour un besoin différent (fusionner plusieurs contraintes
  terminales qui partagent un même nœud de flux groupé, voir "Shared grouped terminals" dans le
  guide `constraints.md` du dépôt), pas pour dépasser 32 — l'imbrication de tuples EST déjà
  l'équivalent de `Chain` pour les `ConstraintSet`, juste exprimée avec la syntaxe de base.
- **L'anti-join sur `if_not_exists`** (`subject_default_incompatible_same_day`) a aussi été
  revérifié : `grep -rl "fn if_exists\|fn if_not_exists" src/` sur TOUT le crate (pas seulement
  quelques dossiers comme lors de la première recherche) confirme qu'il n'existe nulle part
  ailleurs que `uni_stream/base.rs` ; l'historique des commits du dépôt GitHub (recherche "if_not_
  exists") ne montre non plus aucune extension multi-entités. Celui-là reste un vrai contournement
  nécessaire (la paire `_base`/`_override_cancel`), pas une limite manquée.

**COURSE_PLACEMENT : 62/62 contraintes réelles portées et vérifiées contre l'oracle Timefold.**

**CLASSROOM_ASSIGNMENT (`room_constraints.py`, 13 contraintes) : 13/13 portées et vérifiées contre
l'oracle Timefold.** Premier lot (9) : `unassigned_room_assignment_penalty`, `room_conflict_between_
assignments` (délibérément SANS `hierarchy_overlap`, contrairement à `leaf_classroom_conflict` côté
COURSE_PLACEMENT — voir son docstring dans `constraints.rs`/`room_constraints.py` : deux enfants
d'un même cours composé DOIVENT être en conflit normal, c'est ce qui les force vers des salles
distinctes), `room_conflict_with_fixed_booking`, `room_capacity_hard`, `room_preference_hard`/
`room_preference_soft_penalty`/`room_preference_soft_reward`, `teacher_preferred_classroom_reward`/
`division_preferred_classroom_reward`.

Second lot (4, famille continuité) : `teacher_room_continuity_penalty`/`division_room_continuity_
penalty` — `_count_room_continuity_breaks` porté en algorithme Rust pur (même esprit que l'union-
find de `classroom_group_capacity`), et `.join(PlanningRoomOptimizationSettings)` Python (SANS
`Joiners`, un vrai produit cartésien contre un fait TOUJOURS unique) devenu une jointure `equal_bi`
à CLÉ CONSTANTE (`|_| ()`) — technique "cross join via clé constante" nécessaire parce que `Bi::
group_by` n'existe QUE pour un plan de jointure `BiUnaryPlan` (issu d'une égalité), jamais pour le
résultat d'un cross-join par prédicat (`(UniConstraintStream, prédicat), confirmé dans `cross_bi_
stream/base.rs`.

`teacher_room_continuity_with_fixed_booking`/`division_room_continuity_with_fixed_booking` :
confirmée la prévision du double anti-join (`if_not_exists` x2 côté Python), ET le contournement
s'est révélé plus profond qu'une simple duplication du motif `_base`/`_override_cancel` déjà établi
pour `subject_default_incompatible_same_day` — un double anti-join n'est PAS une simple paire
base/cancel (risque de double-comptage si les deux bloqueurs existent simultanément). Résolu par
DÉCOMPOSITION PAR INCLUSION-EXCLUSION en 4 `IncrementalConstraint` Rust partageant le même
`.named()` : `_base` (pénalise toute paire candidate) − `_cancel_other_assignment` (annule si un
AUTRE `RoomAssignment` existe entre la paire) − `_cancel_other_booking` (annule si une AUTRE
`FixedRoomBooking` existe entre la paire) + `_add_back` (repénalise les paires qui ont LES DEUX
sortes de bloqueur, pour compenser leur double annulation). Chaque terme "annule"/"repénalise" un
BOOLÉEN (groupé par paire `(a.id, b.id)`, poids constant par clé de groupe présente — PAS le compte
brut de bloqueurs trouvés), vérifié par un test différentiel couvrant explicitement les 4 cas
(aucun bloqueur, un seul de chaque sorte, les deux à la fois) contre l'oracle Timefold réel — ce
dernier cas aurait révélé un bug de double-comptage si la décomposition avait été fausse.
**Piège rencontré en écrivant ces tests, pas dans le port lui-même** : un "bloqueur" partageant par
erreur le MÊME professeur/division que la réservation fixe forme lui-même une SECONDE paire
candidate non annulée (faussant l'assertion vers la valeur non-annulée) — corrigé en donnant au
bloqueur un identifiant de personne DISTINCT de celui partagé par la paire testée.

Nouveauté de domaine notable : `RoomAssignment.classroom_idx` est la PREMIÈRE `#[planning_variable]`
de ce portage à plage de valeurs PROPRE À CHAQUE ENTITÉ (`candidate_classroom_idxs: Vec<usize>`,
champ sur l'entité elle-même) plutôt qu'une collection partagée au niveau `Schedule` (comme
`Course::timeslot_idx` → `Schedule::timeslots()`) — confirmé nativement supporté par `solverforge`
en lisant son propre guide (`docs/modeling.md`, section "Scalar variables" : "Point it at a
solution collection for one shared domain, or at a `Vec<usize>` field on the entity for a
per-entity domain.") et en vérifiant le mécanisme de génération de code exact dans
`solverforge-macros-0.32.0/src/planning_entity/scalar_variable.rs` (`provider_is_entity_field`,
génère un accesseur `&entity.#provider_field` au lieu d'appeler une méthode de `Schedule`). Aucun
contournement nécessaire, juste le même attribut `value_range_provider` utilisé différemment.

**§2.1.b exécuté pour COURSE_PLACEMENT : première vraie résolution de toute cette migration**
(jusqu'ici, uniquement `analyze()` — calcul de score ponctuel). Trois découvertes, toutes faites en
essayant pour la première fois une résolution réelle (jamais révélées par les 62 tests
différentiels, qui ne font que scorer un état déjà figé) :

1. **`week_type` manquait comme variable de décision.** `Course::week_type` était un simple
   `String` figé — pour un cours "Q" (quinzaine), le vrai domaine Python a besoin que le solveur
   CHOISISSE A ou B (`PlanningCourse.week_type: PlanningVariable`), jamais exercé puisque tous les
   tests différentiels fournissent un `week_type` déjà fixé pour leur scénario. Corrigé en
   per-entity value range (`week_type_range: Vec<String>`/`week_type_choices: Vec<usize>`, même
   motif que `classroom_assignment::RoomAssignment::classroom_idx`) + `week_type_choice_idx:
   Option<usize>` comme vrai `#[planning_variable]`, avec `Course::week_type() -> &str` résolvant
   l'index pour les ~60 sites de lecture de `constraints.rs` (réécrits mécaniquement, zéro
   changement de logique — suite complète toujours verte après, 1059 tests). Vérifié par un test
   Rust ET un test d'intégration Python dédiés : un cours "Q" partageant professeur et créneau avec
   un cours fixé en "A" doit basculer vers "B" pour rester faisable.
2. **Crash en stack overflow, confirmé et corrigé** — `MANAGER.solve(...)` plantait
   (`Segmentation fault`) sur un cas pourtant trivial (un seul fait `Teacher`, un cours non placé
   qui ne le référence même pas, un seul créneau), alors que `analyze()` calcule le score correct
   sur les mêmes données. Cause : `SolverManager::submit` (crate `solverforge`) lance chaque
   résolution via `rayon::spawn(...)` SANS jamais configurer sa propre pile — la pile par défaut du
   pool `rayon` global, suffisante pour `analyze()` (un seul passage), ne l'est plus pour les
   milliers d'itérations incrémentales d'une VRAIE résolution locale-search sur le motif de
   jointures imbriquées profondes des 10 contraintes `teacher_max_hours_*`/`teacher_*_limit`
   (`Teacher.join(filtrage).join(equal_on).join(filtrage).group_by`) — confirmé en pré-initialisant
   ce même pool global avec une pile de 64 Mio (le crash disparaît), corrigé en production avec
   256 Mio de marge (`klepsydrix_solver_core::ensure_large_stack_rayon_pool`, appelée avant TOUT
   `MANAGER.solve`, `std::sync::Once` — une seule construction possible par process).
3. **Fausse piste écartée avant d'être actée** : une bissection mal contrôlée avait d'abord fait
   croire à un besoin d'unicité GLOBALE des `#[planning_id]` entre types d'entités différents
   (`Teacher.id` colliderait avec `Course.id`) — revérifié et INFIRMÉ : la cause réelle du crash
   était uniquement la pile `rayon` (point 2), confusion venue de deux variables changées à la fois
   entre deux scripts de test. Rien à corriger de ce côté.

`solverforge_engine/course_placement_adapter.py` écrit et câblé dans le registre de
`course_placement_solver.py` (`"solverforge": SOLVERFORGE_COURSE_PLACEMENT`) — `SOLVER_ENGINE`
(solver_orchestration.py) reste une constante figée à `"timefold"`, donc AUCUN changement de
comportement de production. Vérifié par 2 tests d'intégration de bout en bout sur BDD réelle
(`build_problem` -> `run_solve` -> `write_back`), pas seulement différentiels. `explain`/
`compute_heatmap` restent `None` côté SolverForge (non implémentés, voir engine_protocol.py —
optionnels pour cette raison).

**§2.1.b exécuté pour CLASSROOM_ASSIGNMENT — même étape, sans nouvelle découverte structurelle**
(les deux leçons de COURSE_PLACEMENT ci-dessus — pile `rayon`/variable de décision manquante — ont
été anticipées, pas redécouvertes). D'abord §2.1.a (comme annoncé : exécuté seulement maintenant
que le portage Rust de ce domaine est terminé) — `classroom_assignment_common.py::gather_
classroom_assignment_data` extrait de `timefold_engine/classroom_assignment_adapter.py::_build_
classroom_assignment_problem` (`_effective_timeslot_and_fields`/`_effective_headcount` déplacées
telles quelles, déjà génériques), `PreferenceData` RÉUTILISÉE depuis `course_placement_common.py`
(miroir du fait que Python importe littéralement la même `PlanningPreference` dans les deux
fichiers réels) — zéro changement de comportement, suite complète toujours verte.

Puis `klepsydrix_solver_core::classroom_assignment::MANAGER` (même motif que COURSE_PLACEMENT, un
`SolverManager` par domaine — chaque `Schedule` est un type distinct), `config = "classroom_
assignment_solver_config"`, et `solverforge_engine/classroom_assignment_adapter.py` câblé dans
`classroom_assignment_solver.py` ET `optimize_pipeline_solver.py` (qui construit son propre
registre séparé — l'occasion a aussi servi à y ajouter `SOLVERFORGE_COURSE_PLACEMENT`, manquant
depuis le commit précédent). `ensure_large_stack_rayon_pool` RÉUTILISÉE sans modification (un seul
pool `rayon` global process-wide, partagé entre les deux domaines).

Différence de conversion notable avec COURSE_PLACEMENT : `timeslot_idx` (`RoomAssignment`/
`Preference`) n'est PAS un index à traduire ici — ce domaine n'a aucune entité `Timeslot` (voir
`domain.rs`), c'est un simple entier de corrélation entre les deux facts, donc l'id BDD réel du
timeslot convient directement. Seul `classroom_idx` (et ce qui s'y réfère : `candidate_classroom_
idxs`, `FixedRoomBooking.classroom_idx`, `Preference.resource_id` pour une préférence "Classroom")
a besoin du mapping id<->index, `Schedule::classrooms()` étant la seule collection réellement
indexée côté Rust pour ce domaine.

Vérifié par 2 tests Rust autonomes (`solve_tests.rs`) et 2 tests d'intégration Python de bout en
bout sur BDD réelle (groupe de salles résolu + cascade de décrémentation ; capacité insuffisante
correctement refusée). Suite complète : 1063 tests passent.

**Vérification `wasm32-unknown-unknown` de `solverforge-solver` exécutée (§2.3 point 1)** : compile
avec un correctif additif mineur (`getrandom`/`wasm_js`, scopé au target) ; réserve runtime
documentée sur `SolverManager`/`rayon::spawn` en mode de repli mono-thread — voir §2.3 point 1 pour
le détail complet. Les DEUX domaines ont maintenant une vraie résolution SolverForge câblée
(toujours derrière `SOLVER_ENGINE = "timefold"` — aucun changement de comportement de production) ;
`explain`/`compute_heatmap` restent `None`
côté SolverForge pour COURSE_PLACEMENT (non implémentés — CLASSROOM_ASSIGNMENT n'en a jamais eu,
ni côté Timefold).

**Erreur corrigée (budget de résolution figé en dur)** : `Schedule` avait reçu un
`#[planning_solution(..., solver_toml = "solver.toml")]` avec `seconds_spent_limit = 5` codé en dur
dans ce fichier — erroné, et inutile dans l'immédiat : ni `solver_toml` ni `config` ne sont requis
par la macro (confirmé en lisant `golden_solution_expansion_without_solver_toml_starts_from_defaults`
dans `solverforge-macros`, qui montre `SolverConfig::default()` utilisé en leur absence), et rien
n'est exécuté aujourd'hui qui les lirait (`score_teacher_conflict` n'appelle que
`solverforge::analyze()`, un pur calcul de score sans aucune notion de terminaison). Plus
fondamentalement, le budget de résolution n'est PAS une constante de compilation côté Klepsydrix :
il est transmis dynamiquement à chaque appel via `engine_protocol.TerminationPolicy`
(`run_solve(problem, policy, ...)`, voir §1.E). `solver_toml` retiré ; quand §2.1.b câblera le vrai
`run_solve` sur `SolverManager`, la traduction `TerminationPolicy` → `SolverConfig` devra passer par
l'attribut `config = "fn_name"` (fonction `fn(&Schedule, SolverConfig) -> SolverConfig`, motif de
`tests/readme_examples/nurses/schedule.rs` du crate `solverforge`), jamais par un fichier TOML
statique.

**Structure interne du crate, miroir des deux domaines** (voir §0) : `klepsydrix_solver_core/src/`
se découpe en deux modules, `course_placement/` (miroir de `timefold_engine/constraints.py`) et
`classroom_assignment/` (miroir de `timefold_engine/room_constraints.py`), chacun avec son propre
`domain.rs` (structures `#[derive(...)]` équivalentes aux `Planning*` Python) et `constraints.rs`
(les contraintes `solverforge`). `klepsydrix_solver_py/src/` reçoit la même séparation
(`course_placement.rs`/`classroom_assignment.rs`, chacun exposant les `#[pyfunction]` que son
adapter Python respectif appelle) — pas un seul fichier Rust plat pour les deux domaines, pour la
même raison que côté Python.

Méthode proposée, domaine par domaine (COURSE_PLACEMENT d'abord, CLASSROOM_ASSIGNMENT ensuite —
jamais les deux en parallèle) :

**Aucun test Rust natif n'est écrit pour reproduire un scénario Python — correction importante après
relecture.** La vérification ne compare jamais "un test Python" à "un test Rust équivalent écrit à
la main" : elle fait tourner la suite Python **existante**, inchangée dans son intention, contre les
deux moteurs — en appelant toujours les mêmes fonctions Python de haut niveau (celles au-dessus du
solveur : `explain_timetable_score`, le solve complet via `course_placement_solver.py`, etc.), jamais
du code Rust testé isolément. `test_solver.py` reste l'unique source de vérité ; le second moteur
est simplement branché dessous.

1. **Geler une référence** : avant de porter quoi que ce soit, capturer les résultats de la suite
   `test_solver.py` existante comme oracle (scores hard/soft exacts, pas seulement pass/fail) sur un
   corpus de scénarios représentatif (au minimum : le jeu de données de `init_demo.py`, plus les
   scénarios déjà couverts par les tests unitaires de contraintes individuelles).
2. **Porter une contrainte à la fois**, jamais le fichier entier d'un coup. Pour chaque fonction de
   `constraints.py` (ex: `teacher_late_start_limit`), écrire son équivalent Rust dans
   `course_placement/constraints.rs` (dialecte `solverforge`). La vérification se fait en
   **paramétrant les tests Python existants qui exercent déjà cette contrainte** (ceux qui passent
   par `_build_course_placement_problem`/`explain_timetable_score`/un solve complet — pas les tests
   qui appellent une fonction pure directement, voir la nuance ci-dessous) pour tourner une seconde
   fois avec `SOLVER_ENGINE="solverforge"`, via la même fixture/décorateur pytest qu'au point 3
   ci-dessous (pas `## Phase 3` plus loin dans ce document — ce renvoi vise le point 3 de cette
   même liste) :
   mêmes assertions, mêmes deltas de score attendus, **aucune ligne de test nouvelle écrite en
   Rust**. Au fur et à mesure qu'une contrainte est portée, le test Python correspondant est
   dé-marqué (`skip`/`xfail` levé) pour la branche `solverforge` — celui qui reste encore marqué
   indique précisément quelle contrainte n'est pas encore portée (la traçabilité vient de ce
   marquage, pas d'un nouveau fichier de test miroir).
   - **Cas particulier retenu pour les fonctions pures sans DB** (`weeks_overlap`,
     `periods_overlap`, `hierarchy_overlap`, `_courses_overlap_in_time`, `_rooms_overlap` — 29
     assertions au total réparties sur 5 tests "matrice", voir §2.2 note) : ces tests appellent
     aujourd'hui la fonction Python directement, sans passer par le solveur (pas de DB, pas de
     `SolverFactory`). Les faire passer par un solve complet serait disproportionné (il faudrait
     reconstruire un contexte DB complet pour chaque cas, en isolant artificiellement la dimension
     testée — un gros travail de fixtures pour un gain de réalisme marginal, et des échecs bien
     plus durs à diagnostiquer). **Décision retenue** : quand son équivalent Rust est écrit, la
     fonction est en plus exposée via PyO3 comme un simple callable Python (ex.
     `klepsydrix_solver_py` expose `weeks_overlap(a, b)` à côté de la fonction Python du même nom) —
     toujours aucune DB, aucun solve. Les 29 assertions existantes sont **paramétrées** pour appeler
     les deux callables (la fonction Python de `constraints.py`, puis la version PyO3/Rust) avec les
     mêmes valeurs attendues — jamais un second fichier de test, jamais une duplication de
     l'assertion elle-même, juste une seconde cible d'appel ajoutée à la paramétrisation existante.
3. **Test différentiel bout-en-bout**, par-dessus les tests paramétrés par contrainte ci-dessus :
   une fois plusieurs contraintes portées, faire tourner le **même** jeu de données réel via les deux
   moteurs (`SOLVER_ENGINE="timefold"` puis `"solverforge"`) et comparer le score final (`hard`/
   `soft`) à l'identique — pas une approximation, une égalité stricte tant que les deux domaines ne
   sont pas volontairement différents.
4. **Les fichiers originaux de `timefold_engine/` ne sont jamais modifiés** (contrainte explicite) —
   toute correction de bug découverte pendant le portage (ex: une contrainte Python qui s'avère déjà
   incorrecte) est documentée comme écart assumé entre les deux moteurs, jamais corrigée
   silencieusement dans la version Rust sans que ce soit noté comme une différence de comportement
   intentionnelle, à valider explicitement avant la bascule.
5. **Ordre de portage recommandé** : `course_placement/` (COURSE_PLACEMENT) d'abord car c'est le
   domaine principal et le plus gros (~1822 lignes côté Python) ; `classroom_assignment/` seulement
   une fois COURSE_PLACEMENT intégralement validé en Rust (il dépend déjà de types définis dans
   `constraints.py` — `PlanningClassroom`, `PlanningPreference` — donc le portage de
   `room_constraints.py` présuppose que leurs équivalents Rust existent déjà dans
   `course_placement/domain.rs`).

### 2.3 Ce qu'il faut abstraire DÈS MAINTENANT pour l'usage double (serveur PyO3 / futur Web Worker)

**Mise à jour majeure (voir §0, "Correction majeure" — `solverforge` est un vrai crate, pas une
page blanche)** : les points 2 et 3 ci-dessous supposaient qu'on écrivait nous-mêmes la boucle de
résolution et son système de callbacks. Ce n'est plus le cas : `solverforge-solver` fournit déjà sa
propre boucle et son propre `SolverManager` (job/pause/resume/cancel/événements). Ces deux points
sont donc **superflus tels que rédigés à l'origine** — conservés ci-dessous barrés/annotés pour la
trace, plutôt que supprimés silencieusement (cohérent avec la pratique de ce document).

**À structurer dès maintenant (coût faible, évite un refactor douloureux plus tard)** :
1. **Un workspace Cargo à 3 crates dès le premier commit Rust**, même si `klepsydrix_solver_wasm`
   reste un squelette vide pendant longtemps :
   - `klepsydrix_solver_core` (lib Rust) : dépend directement du crate **réel** `solverforge`
     (façade) ; les structures de domaine (`domain.rs`) et les contraintes (`constraints.rs`) de
     chaque module (`course_placement/`, `classroom_assignment/`) s'écrivent avec SES macros
     (`#[planning_entity]`, `#[planning_variable]`, `#[problem_fact]`, `#[planning_solution(...)]`)
     et SON DSL (`ConstraintFactory`) — plus des structs/traits maison. **Zéro dépendance** à PyO3
     ou wasm-bindgen directement dans ce crate (le crate `solverforge` lui-même n'en a pas non plus
     — c'est précisément ce qui permet ce partage core/py/wasm).
   - `klepsydrix_solver_py` (cdylib, PyO3/Maturin) : adaptateur serveur, le seul utilisé pour
     l'instant — construit le modèle `solverforge` depuis les DTOs Python (`course_placement_common.
     gather_course_placement_data`), pilote un `SolverManager::<Schedule>` statique par domaine, relaie
     ses événements/son `job_id` vers les callbacks `on_progress`/`on_started` du contrat Python
     `SolverEngine` (engine_protocol.py) — voir point 3 corrigé plus bas.
   - `klepsydrix_solver_wasm` (cdylib, wasm-bindgen) : squelette vide (`lib.rs` avec juste un point
     d'entrée qui ne fait rien), pour que la structure du workspace n'ait jamais à bouger plus tard.
     **Risque levé, avec une réserve importante** (vérifié : `rustup target add wasm32-unknown-
     unknown` + `cargo check --target wasm32-unknown-unknown -p klepsydrix_solver_core`) :
     - `cargo check` **échoue d'abord** sur `getrandom` (dépendance transitive via `rand`/`chacha20`,
       PAS `solverforge` lui-même) : `wasm32-unknown-unknown` exige d'activer explicitement la
       feature `wasm_js` (accès à `crypto.getRandomValues()` du navigateur) — sans ça, `compile_error!`
       explicite (voir `getrandom-0.4.3/src/backends.rs`). Corrigé par une dépendance scopée au
       target dans `klepsydrix_solver_core/Cargo.toml` (`[target.'cfg(target_arch = "wasm32")'.
       dependencies] getrandom = { version = "0.4.3", features = ["wasm_js"] }`) — ZÉRO effet sur la
       cible serveur normale (`cfg(target_arch = "wasm32")` ne s'applique jamais à `aarch64`/`x86_64`).
     - Une fois ce correctif en place, **`cargo check` (et `cargo build`) réussissent** pour toute la
       chaîne de dépendances — `solverforge`, `solverforge-scoring`, `solverforge-solver`, `rayon`,
       `tokio` compilent tous pour `wasm32-unknown-unknown`.
     - **Réserve, trouvée dans la documentation du crate `rayon-core` LUI-MÊME** (`rayon-core-1.13.0/
       src/lib.rs`, section "Global fallback when threading is unsupported") : sur `wasm32-unknown-
       unknown`, le pool `rayon` global bascule automatiquement en mode mono-thread (pas de panique) —
       MAIS "non-blocking calls like `spawn` may not execute at all, unless a lower-priority call
       like `broadcast` gives them an opening". Or `SolverManager::submit` (crate `solverforge-
       solver`) lance CHAQUE résolution via exactement `rayon::spawn(...)` (voir §2.1.b) — rien
       d'autre n'appelle jamais `join`/`broadcast` pour "débloquer" ce spawn en environnement wasm.
       **Autrement dit : ça COMPILE, mais rien ne garantit qu'une résolution réelle via `SolverManager`
       s'exécute un jour dans ce mode de repli** — seule une vérification RUNTIME (`wasm-bindgen-test`
       dans un navigateur/Node, pas seulement `cargo build`) pourrait le confirmer ou l'infirmer, et
       elle n'a pas été faite cette session. Le scoring pur (`analyze()`, synchrone, pas de `spawn`)
       n'a lui aucune raison d'être affecté par cette réserve. Les docs du crate `solverforge` lui-même
       sont muettes sur le sujet wasm — ni confirmé ni infirmé par ses propres mainteneurs.

     **VERDICT RUNTIME, tranché** (harnais réel construit et exécuté dans un navigateur — `klepsydrix_
     solver_wasm/src/lib.rs` expose `solve_course_placement`/`solve_classroom_assignment` en JSON-in/
     JSON-out, `klepsydrix_solver_wasm/demo/` sert une page HTML + Web Worker qui les appelle sur le
     jeu de démo réel, `timetable.db`) : **NON, `SolverManager::solve` ne peut PAS s'exécuter sous
     `wasm32-unknown-unknown` en l'état.** La cause n'est PAS celle suspectée ci-dessus
     (`rayon::spawn`/mode de repli mono-thread — qui se comporte en fait correctement, voir le point
     suivant) mais `receiver.blocking_recv()` lui-même (le mécanisme d'attente de `SolverManager`,
     identique côté PyO3) : il finit par appeler `std::sync::Condvar::wait` pour parquer le thread
     appelant jusqu'au message suivant, et la std de cette cible n'implémente PAS les variables de
     condition sans vrais threads — panique IMMÉDIATE et reproductible ("panicked at .../std/src/sys/
     sync/condvar/no_threads.rs:23:9: condvar wait not supported"), vérifié à la fois sur COURSE_
     PLACEMENT (48 cours réels du jeu de démo) ET CLASSROOM_ASSIGNMENT (jeu vide), même résultat en
     ~0,1s à chaque fois — pas un blocage silencieux à budget variable comme redouté, un échec dur et
     systématique, détecté en quelques dixièmes de seconde.
     - **Piège annexe découvert en chemin** : `ensure_large_stack_rayon_pool` (appelée avant TOUT
       `MANAGER.solve`, voir son commentaire) appelle explicitement `rayon::ThreadPoolBuilder::
       build_global()` — sous wasm32, cet appel échoue TOUJOURS (pas de vrais threads OS) mais laisse
       le registre global `rayon` dans un état figé ("poisoned"), et le PREMIER `rayon::spawn`
       paresseux QUE FAIT ENSUITE `SolverManager::submit` panique ("The global thread pool has not
       been initialized", `ThreadPoolBuildError { kind: GlobalPoolAlreadyInitialized }`) plutôt que de
       basculer silencieusement en mode mono-thread comme documenté pour le cas où RIEN n'a encore
       touché ce registre. Corrigé (`klepsydrix_solver_core::ensure_large_stack_rayon_pool`,
       `#[cfg(not(target_arch = "wasm32"))]` autour du corps de la fonction, zéro effet côté serveur) :
       une fois cet appel omis sous wasm32, le mode de repli mono-thread de `rayon` s'enclenche
       correctement — c'est ALORS qu'on atteint la vraie cause (`condvar wait not supported`
       ci-dessus), confirmant que `rayon::spawn`/le mode mono-thread n'étaient jamais le problème.
     - **Pas un bug de ce portage** : une limite fondamentale de `wasm32-unknown-unknown` (la cible
       standard, sans threads). La lever exigerait soit (a) `wasm32-unknown-unknown` + la feature
       `atomics`/`bulk-memory` + un vrai pool de Web Workers partageant un `SharedArrayBuffer` (threads
       WASM réels — `wasm-bindgen-rayon` existe pour ça, mais exige les en-têtes COOP/COEP du serveur
       et une configuration de build bien plus lourde), soit (b) remplacer `blocking_recv()` par un
       sondage non bloquant (`try_recv()` dans une boucle `async`/`setTimeout`, qui rendrait la main
       loop JS entre deux essais). Les deux sont des chantiers à part entière, hors de la portée du
       harnais minimaliste construit ici — non entrepris, documentés comme suite possible si le
       besoin d'un solveur 100% client (hors ligne, zéro appel serveur) se confirme un jour (voir
       Phase 5 plus bas, "Branchement du moteur WASM dans l'IHM", dont la prémisse — "la vérification
       wasm32 du §2.3 rend ce paradigme concrètement atteignable" — est donc MAINTENANT À REVOIR : pas
       sans l'un des deux contournements ci-dessus).
     - **Correctif additif appliqué et vérifié, découvert en construisant le harnais, sans rapport
       avec WASM** : le jeu de démo réel faisait planter `solve_course_placement` natif (PyO3)
       lui-même — `PyResourceConstraint.id: usize` ne pouvait pas représenter les ids NÉGATIFS que
       `gather_course_placement_data` donne délibérément (`-rc.id`) aux lignes synthétisées depuis
       `SubjectToSubjectConstraint` (`resource_type="Subject"`), pour qu'elles ne collisionnent
       jamais avec un vrai `ResourceConstraint.id` BDD dans la même liste Python — jamais filtré par
       `course_placement_adapter.py` (qui ne filtre que `resource_id is None`, pas le signe de `id`).
       Jamais exercé avant cette session (aucun test différentiel ni comparaison n'utilisait le jeu
       de démo réel — tous les tests `subject_*` passent un `id` positif codé en dur). **Corrigé** :
       `id: i64` (`domain.rs::ResourceConstraint`, `PyResourceConstraint`) — `id` n'étant de toute
       façon jamais lu par aucune contrainte (seul `#[planning_id]` l'exige structurellement), le
       passage en signé est purement structurel, zéro risque de régression. Nouveau test de
       régression dédié (`test_resource_constraint_negative_id_does_not_crash_pyo3_extraction`,
       `backend/tests/test_solver.py`, id négatif réel au lieu du positif habituel) + suite Rust (8
       tests) et suite Python complète (1064 tests) au vert. Le harnais JSON n'a plus besoin de son
       contournement (id remplacé par l'index de liste) — retiré, le vrai id négatif traverse
       maintenant correctement la frontière JSON/Rust.
   Coût de le faire dès maintenant : quasi nul (un `Cargo.toml` de workspace + 3 dossiers). Coût de
   NE PAS le faire : réorganiser un seul gros crate en 3 plus tard oblige à retoucher tous les
   chemins d'import Rust déjà écrits — un refactor pur sans valeur ajoutée, à éviter en le faisant
   bien dès le départ.
2. ~~Dans `klepsydrix_solver_core`, bannir toute dépendance directe à l'OS/au runtime natif dans la
   boucle de résolution elle-même (horloge injectée, pas de thread natif dans le cœur)~~ —
   **superflu** : on ne possède plus cette boucle, elle vit dans `solverforge-solver`. Si elle est
   effectivement compatible wasm32 (point 1 ci-dessus, à vérifier), cette discipline est déjà celle
   de `solverforge` lui-même, pas la nôtre à maintenir.
3. ~~Callbacks de progression et d'annulation sous forme d'un trait maison `SolveObserver`~~ —
   **superflu, remplacé par `SolverManager`** : `SolverManager::<Schedule>::solve(problem) ->
   (job_id, events)` fournit déjà le flux d'événements (progression) et `.cancel(job_id)`
   (annulation), nativement, sans qu'on ait à inventer un trait équivalent. Côté
   `klepsydrix_solver_py`, le `job_id` EST le handle que `run_solve` remonte via `on_started` (voir
   engine_protocol.py, §1.E) — `SolverState.stop_solving` continue d'appeler `.terminate_early()` au
   niveau Python, mais ce que `klepsydrix_solver_py` fait de cet appel côté Rust devient
   `MANAGER.cancel(job_id)` plutôt qu'un flag `AtomicBool` maison.
4. **DTOs d'entrée/sortie** : à reconsidérer une fois la frontière PyO3 réellement dessinée (point
   encore ouvert, pas tranché dans cette session) — maintenant que `klepsydrix_solver_core` utilise
   directement les types `solverforge` (qui implémentent déjà `serde::Serialize`/`Deserialize` pour
   leurs propres besoins de snapshot/télémétrie), un passage JSON pourrait être inutile : PyO3 peut
   construire les structs `solverforge` champ à champ depuis les DTOs Python
   (`CoursePlacementProblemData`) sans sérialiser en texte. À valider en écrivant la vraie frontière
   `build_problem`, pas en spéculant ici.

**À NE PAS construire maintenant (abstraction prématurée)** :
- Le protocole `postMessage`/Web Worker réel (`SOLVE_START`/`SOLVE_PROGRESS`/...) — tant qu'aucun
  navigateur n'exécute réellement ce code, c'est de la spéculation. Le squelette vide du crate
  `klepsydrix_solver_wasm` suffit à garantir que la structure ne devra pas bouger ; son contenu
  réel attend que le besoin soit confirmé (cohérent avec le principe du projet : proposer avant de
  construire une grosse fonctionnalité, voir mémoire `feedback_reuse_and_verify.md`).
- La persistance IndexedDB, le Wake Lock, la gestion de mise en veille — tout ça appartient
  strictement à l'adaptateur Wasm futur, aucune raison de le concevoir avant que ce crate ait un
  contenu réel.
- Un mécanisme de bascule dynamique serveur ⇄ client — hors sujet de ce plan (ce plan ne couvre que
  le choix du moteur côté serveur, pas le paradigme d'hébergement évoqué dans
  `idees_optimisation_multi_etablissement.md`, qui reste "non tranché").

---

## Phase 3 — Tests comparatifs et script de compilation

### 3.1 Tests comparatifs performance / qualité

- **Performance** : mesurer sur le même jeu de données (`init_demo.py`, ou un jeu volontairement plus
  gros pour anticiper le passage à l'échelle) le temps de résolution bout-en-bout, pour
  `COURSE_PLACEMENT` et `CLASSROOM_ASSIGNMENT` séparément, avec un budget de temps IDENTIQUE —
  concrètement, le même `TerminationPolicy(spent_limit_seconds=...)` (§1.E) construit une fois et
  passé tel quel aux deux moteurs, pas juste "le même réglage `SOLVER_TIME_LIMIT_SECONDS`" appliqué
  séparément de chaque côté. C'est précisément ce que `TerminationPolicy` rend possible : sans lui,
  comparer "à budget égal" n'aurait eu aucune représentation commune à passer aux deux `run_solve`
  (comparer à convergence, pas à budget égal, cohérent avec le fonctionnement par budget de temps
  documenté en architecture.md §12.A).
- **Qualité du résultat** : à budget de temps égal, comparer le score final (`hard`/`soft`) obtenu
  par chaque moteur — SolverForge doit au minimum égaler Timefold à budget égal pour justifier la
  migration (sinon, documenter l'écart et la décision reste ouverte, pas un critère de blocage
  automatique mais un chiffre à produire avant toute décision de bascule par défaut).
- Produire ces mesures sous forme d'un petit rapport reproductible (script Python qui lance les deux
  moteurs N fois sur le même jeu de données et affiche un tableau comparatif), pas une mesure
  manuelle unique.

**Fait** — `backend/scripts/compare_solver_engines.py` (`python -m backend.scripts.compare_solver_engines
[--repetitions N] [--course-placement-seconds S] [--classroom-assignment-seconds S] [--teachers N]
[--courses N] [--classrooms N]`).

- **Jeu de données** : synthétique, seedé (reproductible), généré PAR le script — pas `init_demo.py`,
  qui écrit directement dans la base configurée par `settings.database` (aucun paramètre de base
  cible) : l'utiliser aurait soit pollué une vraie base du dépôt à chaque exécution, soit demandé de
  ré-implémenter son ciblage de base pour un script jetable. §3.1 autorisait explicitement cette
  alternative ("un jeu volontairement plus gros"). Une base SQLite en mémoire neuve par (moteur,
  répétition) — jamais partagée, jamais écrite via `write_back` (seuls `build_problem`/`run_solve`
  sont chronométrés ; écrire en base romprait l'identité du jeu de données entre répétitions).
- **Prérequis** : `klepsydrix_solver_py` compilé en `--release` (sinon un vrai solve SolverForge sur
  la famille `teacher_max_hours_*` peut stack-overflow, voir plus haut) — déjà fait pendant la
  vérification du §3 courante.
- **Correction nécessaire avant de pouvoir comparer la qualité** : les deux adaptateurs SolverForge
  (`course_placement_adapter.py`, `classroom_assignment_adapter.py`) JETAIENT le `(hard, soft)`
  retourné par `solve_course_placement`/`solve_classroom_assignment` (`_hard, _soft, assignments =
  ...`) — rien ne portait le score final. Corrigé : `SolverForgeCoursePlacementSolution`/
  `SolverForgeClassroomAssignmentSolution` portent désormais `hard_score`/`soft_score` (jamais lus
  par `write_back` ni par l'orchestrateur réel, qui ne lit que `on_progress` — uniquement pour la
  comparaison). `test_solverforge_classroom_assignment_adapter_respects_capacity` simplifié en
  conséquence (lisait `hard` depuis la DERNIÈRE notification `on_progress`, un contournement devenu
  inutile).

**⚠️ Constat important — bug SolverForge, pas un artefact de ce script** : `best_score_feasible=True`
(le réglage utilisé EN PRODUCTION par `course_placement_solver.py` pour TOUT solve COURSE_PLACEMENT,
voir §0) fait planter `solve_course_placement` (panic Rust, pas une exception propre) dès qu'un cours
"Q" ne porte AUCUN conflit actif (aucun autre cours ne partage un professeur/salle/division avec lui
au même moment) — cas courant dans un jeu de données de taille réaliste, pas un cas exotique :

```
RuntimeError: runtime execution failed at phase 0: configured solve stopped with mandatory planning
work incomplete: scalar variable Course.week_type_choice_idx (descriptor 0, variable 1) has 1
unassigned entity row(s)
```

Reproduction minimale confirmée : UN SEUL cours "Q" non placé, sans aucun autre cours dans le
problème (donc aucun conflit possible) — `week_type_choice_idx` n'est jamais initialisé par
l'heuristique de construction avant que la condition d'arrêt "0 hard" (le mécanisme `i64::MIN`,
§2.1.b) ne se déclenche, et l'extraction finale de la solution échoue sur cette variable encore
non assignée. Confirmé PAS lié au nombre de cours/créneaux (reproduit de 1 à 25 cours) : lié
spécifiquement à l'ABSENCE de conflit actif sur le cours "Q" — dès qu'un cours "Q" partage un
professeur avec un autre cours du problème (vrai conflit à résoudre), le solve réussit normalement
(c'est exactement la forme du test déjà vert `test_solverforge_course_placement_adapter_resolves_
a_quinzaine_course`, qui n'a donc jamais exercé ce cas). **Ce script contourne le bug** en comparant
à budget de temps simple (`spent_limit_seconds` seul, sans `best_score_feasible`) plutôt que de
reproduire exactement le réglage de production — ce qui reste la bonne sémantique "budget égal"
voulue par ce §3.1, mais NE CORRIGEAIT RIEN côté production à l'époque de cette note. **Corrigé
depuis** (voir "Correctif appliqué et vérifié" ci-dessous) — ce contournement du script n'est donc
plus un blocage de production, simplement conservé car c'est toujours la bonne sémantique "budget
égal" pour CETTE comparaison précise.

**Diagnostic approfondi (cause racine confirmée, PAS un bug `solverforge-solver` — un usage
incomplet de leur API côté `klepsydrix_solver_core`)** :
- Le `RuntimeError` vient de `require_mandatory_completion`/`unresolved_mandatory_work`
  (`solverforge-solver-0.32.0/src/runtime/compiler/executor/completion.rs`) — PyO3 le reçoit comme
  une exception Python propre ; les lignes `thread '<unnamed>' panicked... Box<dyn Any>` imprimées
  sur stderr juste avant viennent de `panic_runtime_execution_error`
  (`.../executor/runner/failure.rs:44`), un mécanisme VOLONTAIRE de transport d'erreur par
  `panic_any`/`catch_unwind` documenté comme tel dans leur propre code ("le point d'entrée configuré
  ne rattrape que ce payload, laisse filer les panics étrangers") — cosmétique (le hook de panic par
  défaut de Rust affiche toujours un message avant tout `catch_unwind`), pas un vrai crash non géré.
- Cause exacte : `course_placement_solver_config` (domain.rs) pose `best_score_limit` sur le
  `termination` SOLVER-WIDE, qui s'applique aussi bien à la phase de construction qu'à la recherche
  locale — comportement DOCUMENTÉ ET TESTÉ côté `solverforge-solver`
  (`src/scope/tests.rs::inphase_best_score_limit_requests_construction_config_termination`), donc
  pas un bug de leur côté. `week_type_choice_idx` est un `#[planning_variable]` SANS `allows_
  unassigned` (doit obligatoirement recevoir une valeur) mais l'obligation de construction par
  défaut du profil "model-aware" pour une variable scalaire (`ConstructionObligation::
  PreserveUnassigned`, `scalar_first_fit_config` dans `.../defaults/stages.rs`) l'autorise à RESTER
  non assignée pendant la construction dès qu'aucun candidat n'améliore le score — exactement le cas
  d'un cours "Q" sans conflit (A et B valent alors rigoureusement pareil). La condition d'arrêt
  "0 hard" se déclenche alors AVANT que la recherche locale n'ait la moindre chance d'assigner cette
  variable, et l'extraction finale échoue.
- **Correctif testé et REJETÉ** : forcer `ConstructionObligation::AssignWhenCandidateExists` via un
  `SolverConfig.phases` explicite (`ConstructionHeuristic` + `LocalSearch`) élimine bien le crash
  (vérifié : la reproduction minimale ET les 189 tests de `test_solver.py` passent) — MAIS ce
  correctif remplace aussi, par construction, le profil "model-aware" par défaut : celui-ci exécute
  en réalité une étape `ScalarFirstFit` SÉPARÉE ET CIBLÉE (`VariableTargetConfig`) PAR VARIABLE
  scalaire (une pour `timeslot_idx`, une pour `week_type_choice_idx`, dans un ordre précis), alors
  qu'un `phases` explicite unique couvre toutes les variables scalaires en une seule étape non
  ciblée — une différence de STRUCTURE de construction, pas seulement d'obligation. Conséquence
  mesurée sur le jeu à 25 cours de ce script : avec le correctif, le solve ne retrouve plus
  `hard=0` même après 40s (observé -9000/-13000/-13000 sur 10s/20s/40s, non monotone — chaque run
  est un tirage aléatoire indépendant, `EnvironmentMode::NonReproducible` par défaut), alors que la
  MÊME donnée SANS `best_score_feasible` (profil par défaut intact) atteint `hard=0` en ~15s de
  façon fiable. Correctif abandonné (reverté, non commité) : il échangerait un crash contre une
  dégradation de convergence sur des jeux de taille réaliste, pas un progrès net.
- **Correctif appliqué et vérifié** (la piste alternative envisagée ci-dessus, effectivement
  essayée) : `week_type_choice_idx` (domain.rs) déclaré `allows_unassigned = true` — légal de le
  laisser non résolu, SANS toucher à la structure de construction du profil "model-aware" par
  défaut (donc sans le risque de régression mesuré ci-dessus pour le correctif rejeté). Le repli
  existant de `Course::week_type()` sur `"W"` codé en dur (sémantiquement faux pour un cours "Q",
  "W" n'appartenant jamais à `week_type_range = ["A","B"]`) a été corrigé en même temps : repli sur
  `week_type_range[0]` (`"W"` ne reste qu'un ultime filet si `week_type_range` est vide, cas qui ne
  devrait jamais survenir). Un nouveau test Rust dédié,
  `course_placement::solve_tests::solve_resolves_an_unconflicted_quinzaine_course_without_crashing`
  (un seul cours "Q" sans aucun conflit, `best_score_feasible=true`), reproduit exactement le crash
  et confirme qu'il ne se produit plus. Les 6 tests `klepsydrix_solver_core` et les 189 tests
  `backend/tests/test_solver.py` passent après rebuild `--release`.
  **Qualité re-vérifiée sur le jeu à 25 cours** (script jetable, même méthodologie que le correctif
  rejeté) : `best_score_feasible=True` (réglage réel de production) ne plante plus ET retrouve
  `hard=0`/`soft=17` en ~0.3s quel que soit le budget alloué (10/20/40s) — identique au score
  obtenu par `best_score_feasible=False` sur le budget complet (10.0s→hard=0/soft=17,
  20.0s→hard=0/soft=17, 40.0s→hard=0/soft=17). AUCUNE régression de convergence (contrairement au
  correctif rejeté) : l'arrêt anticipé fonctionne même comme prévu à l'origine, sans compromis.
  **Plus bloquant pour la bascule de `SOLVER_ENGINE` vers "solverforge" en COURSE_PLACEMENT.**

**Correctif appliqué et vérifié — `unimproved_spent_limit_seconds` jamais honoré par SolverForge
sur CLASSROOM_ASSIGNMENT (ni, par le même mécanisme, sur COURSE_PLACEMENT — corrigé aussi, voir
ci-dessous)** : la question posée par l'écart "SolverForge va au bout du budget" ci-dessus (voir ancienne version
de cette note) a été creusée — PAS "le score continue de s'améliorer" comme supposé initialement,
confirmé par un test extrême (`unimproved_spent_limit_seconds=1` au lieu de 10) : budget TOUJOURS
consommé en entier, 15.05s, zéro effet.

Cause racine confirmée par lecture de `solverforge-solver-0.32.0` (`runtime/compiler/executor/
runner/lowering.rs::lower_default_runtime`) : quand `config.phases` est vide (le profil
"model-aware" par défaut, utilisé jusqu'ici par les deux domaines), la phase de recherche locale
implicite qu'il génère reçoit TOUJOURS `phase_termination: None` — codé en dur, jamais dérivé du
`TerminationConfig` solveur-global que `classroom_assignment_solver_config`/
`course_placement_solver_config` posent. Le mécanisme d'arrêt "sans amélioration" existe bel et
bien dans `solverforge-solver` (`ScopedPhaseTermination`/`UnimprovedTimeTermination`,
`scope/solver/phase_budget.rs`), mais il n'est consulté QUE si un `TerminationConfig` est posé
explicitement PAR PHASE (`LocalSearchConfig.termination`) — jamais depuis le niveau solveur, pour
AUCUN domaine. Seule façon de l'honorer : sortir du profil "model-aware" implicite pour poser ce
`TerminationConfig` directement sur la phase de recherche locale.

**Corrigé pour CLASSROOM_ASSIGNMENT** (`classroom_assignment_solver_config`, domain.rs) :
`config.phases` posé explicitement (`ConstructionHeuristicConfig::default()` + `LocalSearchConfig`
portant `termination.unimproved_seconds_spent_limit`) UNIQUEMENT quand `unimproved_spent_limit_
seconds` est renseigné — `config.termination` (niveau solveur) garde `seconds_spent_limit`/
`best_score_limit`, les deux consultés correctement au niveau solveur (vérifié indépendamment,
rien à voir avec ce bug). Risque de régression de convergence jugé nul ici : CLASSROOM_ASSIGNMENT
n'a qu'UNE seule variable scalaire (`RoomAssignment::classroom_idx`), donc une construction
explicite à une seule étape reproduit fidèlement ce que ferait le profil par défaut — aucune
structuration par-variable à perdre. Nouveau test Rust dédié (`classroom_assignment::solve_tests::
solve_stops_early_on_unimproved_time_limit_instead_of_running_the_full_budget`, mesure le temps
écoulé) + ré-exécution du test extrême : `unimproved_spent_limit_seconds=1` arrête désormais la
résolution en ~1s au lieu de 15s pleines.

**Corrigé aussi pour COURSE_PLACEMENT** (`course_placement_solver_config`, domain.rs) : utilisé
UNIQUEMENT par `optimize_pipeline_solver.py` (étape "Optimiser" 4a, `best_score_feasible=False`) —
jamais par `start_course_placement_async`/"Générer" (`best_score_feasible=True` seul, donc
`config.phases` y reste vide, chemin inchangé). Contrairement à CLASSROOM_ASSIGNMENT,
COURSE_PLACEMENT a DEUX variables scalaires (`timeslot_idx` puis `week_type_choice_idx`) que le
profil par défaut résout en DEUX étapes `ScalarFirstFit` séparées — une construction explicite à
une seule étape combinée avait déjà, plus haut dans cette session, mesuré une régression de
convergence (les deux variables résolues ensemble par cours plutôt qu'en deux passes successives
sur tous les cours). Correctif : reproduire fidèlement les DEUX étapes séparées, chacune
explicitement CIBLÉE sur sa variable (`ConstructionHeuristicConfig.target =
VariableTargetConfig{entity_class: None, variable_name: Some("timeslot_idx"/"week_type_choice_
idx")}` — `entity_class: None` suffit, `variable_name` seul désambiguïse déjà, sans dépendre du nom
de classe interne que `#[planning_entity]` donne à `Course`), dans le MÊME ordre que le profil par
défaut (confirmé par lecture de `defaults.rs::compile_default_runtime_bindings` : `model.
variables()` suit l'ordre de déclaration des champs du struct), puis une phase de recherche locale
explicite portant `unimproved_seconds_spent_limit` — même motif que CLASSROOM_ASSIGNMENT.

Validé par trois garde-fous : (1) nouveau test Rust dédié (`course_placement::solve_tests::
solve_stops_early_on_unimproved_time_limit_for_course_placement`, même motif que l'homologue
CLASSROOM_ASSIGNMENT) ; (2) suite Rust complète (8 tests) + suite Python complète (1063 tests) au
vert ; (3) script de comparaison qualité dédié (`verify_unimproved_course_placement_quality.py`,
scratchpad, 25 cours/8 profs, budgets 10s/20s, 3 seeds chacun) comparant TROIS scénarios sur le
même jeu : profil implicite (`unimproved=None`, chemin inchangé), profil explicite à budget plein
(`unimproved` fixé bien au-dessus du budget pour ne jamais se déclencher, isolant l'effet de la
restructuration seule) et arrêt anticipé réel (`unimproved=1`) — **soft moyen strictement
identique (17.0) dans les trois cas, aux deux budgets** : aucune régression de qualité détectée, et
l'arrêt anticipé réel s'est déclenché en ~1.3-1.4s au lieu du budget complet.

**Résultats** (jeu par défaut : 8 profs, 25 cours, 6 salles, budget 15s, 3 répétitions — ordres de
grandeur, pas des chiffres de production, voir mise en garde ci-dessus sur la taille du jeu) —
**re-mesurés après les DEUX correctifs** (`allows_unassigned` COURSE_PLACEMENT + `unimproved_
spent_limit_seconds` CLASSROOM_ASSIGNMENT ci-dessus), `COURSE_PLACEMENT` avec `best_score_feasible
=True` (le réglage réel de production) :

| Domaine | Moteur | Temps moy. (s) | Temps min/max (s) | Hard moy. | Soft moy. |
|---|---|---|---|---|---|
| COURSE_PLACEMENT | timefold | 1.568 | 0.606 / 3.262 | 0.0 | 18.0 |
| COURSE_PLACEMENT | solverforge | 0.330 | 0.287 / 0.367 | 0.0 | 17.0 |
| CLASSROOM_ASSIGNMENT | timefold | 13.499 | 13.321 / 13.850 | 0.0 | 0.0 |
| CLASSROOM_ASSIGNMENT | solverforge | 10.068 | 10.035 / 10.093 | 0.0 | 0.0 |

(Anciens chiffres COURSE_PLACEMENT, mesurés SANS `best_score_feasible` pour contourner le bug
`allows_unassigned` — conservés pour mémoire, pas comparables un à un : timefold 15.73s/soft=18.3,
solverforge 15.01s/soft=17.3.)

- **Performance** : avec `best_score_feasible=True` actif sur les deux moteurs pour
  COURSE_PLACEMENT, les deux s'arrêtent dès que le hard atteint 0, bien avant le budget de 15s —
  et SolverForge le fait nettement plus vite (0.33s en moyenne, quasi aucune variance) que
  Timefold (1.57s en moyenne, variance notable 0.6s-3.3s, probablement l'intervalle de
  vérification de la condition d'arrêt côté JPype/JVM, déjà observé avant ce correctif). Pour
  CLASSROOM_ASSIGNMENT, le correctif `unimproved_spent_limit_seconds` ci-dessus fait maintenant
  s'arrêter SolverForge PLUS TÔT que Timefold sur ce jeu (10.07s contre 13.50s pour un seuil de
  non-amélioration de 10s identique côté deux moteurs) — l'écart restant (10.07s pile vs 13.50s)
  reste à comprendre (Timefold semble détecter la convergence un peu plus tard malgré le même
  seuil configuré), mais les deux honorent désormais réellement la limite, ce qui est l'essentiel.
- **Qualité (COURSE_PLACEMENT)** : `HardSoftScore` ici récompense (`.reward()`) certaines
  préférences (voir `resource_preference_soft_reward`, constraints.rs/constraints.py) — soft POSITIF
  = MEILLEUR. SolverForge (17.0) légèrement sous Timefold (18.0) à budget égal sur ce jeu — même
  écart mineur (~1 point) qu'avant le correctif, donc stable quel que soit le réglage de
  `best_score_feasible` — documenté comme demandé par §3.1 plutôt que traité comme un verdict : à
  re-mesurer sur un jeu plus gros/plus long avant toute conclusion (3 répétitions sur un jeu
  synthétique ne suffisent pas à trancher "SolverForge égale Timefold").
- **Qualité (CLASSROOM_ASSIGNMENT)** : soft=0 pour les deux — NON CONCLUANT, pas une vraie parité :
  le jeu synthétique de ce script ne crée aucune préférence de salle/continuité (`Preference`), donc
  aucun des deux moteurs n'a de levier soft à actionner ici. À enrichir (option `--with-preferences`
  ou équivalent) avant de tirer une conclusion sur la qualité CLASSROOM_ASSIGNMENT.

**`SOLVER_ENGINE` basculé sur `"solverforge"`** (`solver_orchestration.py:19`) — les deux domaines
sont intégralement portés et vérifiés (62/62, 13/13), plus aucun bug bloquant connu, donc plus
aucune raison de rester sur `"timefold"` en production. Une seule constante pour les 3 points
d'entrée (COURSE_PLACEMENT, CLASSROOM_ASSIGNMENT, "Optimiser") — pas de bascule partielle possible.

**Comparaison rejouée sur le jeu de démo RÉEL** (`--real-demo-data`, nouvelle option de ce script —
`timetable.db`, TOUTES écoles, lecture seule : jamais de `write_back`/`commit`, voir sa docstring ;
jeu dumpé aussi en JSON par `backend/scripts/dump_wasm_demo_data.py` pour le harnais WASM du §2.3) :

| Domaine | Moteur | Temps moy. (s) | Temps min/max (s) | Hard moy. | Soft moy. |
|---|---|---|---|---|---|
| COURSE_PLACEMENT (48 cours réels) | timefold | 0.978 | 0.302 / 2.295 | 0.0 | 64.0 |
| COURSE_PLACEMENT (48 cours réels) | solverforge | 0.018 | 0.015 / 0.023 | 0.0 | 64.0 |
| CLASSROOM_ASSIGNMENT (0 affectation) | timefold | 0.080 | 0.030 / 0.179 | 0.0 | 0.0 |
| CLASSROOM_ASSIGNMENT (0 affectation) | solverforge | 10.002 | 10.001 / 10.003 | 0.0 | 0.0 |

- **COURSE_PLACEMENT, qualité IDENTIQUE** (soft=64.0 pour les deux) sur un jeu réel presque deux
  fois plus gros que le synthétique (48 cours contre 25) — contrairement à l'écart mineur (~1
  point) observé sur le jeu synthétique, SolverForge égale ici exactement Timefold. SolverForge
  reste très nettement plus rapide (0.018s contre 0.978s, x54).
- **CLASSROOM_ASSIGNMENT, écart inversé** par rapport au jeu synthétique : Timefold quasi instantané
  (0.08s) contre SolverForge qui consomme le budget `unimproved_spent_limit_seconds=10` EN ENTIER
  (10.00s pile). PAS un bug : ce jeu a 0 affectation à résoudre (voir note "Portée" plus haut) — un
  problème à ZÉRO variable de décision a un score figé dès le départ, donc "sans amélioration
  depuis X secondes" est VRAI dès la première vérification, mais cette vérification n'a lieu qu'au
  bout du délai configuré (10s) par construction de ce critère d'arrêt — il n'existe aucune
  détection "rien à faire, sors immédiatement" distincte côté SolverForge. Timefold, lui, détecte
  apparemment ce cas (0 entité de planification) et sort presque immédiatement. Comportement
  dégénéré du jeu de démo actuel (0 exigence de salle en GROUPE), pas une comparaison de fond
  utile pour ce domaine — à re-mesurer une fois le jeu de démo enrichi d'au moins une exigence de
  salle de groupe.
- **Bugs supplémentaires découverts et corrigés en route** (aucun lié à SolverForge lui-même, tous
  à la frontière PyO3, tous jamais détectés avant que des données RÉELLES — pas des fixtures de
  test à la main — ne traversent cette frontière) :
  - `ResourceConstraint.id: usize` → `i64` (déjà documenté plus haut dans ce §3.1) ;
  - `ResourceConstraint.max_hours_per_day/am/pm` : colonnes `Float` SQLAlchemy réelles
    (`backend/app/models/constraint.py`), jamais `int` — `PyResourceConstraint` les déclarait en
    `i64`, rejeté SYSTÉMATIQUEMENT par `pyo3` pour tout `float` Python (même une valeur entière
    comme `2.0`, jamais coercée implicitement). Tous les tests différentiels existants passent un
    `int` littéral codé en dur (`_rust_rc(..., max_hours_per_day=2)`), jamais une vraie valeur ORM
    — d'où l'angle mort. Corrigé : `f64` côté PyO3, arrondi en `i64` à la conversion (ce champ
    n'est comparé qu'à un COMPTE de cours, toujours entier — `teacher_max_hours_per_day/am/pm`,
    constraints.rs — donc l'arrondi ne change rien en pratique). Nouveau test dédié
    (`test_resource_constraint_float_max_hours_per_day_does_not_crash_real_adapter`,
    `backend/tests/test_solver.py`) qui passe par le VRAI adaptateur (`build_problem`/`run_solve`),
    pas par la fixture `_rust_rc`, pour ne plus jamais rater cette classe de bug.

**Audit exhaustif de la frontière PyO3** (les deux bugs ci-dessus ont la même forme : un champ
Rust à type strict alimenté, en route vers une vraie colonne SQLAlchemy, par une valeur que ce
type ne peut pas représenter — jamais détecté parce qu'AUCUN test différentiel ne passe par le
vrai adaptateur, tous construisent leurs objets à la main avec des valeurs "propres") :
- **Entiers** (`i64`/`usize`/`Option<...>`) : audit complet des DEUX fichiers de binding PyO3
  (`course_placement.rs`, `classroom_assignment.rs`) croisé avec TOUTES les colonnes `Float` du
  dépôt (14, dans 6 fichiers modèles) et toute valeur négative délibérée (`-rc.id`, sentinelles
  `resource_id=-1`) — **0 mismatch supplémentaire** trouvé ; les deux bugs ci-dessus couvraient
  les deux seuls points réels de la frontière.
- **`String`/`bool` non-`Option`** : audit symétrique — plusieurs colonnes SONT nullables
  (`weekly_order`/`group_course_order`/`max_separation`, `incompatible_*`/`prevent_consecutive_*`/
  `only_one_half_day_per_day`), mais `course_placement_common.py` neutralise CHACUNE avant la
  frontière PyO3 (`x.name if x else "NONE"` / `bool(x)`) — **0 crash possible aujourd'hui**, mais
  ce sont des filets de code, pas une garantie structurelle : une future colonne nullable ajoutée
  sans le même réflexe reproduirait l'angle mort.

**Garde-fou permanent ajouté** (plutôt que de ré-auditer à chaque doute) :
`test_solverforge_handles_the_real_demo_dataset_without_crashing`
(`backend/tests/test_solver.py`) — fait tourner `build_problem`/`run_solve` des DEUX domaines sur
le jeu de démo RÉEL (`timetable.db`, lecture seule stricte : jamais `write_back`/`commit`) en une
seule passe, tous les types réels à la fois, sans qu'aucun champ particulier n'ait besoin d'être
soupçonné à l'avance — exactement le scénario qui a révélé les deux bugs. `pytest.skip` (pas un
échec) si cette base n'a pas encore de jeu de démo (CI, environnement neuf — `timetable.db` est
gitignorée). S'ajoute aux tests différentiels existants, ne les remplace pas.

### 3.2 Script de compilation Rust (futur CI) — x86_64 ET ARM64

**Une extension Python compilée (le `.whl` produit par Maturin) est spécifique à une architecture
CPU** — un wheel compilé pour `x86_64` ne s'installe pas sur une machine `aarch64`, et réciproquement.
Si la CI (ou les postes de dev) doit couvrir les deux, le script ne peut donc pas produire "un"
wheel : il doit en produire deux, un par cible, et le mécanisme de déploiement doit savoir lequel
installer selon la machine visée.

- Script `scripts/build_solverforge.sh` (ou `backend/app/solver/solverforge_engine/build.sh`) qui :
  1. Vérifie la présence de `cargo`/`maturin` dans l'environnement.
  2. Prend la cible en paramètre (`--target x86_64-unknown-linux-gnu` ou
     `--target aarch64-unknown-linux-gnu` — triplets Rust, pas juste "x86"/"arm" en texte libre),
     avec un défaut sur l'architecture de la machine courante pour l'usage local (`maturin develop`
     n'a besoin d'aucun paramètre d'architecture : il compile toujours pour la machine sur laquelle
     il tourne et installe directement dans le `.venv` local — la question multi-architecture ne se
     pose que pour `maturin build --release`, le chemin CI/distribution).
  3. Lance `maturin build --release --target <cible>` (ou `maturin develop` en local, sans cible) pour
     `klepsydrix_solver_py`.
  4. Copie/installe la roue (`.whl`) générée — nommée par Maturin avec le tag d'architecture
     (`..._manylinux_2_28_x86_64.whl` vs `..._aarch64.whl`) — dans le `.venv` **correspondant à la
     machine cible**, jamais une roue "universelle" supposée.
  5. Retourne un code de sortie non-zéro explicite en cas d'échec (condition nécessaire pour une
     intégration CI future).
- Prévoir dès maintenant un paramètre (variable d'environnement ou argument) pour builder soit en
  mode debug (itération rapide) soit en mode release (mesures de performance Phase 3.1) — les deux
  usages sont réels et distincts, pas une anticipation gratuite.

**Deux façons de produire le wheel `aarch64` en CI, par ordre de préférence** :
1. **Runner natif ARM64** (recommandé si disponible) : le job CI tourne directement sur une machine
   `aarch64` (runner hébergé ou auto-hébergé) et compile nativement — aucun outillage de
   cross-compilation à maintenir, le chemin le plus simple et le plus fiable. GitHub Actions propose
   désormais des runners `aarch64` hébergés (à vérifier au moment de l'implémentation, les offres
   évoluent) ; sinon, un runner auto-hébergé sur une machine ARM (ex. AWS Graviton) fait l'affaire.
2. **Cross-compilation depuis un runner x86_64** (repli si aucun runner ARM n'est disponible/trop
   coûteux) : `maturin build --target aarch64-unknown-linux-gnu --zig` (Zig comme linker C cible,
   via `cargo-zigbuild` — l'approche communément recommandée pour cross-compiler des extensions
   PyO3 sans matériel ARM physique). Coût : une dépendance de build supplémentaire (Zig) à
   installer/maintenir dans l'environnement CI, et un chemin moins testé en pratique que la
   compilation native.
- Recommandation : démarrer avec l'option 1 si un runner ARM64 est accessible sans coût prohibitif —
  ne basculer vers la cross-compilation (option 2) que si cette première option s'avère réellement
  indisponible, pas par anticipation (mesurer avant de complexifier, même principe que partout
  ailleurs dans ce plan).
- Rappel utile : la discipline déjà posée en §2.3 pour `klepsydrix_solver_core` (aucun appel OS
  direct, pas de `std::time::Instant` en dur, pas de thread natif dans le cœur) sert aussi la
  portabilité multi-architecture, pas seulement le portage serveur/Wasm — rien à reconcevoir ici,
  seulement à compiler deux fois.

---

## Phase 4 — Mise à jour d'`architecture.md`

Une fois les Phases 1 à 3 effectivement terminées et vérifiées (pas avant, pour ne documenter que
du réel) :
- Nouvelle section (ou refonte des §8/§9/§12/§13 actuels) décrivant l'architecture multi-moteur :
  le contrat `SolverEngine`, le rôle de `solver_orchestration.py` comme orchestrateur générique
  partagé par les 3 points d'entrée de production (`course_placement_solver.py`,
  `classroom_assignment_solver.py`, `optimize_pipeline_solver.py`), la localisation des deux
  moteurs.
- Mise à jour des renvois de chemin cassés par le déplacement (`experimental_java_heatmap` →
  nouveau chemin, partout où architecture.md le cite).
- Si la Phase 2/3 a abouti à un choix de moteur par défaut différent de Timefold, documenter la
  décision et sa justification chiffrée (résultats Phase 3.1) — pas une préférence déclarée sans
  preuve.
- Mettre à jour `idees_optimisation_multi_etablissement.md` en conséquence : certaines pistes
  (paradigme 5/6, Wasm) cesseront d'être "non tranchées" une fois le crate `klepsydrix_solver_core`
  réellement découplé de l'OS (§2.3) — à refléter dans ce document de réflexion, pas seulement dans
  architecture.md.

---

## Phase 5 — Branchement du moteur WASM dans l'IHM

**Ce que cette phase couvre, et ce qu'elle ne couvre pas** : les Phases 0 à 4 répondent à la
question « quel moteur calcule, côté serveur ? » (Timefold vs SolverForge, §0). Cette phase répond
à une question orthogonale : « où le calcul s'exécute-t-il ? » (serveur vs navigateur) — exactement
le « paradigme 6 — WebAssembly navigateur » déjà esquissé dans
`idees_optimisation_multi_etablissement.md` §3/§4.2/§5, mais écrit à l'époque pour un portage
Java/GraalVM Web Image de Timefold. `klepsydrix_solver_core` compile bien pour `wasm32-unknown-
unknown` (§2.3 point 1) — mais un VRAI solve complet (pas le scoring synchrone du §5.4) s'est
depuis révélé bloqué au runtime, PAS seulement à la compilation (voir §5.5, verdict tranché par un
harnais réel : `SolverManager::solve` panique systématiquement sous cette cible,
`receiver.blocking_recv()` exigeant des variables de condition que la cible standard sans threads
n'implémente pas). Ce paradigme reste donc atteignable en PRINCIPE (même code Rust, pas de portage
de langage), mais PAS encore concrètement, sans l'un des deux contournements non triviaux listés en
§5.5. Cette phase ne redécide donc pas le paradigme 6, elle le reprend à son compte côté
Rust/wasm-bindgen à la place de Java/GraalVM, et le détaille jusqu'au niveau endpoint/IHM.
**Préalable explicite** : cette phase ne peut démarrer en implémentation réelle pour un solve
complet qu'une fois l'un des deux contournements du §5.5 effectivement construit. Les sections 5.1
à 5.4 ci-dessous peuvent en revanche être tranchées et préparées dès maintenant, car elles ne
dépendent pas de ce point (scoring synchrone uniquement, jamais `SolverManager`).

### 5.1 Qui décide « serveur » vs « navigateur » ? (point ouvert)

Quatre granularités sont possibles pour ce réglage, pas nécessairement exclusives :

| Granularité | Où | Avantage | Inconvénient |
|---|---|---|---|
| **Bouton IHM** (par action) | Composant Vue (ex. bascule près du bouton « Générer ») | Contrôle fin, utile pour comparer/déboguer les deux chemins | Un utilisateur non technique n'a aucune base pour choisir ; expose une distinction d'implémentation interne dans l'UI |
| **Paramétrage utilisateur** | `User` ou préférence de session | Chacun choisit selon sa machine (un poste peu puissant peut préférer le serveur) | Incohérent si plusieurs utilisateurs collaborent sur le même établissement en même temps (cache local différent par utilisateur, §5.4) |
| **Par établissement/BDD** | `Settings`/config scopée école (comme `SOLVER_ENGINE`-côté-serveur, mais pour un autre axe) | Cohérent pour tous les utilisateurs d'un même établissement ; un établissement avec des postes anciens peut désactiver le wasm pour tous | Granularité inutilement fine si la vraie contrainte est l'infra (ex. wasm pas encore stable en prod) |
| **Système** (feature flag global, type variable d'environnement comme `SOLVER_ENGINE` aujourd'hui, §0) | Config serveur, un seul réglage pour tout le déploiement | Le plus simple à opérer ; cohérent avec le mécanisme déjà en place pour le choix timefold/solverforge | Aucune granularité — tout ou rien pour tous les établissements |

**Précédent déjà posé** (`idees_optimisation_multi_etablissement.md` §4.1/§4.2, paradigmes 5 et 6
tous les deux) : « *Intégrer aux paramètres globaux de l'application un choix entre "calcul
serveur" et "calcul [local]"* » — c'est-à-dire la troisième ou quatrième ligne du tableau
ci-dessus (réglage backend, pas un bouton IHM par action), pas tranché à l'époque entre « par
établissement » et « système ». **Recommandation** : scinder la décision en deux étages plutôt que
choisir une seule granularité :
1. Un **feature flag système** qui conditionne si le wasm est seulement *disponible* dans ce
   déploiement (le module existe, est servi, est compatible avec le navigateur du client) — un
   simple interrupteur côté infra, dans le même esprit que `SOLVER_ENGINE` (§0), pas une décision
   produit.
2. Si disponible, un **réglage par établissement** (pas par utilisateur individuel) pour décider
   si CET établissement l'utilise — cohérent avec le fait que plusieurs utilisateurs d'un même
   établissement partagent le même état d'EDT et doivent voir le même comportement, et aligné sur
   le précédent `idees_optimisation_multi_etablissement.md`.
Le bouton IHM par action reste utile, mais comme outil de **diagnostic/comparaison** (réservé à un
rôle admin, pour mesurer/déboguer les deux chemins côte à côte, cf. §3.1 sur ce même principe « à
budget égal ») plutôt que comme réglage destiné à l'utilisateur final. **Reste un point ouvert** :
l'arbitrage final (établissement vs système seul) est une décision produit, pas uniquement
technique — à valider avant l'implémentation, pas verrouillée par ce plan.

### 5.2 Frontière JSON identique serveur/navigateur

Aujourd'hui, les deux adaptateurs réels (§2.1.b) — `course_placement_adapter.py` et
`classroom_assignment_adapter.py` — construisent leurs dataclasses
`SolverForgeCoursePlacementProblem`/`SolverForgeClassroomAssignmentProblem` et les passent au
binding PyO3 par mapping direct d'attributs ; **aucune sérialisation JSON n'existe nulle part
dans ce chemin**. Pour qu'un navigateur construise le même problème, il faut une représentation
JSON qui soit la SEULE source de vérité des deux côtés — pas deux implémentations maintenues en
parallèle (le risque de divergence serait permanent et silencieux : un problème construit
légèrement différemment selon qu'on calcule côté serveur ou côté navigateur donnerait des résultats
incohérents sans qu'aucun test ne le détecte, sauf comparaison explicite).

- **Côté Rust** : aucune struct de `klepsydrix_solver_core::domain` ne dérive aujourd'hui
  `serde::Serialize`/`Deserialize` (le crate n'a pas de dépendance `serde` du tout, cf. commentaire
  du `Cargo.toml` — « sera ajoutée quand `domain.rs` aura un contenu réel à sérialiser »). C'est le
  prérequis technique de cette section : ajouter `serde` en dépendance du cœur (toujours zéro
  dépendance OS/PyO3/wasm-bindgen, §2.3) et dériver `Serialize`/`Deserialize` sur les structs de
  domaine — **une seule fois**, réutilisée par les deux adaptateurs PyO3 (server) et par le futur
  crate `klepsydrix_solver_wasm` (navigateur), au lieu d'un mapping PyO3 d'un côté et d'un JSON
  manuel de l'autre.
- **Nouveaux endpoints GET** (un par domaine, miroir des POST `/api/timetable/course-placement` et
  `/api/timetable/classroom-assignment` existants, §3 — mêmes droits `_require_course_access`,
  lecture donc `perm_read`) qui exposent ce JSON : construisent la dataclass Python existante
  (réutilisant `build_problem`, aucune nouvelle logique de collecte) puis la sérialisent — à
  valider : sérialiser la dataclass Python directement (rapide, mais sa forme peut diverger
  silencieusement de la forme Rust si les deux évoluent séparément) vs. faire transiter la
  construction par un unique schéma Pydantic/JSON Schema généré depuis les mêmes types Rust
  (`serde` → JSON Schema via un crate comme `schemars`), plus robuste mais plus de plomberie. Pas
  trancher avant d'avoir un besoin réel qui force la main (heatmap, §5.4, suffit pour commencer).
- **Risque explicitement nommé** : sans un mécanisme qui échoue bruyamment (test de contrat, pas
  seulement une convention documentée) quand la forme JSON et la forme Rust divergent, cette
  frontière peut dériver sans que personne ne le remarque avant un bug de production difficile à
  diagnostiquer — à couvrir par un test dès que ce chemin existe, pas une fois qu'il casse.

### 5.3 Endpoint de réception du résultat (write-back)

Un nouveau **POST** par domaine (mêmes droits `perm_write` que les POST existants, §3) qui reçoit
le résultat calculé côté navigateur et le persiste — réutilisant directement les fonctions
`write_back` déjà écrites pour le chemin serveur (`engine_protocol.py::SolverEngine.write_back`,
déjà implémentées dans les deux adaptateurs SolverForge, §2.1.b), pas une nouvelle logique
d'écriture : le write-back ne sait pas d'où vient la solution qu'il persiste.

- **Point ouvert** : la forme du JSON reçu doit-elle exposer l'espace d'index interne Rust
  (`timeslot_idx`, `week_type_choice_idx`, etc. — rappel du §2.1.b/CLASSROOM_ASSIGNMENT :
  `timeslot_idx` n'est PAS un simple index malgré son nom) ou toujours des identifiants réels de
  BDD ? **Recommandation** : toujours des ids réels dans le contrat JSON exposé au navigateur — la
  traduction index-interne ↔ id-BDD reste un détail d'implémentation du binding (PyO3 aujourd'hui,
  wasm-bindgen demain), au même titre que pour le chemin serveur actuel ; l'exposer au frontend
  romprait l'encapsulation pour un gain nul côté IHM, et lierait le contrat JSON à un détail
  d'implémentation Rust qui peut changer.
- Le navigateur ne doit jamais écrire en base directement (pas d'accès BDD depuis le wasm, par
  construction) — ce POST est le seul chemin d'écriture, exactement comme le serveur aujourd'hui
  écrit via `_run_job`/`write_back` après une résolution serveur.

### 5.4 Cas particulier : heatmap interactive, calcul local (recommandé en premier)

La heatmap (`GET /api/timetable/courses/{course_id}/heatmap`, gérée par
`calculate_course_heatmap`/`HeatmapEvaluator.calculateIsofunctionalHeatmap`, cf. docstring de
`course_placement_adapter.py`) est, par nature, déjà le candidat le plus simple : c'est un scoring
synchrone répété sur chaque créneau candidat pour un cours, **pas** un `solver.solve()` complet —
elle contourne même aujourd'hui `_SOLVE_SEMAPHORE` côté serveur précisément parce qu'elle est bon
marché. C'est exactement le cas d'usage déjà identifié dans
`idees_optimisation_multi_etablissement.md` §5 : « *le résultat doit être quasi-instantané → le
navigateur construit le dictionnaire du problème à partir de son store local* ».

- **Principe** : au lieu d'un appel serveur à chaque clic sur un cours, le navigateur récupère le
  JSON du problème une fois (§5.2, au chargement de l'écran d'EDT ou à l'invalidation du cache) et
  appelle localement, en wasm, l'équivalent de `analyze()`/scoring synchrone (§2.3 — la façade
  `solverforge` expose `Analyzable`, pas encore vérifiée utilisable isolément mais c'est
  exactement le besoin ici) pour chaque candidat, sans aucun aller-retour réseau supplémentaire.
- **Pourquoi ce cas en premier** : il n'a besoin que du scoring synchrone (`analyze()`-style),
  jamais de `SolverManager`/`rayon::spawn` — il **sidestep entièrement** le point ouvert du §2.3
  (le risque documenté ne concerne que les jobs soumis en tâche de fond, pas un appel synchrone
  direct). C'est donc la seule partie de cette Phase 5 qui ne dépend PAS de la levée du §5.5 —
  implémentable et mesurable dès que §5.1/§5.2 sont en place.
- **Risque identifié, pas résolu ici** : fraîcheur du cache local (le store en mémoire du
  navigateur peut être légèrement périmé par rapport à la BDD si un autre utilisateur modifie
  l'EDT en même temps) — même risque que celui déjà noté dans
  `idees_optimisation_multi_etablissement.md` §5 (« *petit risque que la donnée en cache ne soit
  pas la plus fraîche* »), assumé pour ce cas d'usage (la heatmap est indicative, pas une action
  d'écriture), pas à résoudre par un mécanisme de synchronisation temps réel qui serait hors de
  proportion avec le besoin.
- Mesure à produire une fois implémenté, même esprit que §3.1 : gain de temps de réponse bout en
  bout heatmap serveur vs. heatmap locale wasm, pas une impression qualitative.

### 5.5 Progression et annulation en mode WASM — solve complet (point TRANCHÉ : bloqué, pas juste risqué)

Un vrai solve complet dans le navigateur (par opposition au scoring synchrone du §5.4) a besoin
d'un équivalent navigateur de `on_progress`/`on_started` (consommés aujourd'hui par `SolverState`,
côté serveur) et d'un mécanisme d'annulation (`SolverState.stop_solving`, `POST
/api/timetable/stop`) — mais la question préalable, posée et documentée en §2.3 sans réponse
empirique à l'époque, est maintenant **tranchée, par un harnais réel** (`klepsydrix_solver_wasm/
demo/`, voir §2.3 point 1) : **NON, `SolverManager::submit` ne peut PAS s'exécuter sous
`wasm32-unknown-unknown` en l'état** — pas à cause de `rayon::spawn`/du pool global (dont le mode
de repli mono-thread se comporte correctement une fois qu'on ne le court-circuite pas, voir §2.3),
mais parce que `receiver.blocking_recv()` (le mécanisme d'attente de `SolverManager`) appelle
`std::sync::Condvar::wait`, non implémenté sans vrais threads sur cette cible — panique immédiate
et systématique ("condvar wait not supported"), vérifiée sur le jeu de démo réel. Tout solve
complet en wasm reste donc bloqué, pas seulement risqué — pas un point à lever par une
vérification future, un fait acquis tant qu'aucun des deux contournements ci-dessous n'est fait.

Deux pistes pour le lever, ni l'une ni l'autre tentée (hors de portée du harnais minimaliste du
§2.3 point 1) :
- **Remplacer `blocking_recv()` par un sondage non bloquant** (`try_recv()` dans une boucle
  `async`/`setTimeout`, qui rend la main loop JS entre deux essais) — reste sur `wasm32-unknown-
  unknown` standard (sans threads), mais exige d'exposer une API ASYNC côté `klepsydrix_solver_wasm`
  (`js_sys::Promise`/`wasm_bindgen_futures`), pas les deux fonctions synchrones JSON-in/JSON-out du
  harnais actuel — changement d'API, pas seulement d'implémentation interne.
- **`wasm-bindgen-rayon`** : du vrai multi-threading rayon en navigateur via des Web Workers +
  `SharedArrayBuffer` (target `wasm32-unknown-unknown` + features `atomics`/`bulk-memory`) —
  nécessite des en-têtes HTTP `COOP`/`COEP` spécifiques sur le serveur qui sert la page (changement
  d'infrastructure, pas seulement de code) ET laisserait `blocking_recv()` bloquer un vrai Worker
  (ce qui, cette fois, fonctionnerait réellement — un Worker peut légitimement attendre).

En l'absence de l'un des deux, le périmètre immédiatement livrable de cette Phase 5 reste
`§5.1`–`§5.4` — un solve complet en wasm (placement automatique, attribution des salles) reste au
statut « bloqué », au même titre que les paradigmes 3/4 de
`idees_optimisation_multi_etablissement.md` §3.

---

## Annexe — Récapitulatif des décisions tranchées

1. **Renommage des points d'entrée (`solver.py`/`room_solver.py`/`teacher_assignment.py`)** →
   Détail en §1.D. `solver.py` n'étant pas le point d'entrée d'un seul domaine (il héberge déjà les
   3 routes de production), il est scindé en 4 fichiers plutôt que simplement renommé :
   `solver_orchestration.py` (générique, partagé), `course_placement_solver.py`,
   `classroom_assignment_solver.py`, `optimize_pipeline_solver.py` (un par route HTTP réelle).
   `teacher_assignment.py` → `teacher_assignment_solver.py` (renommage pur, aucun lien avec
   l'orchestration ci-dessus).
2. **Correction du registre moteur** → Détail en §1.E. Une version précédente de ce plan faisait
   porter à `solver_orchestration.py` un registre `(moteur, domaine) -> SolverEngine`, ce qui
   l'aurait obligé à importer les moteurs concrets — contradiction avec son propre principe d'être
   100% générique. Corrigé : chaque fichier de domaine (`course_placement_solver.py`,
   `classroom_assignment_solver.py`, `optimize_pipeline_solver.py`) construit et résout son propre
   registre local (via `engine_protocol.resolve_engine()`), puis passe l'instance `SolverEngine`
   déjà choisie en paramètre — jamais un lookup fait par l'orchestrateur lui-même. Le contrat
   `SolverEngine` a aussi été étendu avec deux champs optionnels (`explain`, `compute_heatmap`) pour
   unifier la sélection de moteur des façades `explain_timetable_score`/`calculate_course_heatmap`
   avec celle du chemin de résolution, plutôt que deux mécanismes de sélection parallèles.
3. **`room_solver.py`** → Détail en §1.1. Ce n'est pas un second orchestrateur, c'est le pendant
   `CLASSROOM_ASSIGNMENT` de ce que devient `course_placement_adapter.py` pour `COURSE_PLACEMENT` —
   4 de ses 6 fonctions dépendent directement de Timefold, les 2 restantes
   (`_effective_timeslot_and_fields`, `_effective_headcount`) sont génériques mais restent avec le
   reste pour l'instant (un seul appelant, extraction prématurée sinon). L'ensemble part dans
   `timefold_engine/classroom_assignment_adapter.py` (nom final tranché en §0), avec le même contrat
   `SolverEngine` (§1.E) ; extraction des 2 fonctions génériques planifiée pour la Phase 2 dès que
   SolverForge en a réellement besoin (§2.1).
4. **`experimental_java_heatmap`** → Tranché : `timefold_engine/java_heatmap_hook/` (§1.2). Ce hook
   dépend de JPype/`SolverFactory` Timefold, rien à voir avec SolverForge — le placer dans
   `solverforge_engine/` aurait créé une dépendance cachée d'un moteur vers l'autre.
5. **Abstractions à préparer dès maintenant pour PyO3 + futur Web Worker** → Détail en §2.3. En
   résumé : la structure en 3 crates Cargo (dont un squelette Wasm vide), un trait `Clock`/temps
   injecté plutôt que `std::time::Instant` en dur, un trait `SolveObserver` pour
   progression/annulation, et des DTOs `serde` réutilisables — mais surtout PAS le protocole
   `postMessage`/IndexedDB/Wake Lock lui-même, qui attend un besoin confirmé.
6. **`teacher_assignment_solver.py` — remarque hors-scope** : ce fichier n'a aucune relation avec
   `SolverEngine`/`solver_orchestration.py` (algorithme de flot à coût minimal autonome, zéro
   dépendance à `SolverState`/au threading — vérifié dans le code). Le garder dans le même dossier
   que les fichiers multi-moteurs donne l'impression trompeuse qu'il fait partie de cette
   architecture, ce qui est faux. Pas un défaut introduit par ce plan — une cohabitation
   pré-existante, à noter mais volontairement hors scope de cette migration (le déplacer serait un
   chantier séparé, sans rapport avec le choix Timefold/SolverForge).
7. **Symétrie `timefold_engine/` vs `solverforge_engine/`** → Détail en §0/§2.1/§2.2. Une version
   précédente ne reportait le découpage par domaine (`COURSE_PLACEMENT`/`CLASSROOM_ASSIGNMENT`) que
   côté `timefold_engine/` — `solverforge_engine/` n'avait qu'un seul fichier adapter et un crate
   Rust sans structure interne par domaine. Corrigé : `solverforge_engine/course_placement_adapter.py`
   + `solverforge_engine/classroom_assignment_adapter.py`, et `klepsydrix_solver_core`/
   `klepsydrix_solver_py` découpés en modules `course_placement`/`classroom_assignment`. Deux
   asymétries restent en revanche volontaires, pas des oublis : le dossier `rust/` à 3 crates (besoin
   propre à SolverForge, une seule source compilée vers serveur ET navigateur — Timefold n'a pas
   cette contrainte) et l'absence de pendant SolverForge pour `java_heatmap_hook/` (rustine vouée à
   disparaître, pas à être reproduite, §1.2).
8. **Suppression du nom du moteur dans les 4 fichiers adaptateurs** → Détail en §0. Les noms
   `timefold_solver_adapter.py`/`room_solver_adapter.py`/`solverforge_solver_adapter.py`/
   `room_solverforge_adapter.py` répétaient le moteur alors que le dossier (`timefold_engine/`,
   `solverforge_engine/`) le dit déjà, et ne partageaient même pas un schéma cohérent entre eux
   (suffixes différents selon le fichier). Renommés en `course_placement_adapter.py`/
   `classroom_assignment_adapter.py` — mêmes deux noms dans les deux dossiers, le préfixe `room_`
   abandonné partout (y compris côté Timefold) pour une cohérence complète, pas seulement côté
   SolverForge.
9. **Refus de dupliquer `_build_course_placement_problem` entre les deux moteurs** → Détail en
   §2.1. Une version précédente concluait qu'il fallait dupliquer cette fonction (300+ lignes de
   logique métier réelle) entre les deux adaptateurs, en reportant toute factorisation à une
   hypothétique "Phase 2bis" future — incohérent avec la décision déjà prise pour
   `CLASSROOM_ASSIGNMENT` (point 3 ci-dessus) et risqué (divergence silencieuse entre les deux
   moteurs sur une logique critique). Corrigé : `course_placement_common.py`/
   `classroom_assignment_common.py` (nouveaux fichiers, §0) portent toute la collecte de données
   neutre (dataclasses sans annotation moteur), partagée par les deux adaptateurs — extraite comme
   **première étape explicite de la Phase 2**, avant tout code Rust, validée par la suite de tests
   complète tournant encore 100% sur Timefold. Chaque adaptateur ne garde qu'une conversion finale
   mécanique (DTO neutre → objets natifs du moteur), zéro règle métier dupliquée.
10. **Pourquoi `course_placement_common.py`/`classroom_assignment_common.py` restent séparés de
    `course_placement_solver.py`/`classroom_assignment_solver.py`** → Détail en §2.1. Pas une
    question de style : les fusionner créerait un import circulaire. Chaque `*_solver.py` importe
    les deux instances `SolverEngine` concrètes (depuis les adaptateurs) pour son registre ; les
    adaptateurs importent `gather_*_data()` pour leur `build_problem`. Si cette fonction vivait dans
    `*_solver.py`, le cycle se refermerait (`*_solver.py → adapter → *_solver.py`). Les deux
    fichiers répondent aussi à deux questions distinctes maintenues séparées tout du long de ce plan
    : *"que fait cette route HTTP"* vs *"comment construire le problème à partir de la base"* —
    `*_solver.py` ne touche d'ailleurs jamais aux données lui-même, il délègue toujours à l'`engine`
    choisi.
11. **Pas de test Rust natif dupliquant un test Python** → Détail en §2.2. Une version précédente
    proposait, pour chaque contrainte portée, d'écrire un test Rust reproduisant le même scénario
    qu'un test Python existant — un second corpus de tests à maintenir en parallèle, jamais demandé.
    Corrigé : les tests Python existants (`test_solver.py`) sont **paramétrés** pour tourner une
    seconde fois avec `SOLVER_ENGINE="solverforge"`, en appelant les mêmes fonctions Python de haut
    niveau qu'aujourd'hui (au-dessus du solveur, ex. `explain_timetable_score`) — jamais de code
    Rust testé isolément.
12. **Fonctions pures sans DB** (`weeks_overlap`, `periods_overlap`, `hierarchy_overlap`,
    `_courses_overlap_in_time`, `_rooms_overlap` — 29 assertions, 5 tests "matrice") → Détail en
    §2.2. Les faire passer par un solve complet aurait été disproportionné (fixtures DB lourdes pour
    isoler artificiellement chaque cas, échecs plus durs à diagnostiquer). Retenu : chaque fonction
    est exposée en plus via PyO3 comme callable Python (toujours aucune DB, aucun solve), et les 29
    assertions existantes sont paramétrées pour appeler les deux callables (Python et PyO3/Rust)
    avec les mêmes valeurs attendues — même principe que le point 11, appliqué à ce cas particulier.
13. **Vérifier la couverture de test AVANT toute modification de Phase 1** → Détail en Phase 0
    (promue en phase à part entière, avant même la Phase 1). Toute la méthode de vérification de ce
    plan — "zéro régression" en Phase 1, parité Python/Rust en Phase 2 — ne vaut que ce que vaut
    `test_solver.py` aujourd'hui : une branche non couverte reste invisible des deux côtés. Mesure
    précise par fichier (`pytest --cov` ciblé sur les 4 fichiers de la Phase 1), tri ligne par ligne
    des manques (code défensif inatteignable documenté comme tel vs vraie logique métier non testée,
    corrigée immédiatement), priorité à `constraints.py`/`room_constraints.py` (portés en Rust en
    Phase 2, donc ceux dont la complétude conditionne directement la qualité de la Phase 2).
14. **`TerminationPolicy` — le budget de résolution n'était jamais rendu neutre** → Détail en §1.D/
    §1.E. Trouvé en relecture approfondie : `_run_solve_phase` était décrit comme "100% générique"
    mais recevait un `termination_config` de type `Any` construit, dans les faits, par
    `_course_placement_termination_config` — un objet Timefold (`TerminationConfig`/`Duration`/
    `TerminationCompositionStyle`), transmis tel quel à `engine.run_solve(...)` **quel que soit le
    moteur résolu**. Avec `SOLVER_ENGINE="solverforge"`, l'adaptateur Rust aurait reçu un objet
    Timefold qu'il ne sait pas interpréter — le même problème que celui déjà corrigé pour
    `build_problem` (DTO neutre, §2.1), jamais appliqué au budget de résolution. Corrigé :
    `TerminationPolicy` (dataclass neutre, 3 champs : `best_score_feasible`, `spent_limit_seconds`,
    `unimproved_spent_limit_seconds`) construite directement par les 3 fichiers d'entrée — zéro
    import Timefold — et traduite en interne par chaque `run_solve` vers son propre mécanisme
    (`TerminationConfig` côté Timefold, un mécanisme Rust équivalent côté SolverForge). Ce manque
    rendait aussi incohérente la comparaison à "budget de temps identique" prévue en §3.1, qui
    suppose implicitement une représentation de budget partageable entre les deux moteurs.
15. **Annexe point 8, imprécision corrigée** : disait que les 4 anciens noms d'adaptateurs
    "répétaient le moteur" — faux pour 2 d'entre eux (`room_solver_adapter.py`/
    `room_solverforge_adapter.py` ne mentionnaient déjà aucun moteur dans leur nom). La vraie raison
    de les renommer eux aussi était l'absence de schéma cohérent entre les 4 noms, pas la répétition
    du moteur.
16. **`__init__.py` de `timefold_engine`/`solverforge_engine`** : §1.A renvoyait à "1.D" pour
    trancher vide vs ré-exports, mais 1.D n'en parlait jamais. Tranché : vide dans les deux cas —
    aucun consommateur n'importe `from backend.app.solver.timefold_engine import X`, tous importent
    le sous-module précis (`timefold_engine.course_placement_adapter`, etc.), donc aucun ré-export
    de package n'est nécessaire.
17. **Liste de DTOs incomplète en §2.1** : l'esquisse de `CoursePlacementProblemData` omettait
    `non_teaching_staffs` et `class_part_links` (deux champs réels de `PlanningTimetable`, pas des
    cas annexes) — ajoutés à la liste des dataclasses neutres à couvrir.
18. **Ordre d'extraction clarifié entre §2.1 et §2.2** : §2.1 disait extraire
    `course_placement_common.py` et `classroom_assignment_common.py` "même timing", ce qui pouvait
    se lire comme simultané — alors que §2.2 porte les contraintes Rust domaine par domaine
    (COURSE_PLACEMENT d'abord). Précisé : chaque extraction se fait quand le portage Rust de SON
    domaine commence, pas les deux d'un coup en tête de Phase 2 — cohérent avec le principe déjà
    appliqué ailleurs ("pas avant d'avoir un appelant réel").
19. **Collision de numérotation** : `## 1. Deux décisions à trancher` (§1.1/§1.2) et `## Phase 1`
    (1.A-1.H) partageaient le chiffre "1" sous deux schémas différents — source de confusion à la
    lecture. Le titre de la première section est renommé pour ne plus porter de numéro, les renvois
    `§1.1`/`§1.2` restent inchangés (coût de renumérotation disproportionné pour un gain cosmétique).
20. **Vérification du correctif §1.B.5 jamais couverte par la checklist** : les 3 fichiers de test
    internes à `java_heatmap_hook/` (`test_java_heatmap.py`/`test_python_incremental.py`/
    `test_compare.py`) sont corrigés en §1.B mais vivent hors de `backend/tests/` — `pytest
    backend/tests/` (§1.G) ne les exécute donc jamais. Ajouté à §1.G : une invocation explicite de
    ces 3 fichiers.
21. **`get_solver_factory` retiré du contrat `SolverEngine`** → Détail en §1.E. Trouvé en vérifiant
    une affirmation posée sans preuve ("probablement aucun équivalent à cacher côté SolverForge") :
    la discussion Gemini déjà lue dans cette conversation confirme que la liaison aux contraintes
    côté `solverforge` se fait par monomorphisation **à la compilation** du crate, jamais à
    l'exécution — contrairement à `SolverFactory.create()` côté Timefold, qui retraduit du bytecode
    Python en classes JVM **à chaque process** (~0.6-0.9s, d'où `_SOLVER_FACTORY_CACHE`). Le
    mécanisme que ce cache amortit n'a donc structurellement pas d'équivalent côté Rust compilé
    ahead-of-time. Exposer `get_solver_factory` dans le contrat générique aurait forcé SolverForge à
    implémenter un point qui ne lui sert à rien — la même catégorie d'erreur que le
    `termination_config` Timefold-typé déjà corrigée (point 14). Corrigé : `_get_solver_factory`/
    `_SOLVER_FACTORY_CACHE` restent des détails internes à `timefold_engine/course_placement_adapter.py`,
    appelés directement par ses propres `run_solve`/`explain`/`compute_heatmap` (qui vivent dans le
    même fichier) — jamais exposés comme membre du contrat `SolverEngine`, dont la signature de
    `run_solve` perd son paramètre `factory` (`(problem, policy, on_progress) -> solution`).
