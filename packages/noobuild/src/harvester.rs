use pyo3::prelude::*;
use rayon::prelude::*;
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use ndarray::{Array1, Array5, s};
use hdf5::File;

use crate::parser;
use crate::resampler;

// --- Data Structures for Manifest ---

#[derive(Debug, Deserialize)]
pub struct JobManifest {
    pub jobs: Vec<JobEntry>,
}

#[derive(Debug, Deserialize)]
pub struct JobEntry {
    pub input_path: String,
    pub output_dir: String,
    pub run_name: String,
    pub metadata: JobMetadata,
}


#[derive(Debug, Deserialize, Clone, Copy)] // Copy for easy key usage
pub struct JobMetadata {
    pub metallicity: f64,
    pub log_age: f64,
    pub log_u: f64,
    pub hden: f64,
}

#[derive(Debug)]
pub struct GridIndices {
    pub z: usize,
    pub age: usize,
    pub u: usize,
    pub hden: usize,
}

// --- Harvester Module ---

#[pyfunction]
pub fn harvest_data(manifest_path: String, output_h5_path: String) -> PyResult<()> {
    // 1. Load Manifest
    let manifest_content = fs::read_to_string(&manifest_path)
        .map_err(|e| PyErr::new::<pyo3::exceptions::PyIOError, _>(format!("Failed to read manifest: {}", e)))?;
    
    let manifest: JobManifest = toml::from_str(&manifest_content)
        .map_err(|e| PyErr::new::<pyo3::exceptions::PyValueError, _>(format!("Failed to parse TOML: {}", e)))?;

    println!("Loaded manifest with {} jobs.", manifest.jobs.len());

    // 2. Discover Grid Dimensions (Unique Sorted Values)
    // We collect all values into Vecs and then sort/dedup.
    
    let mut z_vec = Vec::new();
    let mut age_vec = Vec::new();
    let mut u_vec = Vec::new();
    let mut hden_vec = Vec::new();

    for job in &manifest.jobs {
        z_vec.push(job.metadata.metallicity);
        age_vec.push(job.metadata.log_age);
        u_vec.push(job.metadata.log_u);
        hden_vec.push(job.metadata.hden);
    }

    let coords_z = sorted_unique(z_vec);
    let coords_age = sorted_unique(age_vec);
    let coords_u = sorted_unique(u_vec);
    let coords_hden = sorted_unique(hden_vec);

    println!("Grid Dimensions found:");
    println!("  Z: {} {:?}", coords_z.len(), coords_z);
    println!("  Age: {} (range {:.1} - {:.1})", coords_age.len(), coords_age.first().unwrap_or(&0.0), coords_age.last().unwrap_or(&0.0));
    println!("  U: {} (range {:.1} - {:.1})", coords_u.len(), coords_u.first().unwrap_or(&0.0), coords_u.last().unwrap_or(&0.0));
    println!("  Hden: {} (range {:.1} - {:.1})", coords_hden.len(), coords_hden.first().unwrap_or(&0.0), coords_hden.last().unwrap_or(&0.0));

    // 3. Define Wavelength Grid
    // Standard BPASS: 1 to 100,000 Angstroms, 1A steps.
    // Total 100,000 points.
    // We define bin *edges* for the resampler. 
    // Edges: 0.5, 1.5, ... 100000.5 ??
    // No, usually defined as 1.0, 2.0 ... 
    // If output centers are 1.0, 2.0, 3.0.
    // Edges are 0.5, 1.5, 2.5 ... 100000.5
    // Let's stick to simple integer edges for conservation: 1.0, 2.0 ... 100001.0
    // Then Bin 0 is [1.0, 2.0], Center 1.5?
    // Wait, BPASS centers are integers? 1, 2, 3...
    // If center is 1.0, bin is likely [0.5, 1.5].
    // Let's use edges starting at 0.5.
    // 3. Define Wavelength Grid
    // Standard BPASS: 1 to 100,000 Angstroms, 1A steps.
    let n_wav = 100_000;
    let wav_start = 0.5;
    let wav_step = 1.0;
    let wav_edges = Array1::from_shape_fn(n_wav + 1, |i| wav_start + (i as f64) * wav_step);
    
    // Centers for HDF5 output
    let wav_centers = Array1::from_shape_fn(n_wav, |i| 1.0 + (i as f64) * 1.0);

    // 4. Initialize HDF5 File & Datasets early
    let file = File::create(&output_h5_path).map_err(|e| PyErr::new::<pyo3::exceptions::PyIOError, _>(format!("Failed to create HDF5: {}", e)))?;
    
    // Define Grid Shape: [Hden, Z, U, Age, Wav]
    let shape = [coords_hden.len(), coords_z.len(), coords_u.len(), coords_age.len(), n_wav];
    let ds_grid = file.new_dataset::<f32>().shape(shape).create("grid").unwrap();

    // Write Axes
    let ds_wav = file.new_dataset::<f64>().shape(n_wav).create("wavelengths").unwrap();
    ds_wav.write(wav_centers.view()).unwrap();

    let ds_z = file.new_dataset::<f64>().shape(coords_z.len()).create("metallicities").unwrap();
    ds_z.write(Array1::from(coords_z.clone()).view()).unwrap();

    let ds_age = file.new_dataset::<f64>().shape(coords_age.len()).create("log_ages").unwrap();
    ds_age.write(Array1::from(coords_age.clone()).view()).unwrap();

    let ds_u = file.new_dataset::<f64>().shape(coords_u.len()).create("log_us").unwrap();
    ds_u.write(Array1::from(coords_u.clone()).view()).unwrap();

    let ds_hden = file.new_dataset::<f64>().shape(coords_hden.len()).create("hdens").unwrap();
    ds_hden.write(Array1::from(coords_hden.clone()).view()).unwrap();

    // Attributes
    let attr = file.new_attr::<hdf5::types::VarLenUnicode>().create("units").unwrap();
    let unit_str: hdf5::types::VarLenUnicode = "Angstroms, erg/s/Hz/cm2 (Cloudy default)".parse().unwrap();
    attr.write_scalar(&unit_str).unwrap();

    // Stellar Mass Attribute (BPASS Standard)
    let attr_mass = file.new_attr::<f64>().create("initial_mass_solar").unwrap();
    attr_mass.write_scalar(&1.0e6).unwrap();

    // 5. Chunked Processing (Iterate over Hden and Z)
    // Create HashMaps for fast lookup of inner dimensions
    let age_map: HashMap<String, usize> = coords_age.iter().enumerate().map(|(i, v)| (format!("{:.5}", v), i)).collect();
    let u_map: HashMap<String, usize> = coords_u.iter().enumerate().map(|(i, v)| (format!("{:.5}", v), i)).collect();
    
    let total_chunks = coords_hden.len() * coords_z.len();
    let mut chunk_count = 0;

    println!("Starting chunked processing ({} chunks)...", total_chunks);

    for (hden_idx, &hden_val) in coords_hden.iter().enumerate() {
        for (z_idx, &z_val) in coords_z.iter().enumerate() {
            chunk_count += 1;
            println!("Processing Chunk {}/{}: Hden={:.2}, Z={:.4}", chunk_count, total_chunks, hden_val, z_val);

            // Filter jobs for this chunk
            // Use string comparison for float stability
            let h_key = format!("{:.5}", hden_val);
            let z_key = format!("{:.5}", z_val);
            
            let chunk_jobs: Vec<&JobEntry> = manifest.jobs.iter().filter(|j| {
                format!("{:.5}", j.metadata.hden) == h_key &&
                format!("{:.5}", j.metadata.metallicity) == z_key
            }).collect();

            if chunk_jobs.is_empty() {
                continue; 
            }

            // Parallel Process Chunk
            // Return: (u_idx, age_idx, spectrum)
            let results: Vec<Option<(usize, usize, Array1<f64>)>> = chunk_jobs.par_iter().map(|job| {
                let path = Path::new(&job.output_dir).join(format!("{}.cont", job.run_name));
                
                if !path.exists() {
                     // Warn only once?
                     return None;
                }

                // Parse
                let (wav, flux) = parser::parse_cloudy_output(&path).ok()?;
                
                // Resample
                let resampled = resampler::flux_conserving_resample(wav, flux, &wav_edges).ok()?;

                // Map Indices
                let idx_u = *u_map.get(&format!("{:.5}", job.metadata.log_u))?;
                let idx_age = *age_map.get(&format!("{:.5}", job.metadata.log_age))?;

                Some((idx_u, idx_age, resampled))
            }).collect();

            // Assemble Chunk Grid: [U, Age, Wav]
            let chunk_shape = [coords_u.len(), coords_age.len(), n_wav];
            let mut chunk_grid = Array5::<f32>::zeros([1, 1, coords_u.len(), coords_age.len(), n_wav]); 
            // Actually, slice write expects matching dimensions. 
            // grid.slice_mut(s![h, z, .., .., ..]) has shape [U, Age, Wav].
            // So we need Array3.
            let mut slice_grid = ndarray::Array3::<f32>::zeros((coords_u.len(), coords_age.len(), n_wav));

            for res in results {
                if let Some((u_i, age_i, spec)) = res {
                    let mut target = slice_grid.slice_mut(s![u_i, age_i, ..]);
                    target.assign(&spec.mapv(|x| x as f32));
                }
            }

            // Write Slice to HDF5
            // s![hden_idx, z_idx, .., .., ..]
            ds_grid.write_slice(&slice_grid, s![hden_idx, z_idx, .., .., ..])
                .map_err(|e| PyErr::new::<pyo3::exceptions::PyIOError, _>(format!("Failed to write chunk: {}", e)))?;
        }
    }

    println!("Written data to {}", output_h5_path);

    Ok(())
}

// Helper to sort and unique floats
fn sorted_unique(mut vec: Vec<f64>) -> Vec<f64> {
    vec.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    vec.dedup();
    vec
}
