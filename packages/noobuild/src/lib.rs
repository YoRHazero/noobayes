use pyo3::prelude::*;

pub mod parser;
pub mod resampler;
pub mod harvester;
pub mod generator;
pub mod runner;


// Pyo3 Entry Point
#[pymodule]
fn _noobuild(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(harvester::harvest_data, m)?)?;
    m.add_function(wrap_pyfunction!(generator::generate_grid, m)?)?;
    m.add_function(wrap_pyfunction!(generator::calculate_metrics_py, m)?)?;
    m.add_function(wrap_pyfunction!(generator::calculate_radius_py, m)?)?;
    m.add_function(wrap_pyfunction!(runner::run_jobs, m)?)?;
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    Ok(())
}
