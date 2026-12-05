//! Adaptateur serveur PyO3/Maturin (plan_migration_multi_solver.md §2.3) — relaie vers
//! `klepsydrix_solver_core`, zéro logique métier ici : chaque fonction exposée appelle
//! directement son équivalent du cœur.

use pyo3::prelude::*;

mod classroom_assignment;
mod course_placement;

#[pymodule]
fn klepsydrix_solver_py(m: &Bound<'_, PyModule>) -> PyResult<()> {
    course_placement::register(m)?;
    classroom_assignment::register(m)?;
    Ok(())
}
