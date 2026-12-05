//! `#[pyfunction]` appelées par `solverforge_engine/classroom_assignment_adapter.py` (futur) et,
//! pour l'instant, directement par les tests paramétrés de `test_solver.py` — voir
//! `course_placement.rs` pour le détail de la démarche.

use pyo3::prelude::*;

#[pyfunction]
#[allow(clippy::too_many_arguments)]
fn rooms_overlap(
    day1: i64, week1: &str, period1: i64, start1: i64, dur1: i64,
    day2: i64, week2: &str, period2: i64, start2: i64, dur2: i64,
) -> bool {
    klepsydrix_solver_core::classroom_assignment::rooms_overlap(
        day1, week1, period1, start1, dur1, day2, week2, period2, start2, dur2,
    )
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(rooms_overlap, m)?)?;
    Ok(())
}
