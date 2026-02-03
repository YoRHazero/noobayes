use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::process::Command;

use pyo3::prelude::*;
use rayon::prelude::*;
use indicatif::{ProgressBar, ProgressStyle};
use anyhow::{Result, anyhow};

// Reuse struct definitions from harvester
use crate::harvester::JobManifest;

fn is_job_complete(out_path: &Path) -> bool {
    if !out_path.exists() {
        return false;
    }

    // Check associated .cont file (assumed to be same base name with .cont extension)
    // Cloudy output is like "run.out", continuum is "run.cont"
    // out_path is .../run.out
    let cont_path = out_path.with_extension("cont");
    if !cont_path.exists() {
        return false;
    }
    
    if let Ok(meta) = fs::metadata(&cont_path) {
        if meta.len() == 0 { return false; }
    } else {
        return false;
    }

    // Check for success marker in last 2KB
    let file_res = fs::File::open(out_path);
    if file_res.is_err() { return false; }
    let mut file = file_res.unwrap();

    let len = match file.metadata() {
        Ok(m) => m.len(),
        Err(_) => return false,
    };

    if len == 0 { return false; }

    let seek_pos = if len > 2048 { len - 2048 } else { 0 };
    if file.seek(SeekFrom::Start(seek_pos)).is_err() { return false; }

    let mut buffer = Vec::new(); // Read into bytes first
    if file.read_to_end(&mut buffer).is_err() { return false; }
    
    let tail = String::from_utf8_lossy(&buffer);
    tail.contains("Cloudy ends")
}

fn run_single_job(
    input_path: &Path, 
    output_dir: &Path, 
    run_name: &str, 
    cloudy_exe: &str
) -> Result<()> {
    // Determine output file path
    let output_file = output_dir.join(format!("{}.out", run_name));
    
    // Copy SED if exists
    // The previous python code assumed sed file is in input directory with same basename
    let sed_src = input_path.with_extension("sed");
    if sed_src.exists() {
        let sed_dst = output_dir.join(sed_src.file_name().unwrap());
        // Copy only if source and dest are different
        if sed_src != sed_dst {
            fs::copy(&sed_src, &sed_dst)?;
        }
    }

    // Prepare File Handles for Redirection
    let stdin_file = fs::File::open(input_path)?;
    let stdout_file = fs::File::create(&output_file)?;

    // Run Cloudy
    // CWD must be output_dir
    let status = Command::new(cloudy_exe)
        .current_dir(output_dir)
        .stdin(stdin_file)
        .stdout(stdout_file)
        .status()?;

    if !status.success() {
        return Err(anyhow!("Cloudy exited with status: {}", status));
    }

    Ok(())
}

#[pyfunction]
pub fn run_jobs(py: Python, manifest_path: String, cloudy_exe: String, n_jobs: usize, force: bool) -> PyResult<Vec<(bool, String)>> {
    // 1. Load Manifest
    let manifest_content = fs::read_to_string(&manifest_path)
        .map_err(|e| PyErr::new::<pyo3::exceptions::PyIOError, _>(format!("Failed to read manifest: {}", e)))?;
    
    let manifest: JobManifest = toml::from_str(&manifest_content)
        .map_err(|e| PyErr::new::<pyo3::exceptions::PyValueError, _>(format!("Failed to parse TOML: {}", e)))?;

    let jobs = manifest.jobs;
    let total_jobs = jobs.len();
    
    println!("Found {} jobs in manifest.", total_jobs);

    // 2. Identify Jobs to Run (Skip completed unless force is true)
    println!("Checking completion status...");
    
    let jobs_to_run: Vec<_> = jobs.into_iter().filter(|job| {
        if force {
            return true;
        }
        let out_dir = Path::new(&job.output_dir);
        let out_file = out_dir.join(format!("{}.out", job.run_name));
        !is_job_complete(&out_file)
    }).collect();

    let num_to_run = jobs_to_run.len();
    let num_skipped = total_jobs - num_to_run;

    println!("Skipping {} completed jobs. Running {} jobs.", num_skipped, num_to_run);

    if num_to_run == 0 {
        return Ok(vec![]);
    }

    // 3. Configure Thread Pool
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(n_jobs)
        .build()
        .map_err(|e| PyErr::new::<pyo3::exceptions::PyRuntimeError, _>(format!("Failed to build thread pool: {}", e)))?;

    // 4. Run Parallel
    // Progress Bar Setup
    let pb = ProgressBar::new(num_to_run as u64);
    pb.set_style(ProgressStyle::default_bar()
        .template("{spinner:.green} [{elapsed_precise}] [{bar:40.cyan/blue}] {pos}/{len} ({eta}) {msg}")
        .unwrap()
        .progress_chars("#>-"));

    // We need to return results to Python. 
    // Since we are running in parallel, we can collect results into a Vec.
    // Because we are inside py.allow_threads, we cannot access Python objects directly.
    // We will collect Rust structs then convert to PyTuples at the end.

    let results: Vec<(bool, String)> = py.detach(|| {
        pool.install(|| {
            jobs_to_run.into_par_iter().map(|job| {
                let input_path = Path::new(&job.input_path); // Manifest has input_path string
                let output_dir = Path::new(&job.output_dir);
                
                // Update PB message (optional, might be too flashy)
                // pb.set_message(format!("Running {}", job.run_name)); 
                
                let res = match run_single_job(input_path, output_dir, &job.run_name, &cloudy_exe) {
                    Ok(_) => {
                         // Double check completion
                         let out_file = output_dir.join(format!("{}.out", job.run_name));
                         if is_job_complete(&out_file) {
                             (true, format!("{}: Success", job.run_name))
                         } else {
                             (false, format!("{}: Failed (Cloudy check failed)", job.run_name))
                         }
                    },
                    Err(e) => (false, format!("{}: Error - {}", job.run_name, e))
                };
                
                pb.inc(1);
                res
            }).collect()
        })
    });

    pb.finish_with_message("Done");
    
    Ok(results)
}
