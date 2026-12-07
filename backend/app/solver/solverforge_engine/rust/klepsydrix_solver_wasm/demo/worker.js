// Worker dédié (pas le thread principal) : si `SolverManager::solve`/`rayon::spawn` ne s'exécute
// jamais sous wasm32-unknown-unknown (réserve documentée, plan_migration_multi_solver.md §2.3
// point 1), l'appel bloque indéfiniment (`receiver.blocking_recv()`, voir lib.rs) — isolé ici, ce
// blocage ne gèle que ce Worker, jamais la page.
import init, { solve_course_placement, solve_classroom_assignment } from "./pkg/klepsydrix_solver_wasm.js";

let ready = init();

self.onmessage = async (event) => {
  const { domain, json } = event.data;
  try {
    await ready;
    const fn = domain === "course_placement" ? solve_course_placement : solve_classroom_assignment;
    const result = fn(json);
    self.postMessage({ ok: true, result });
  } catch (error) {
    self.postMessage({ ok: false, error: String(error && error.message ? error.message : error) });
  }
};
