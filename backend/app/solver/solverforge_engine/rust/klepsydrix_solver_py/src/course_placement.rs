//! `#[pyfunction]` appelées par `solverforge_engine/course_placement_adapter.py` (futur) et, pour
//! l'instant, directement par les tests paramétrés de `test_solver.py` (plan_migration_multi_solver.md
//! §2.2 point 2, "cas particulier" des fonctions pures sans DB) — zéro logique ici, relais direct
//! vers `klepsydrix_solver_core::course_placement`.

use pyo3::prelude::*;

#[pyfunction]
fn weeks_overlap(w1: &str, w2: &str) -> bool {
    klepsydrix_solver_core::course_placement::weeks_overlap(w1, w2)
}

#[pyfunction]
fn periods_overlap(mask_a: i64, mask_b: i64) -> bool {
    klepsydrix_solver_core::course_placement::periods_overlap(mask_a, mask_b)
}

#[pyfunction]
#[pyo3(signature = (c1_id, c1_parent_id, c2_id, c2_parent_id))]
fn hierarchy_overlap(c1_id: i64, c1_parent_id: Option<i64>, c2_id: i64, c2_parent_id: Option<i64>) -> bool {
    klepsydrix_solver_core::course_placement::hierarchy_overlap(c1_id, c1_parent_id, c2_id, c2_parent_id)
}

#[pyfunction]
#[pyo3(signature = (c1_start, c1_duration, c2_start, c2_duration))]
fn courses_overlap_in_time(c1_start: Option<i64>, c1_duration: i64, c2_start: Option<i64>, c2_duration: i64) -> bool {
    klepsydrix_solver_core::course_placement::courses_overlap_in_time(c1_start, c1_duration, c2_start, c2_duration)
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(weeks_overlap, m)?)?;
    m.add_function(wrap_pyfunction!(periods_overlap, m)?)?;
    m.add_function(wrap_pyfunction!(hierarchy_overlap, m)?)?;
    m.add_function(wrap_pyfunction!(courses_overlap_in_time, m)?)?;
    Ok(())
}
