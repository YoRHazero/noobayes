# Noobuild Architecture & Workflow

Noobuild is a high-performance grid generation and execution tool for Cloudy, built with a **Hybrid Python-Rust Architecture**. Python provides the user-friendly CLI and configuration management, while Rust handles the computationally intensive tasks of grid generation, parallel execution, parsing, and data aggregation.

## CLI Workflow

The typical usage pattern consists of four stages:

1.  **Initialization** (`noobuild init`)
    - Creates a default `config.toml` from a Jinja2 template.
    - Sets up initial parameters for BPASS paths and grid dimensions.

2.  **Build** (`noobuild build`)
    - **Rust Generator**: Reads BPASS binary files and generates thousands of Cloudy input files (`.in`) and SED files (`.sed`) in parallel.
    - **Incremental Build**: Skips generation for files that already exist, allowing for fast resumes.
    - **Optimization**: Uses a `DashMap`-based cache to load BPASS spectral data exactly once per metallicity, preventing memory spikes and I/O application "stampedes".
    - **Output**: Writes a `job_list.toml` manifest containing metadata for all jobs.

3.  **Run** (`noobuild run`)
    - **Rust Runner**: Executes the `cloudy` binary in parallel using a `rayon` thread pool.
    - **Concurrency**: Respects the `n_jobs` configuration to saturate CPU cores efficiently.
    - **Robustness**: Automatically checks for successful completion (looking for "Cloudy ends") and skips already-completed jobs unless `--force` is used.
    - **Progress**: Displays a real-time progress bar via the `indicatif` crate.

4.  **Harvest** (`noobuild harvest`)
    - **Rust Harvester**: parallelly parses thousands of `.cont` output files.
    - **Robust Parser**: Dynamically detects column indices (e.g., finding "total" flux) to handle different Cloudy versions.
    - **Resampler**: Flux-conserving resampling of all spectra onto a common 100,000-point wavelength grid.
    - **HDF5 Output**: Aggregates all data into a single, high-performance `grid.h5` file with a 5D tensor structure `[Hden, Z, U, Age, Wav]`.

## File Responsibilities

| File | Language | Responsibility |
| :--- | :--- | :--- |
| **`noobuild/cli.py`** | Python | Main entry point using `Typer`. Orchestrates the workflow via `GridGenerator`. |
| **`noobuild/generator.py`** | Python | **Public API**. Wraps Rust generator (`GridGenerator` class) and exposes physics helper functions (`calculate_metrics`, `calculate_radius`) for analysis. |
| **`noobuild/config.py`** | Python | Validates `config.toml` and ensures parameters (metallicities, ages) match BPASS standards. |
| **`src/lib.rs`** | Rust | PyO3 module definition. Exposes Rust functions (`generate_grid`, `run_jobs`, `harvest_data`, `calculate_metrics`, `calculate_radius`) to Python. |
| **`src/generator.rs`** | Rust | Core logic for reading BPASS data and rendering Cloudy templates. Implements caching, incremental checks, and shared physics logic. |
| **`src/runner.rs`** | Rust | Manages parallel execution of the `cloudy` executable. Handles process spawning and output capture. |
| **`src/harvester.rs`** | Rust | Collects output data into HDF5. Manages the 5D grid structure and dimension mapping. |
| **`src/parser.rs`** | Rust | Robustly parses Cloudy `.cont` files, handling header variations and dynamic columns. |
| **`src/resampler.rs`** | Rust | Implements flux-conserving spectral resampling to regrid data onto a common axis. |

## Key Technical Features

- **Hybrid Architecture**: Python handles UX and Analysis API; Rust handles CPU-bound Generation, Execution, and Parsing.
- **Parallelism**: Uses `rayon` for data-parallel tasks (generation, execution, parsing), scaling linearly with CPU cores.
- **Memory Safety**: Rust ensures safe concurrent access to shared resources (like the BPASS cache) without the GIL.
- **Physics Exposure**: Core physics logic ($L_{bol}$, $Q(H)$, $r_0$) is implemented in Rust for speed but exposed to Python for easy use in notebooks.
- **Robustness**: The new runner and parser are designed to handle interruptions, file corruptions, and format changes gracefully.
