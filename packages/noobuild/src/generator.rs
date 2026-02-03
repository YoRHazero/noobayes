use std::path::{Path, PathBuf};
use std::fs;
use std::io::Write;

use pyo3::prelude::*;
use rayon::prelude::*;
use serde::Serialize;
use tera::{Tera, Context};
use anyhow::{Result, anyhow};

// Physics Constants (CGS)
const C_CM_S: f64 = 2.99792458e10;
const C_ANGSTROM_S: f64 = 2.99792458e18;
const L_SOLAR_ERG_S: f64 = 3.828e33;
const H_ERG_S: f64 = 6.62607015e-27;
const HC_ERG_CM: f64 = H_ERG_S * C_CM_S;
const ANGSTROM_TO_CM: f64 = 1e-8;

#[derive(Serialize)]
struct TemplateData {
    sed_file: String,
    metallicity: f64,
    age: String, // String to format precision
    log_luminosity_solar: String,
    radius_log_cm: String,
    log_u: String,
    density: f64,
    output_name: String,
}

use dashmap::DashMap;
use std::sync::Arc;

struct BPASSReader {
    data_root: PathBuf,
    log_ages: Vec<f64>,
    // Cache: Filename -> Arc<(Wavelengths, Columns of Flux)>
    // Columns are indexed by age_index (0..51)
    // Cache: Filename -> Arc<(Wavelengths, Columns of Flux)>
    // Columns are indexed by age_index (0..51)
    cache: DashMap<String, Arc<(Vec<f64>, Vec<Vec<f64>>)>>,
}

impl BPASSReader {
    fn new(data_root: PathBuf) -> Self {
        // Log ages 6.0 to 11.0, 0.1 step
        let log_ages = (0..=50).map(|i| 6.0 + (i as f64) * 0.1).collect();
        Self { 
            data_root, 
            log_ages,
            cache: DashMap::new(),
        }
    }

    fn load_file(path: &Path) -> Result<Arc<(Vec<f64>, Vec<Vec<f64>>)>> {
        let content = fs::read_to_string(path)?;
        let mut wavelengths = Vec::with_capacity(100000);
        let mut columns: Vec<Vec<f64>> = Vec::new();

        for line in content.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.is_empty() { continue; }
            
            // Initialize column vectors on first valid line
            if columns.is_empty() {
                let n_ages = parts.len().saturating_sub(1);
                for _ in 0..n_ages {
                    columns.push(Vec::with_capacity(100000));
                }
            }

            // Parse Wavelength
            let w: f64 = parts[0].parse()?;
            wavelengths.push(w);

            // Parse Fluxes
            for (col_i, &val_str) in parts.iter().skip(1).enumerate() {
                if col_i < columns.len() {
                    let val: f64 = val_str.parse()?;
                    columns[col_i].push(val);
                }
            }
        }
        Ok(Arc::new((wavelengths, columns)))
    }

    fn get_sed(&self, z_key: &str, age_idx: usize) -> Result<(Vec<f64>, Vec<f64>)> {
        let filename = format!("spectra-bin-imf135_300.C3K.{}.a+00.dat", z_key);
        
        // Use entry API to handle concurrent loading safely
        // If key exists, returns reference. If not, runs closure (holding lock) and inserts.
        // DashMap shards locks, so this is efficient.
        let entry = self.cache.entry(filename.clone()).or_try_insert_with(|| {
             let candidates = vec![
                self.data_root.join(&filename),
                self.data_root.join("bpass").join(&filename),
            ];

            let filepath = candidates.into_iter().find(|p| p.exists())
                .ok_or_else(|| anyhow!("BPASS file {} not found in {:?}", filename, self.data_root))?;
            
            println!("Loading BPASS file: {:?}", filepath.file_name().unwrap());
            Self::load_file(&filepath)
        }).map_err(|e| anyhow!("Failed to load BPASS file: {}", e))?;

        let (wav, cols) = &**entry;
        
        if age_idx < cols.len() {
             Ok((wav.clone(), cols[age_idx].clone()))
        } else {
             Err(anyhow!("Age index {} out of bounds in file {}", age_idx, filename))
        }
    }
}

pub struct GridGenerator {
    tera: Tera,
    input_dir: PathBuf,
    bpass: BPASSReader,
}

impl GridGenerator {
    pub fn new(template_dir: &str, output_dir: &str, bpass_root: &str) -> Result<Self> {
        let template_pattern = Path::new(template_dir).join("*.j2");
        let tera = Tera::new(template_pattern.to_str().unwrap() )?;
        
        let out = PathBuf::from(output_dir);
        let inp = out.join("in");
        
        Ok(Self {
            tera,
            input_dir: inp,
            bpass: BPASSReader::new(PathBuf::from(bpass_root)),
        })
    }

    // Single generation task
    fn write_sed_file(&self, name: &str, wav: &[f64], lum: &[f64]) -> Result<PathBuf> {
        let path = self.input_dir.join(format!("{}.sed", name));
        
        let file = fs::File::create(&path)?;
        
        // Buffer writing is standard with File, but BufWriter helps small writes
        let mut writer = std::io::BufWriter::new(file);

        for (w, l) in wav.iter().zip(lum.iter()) {
            if *w <= 0.0 { continue; }
            
            // E_ryd = 911.6 / w
            let e_ryd = 911.6 / w;
            
            // L_nu = L_lam * w^2 / c
            let l_nu = l * w.powi(2) / C_ANGSTROM_S;
            
            writeln!(writer, "{:.6e} {:.6e}", e_ryd, l_nu)?;
        }
        
        Ok(path)
    }

    pub fn generate_single(&self, z_key: &str, age_idx: usize, log_u: f64, density: f64) -> Result<PathBuf> {
        // Use adaptive formatting to match run_name construction
        let u_str = format_float_adaptive(log_u);
        let h_str = format_float_adaptive(density);
        let run_name = format!("{}_age{}_u{}_hden{}", z_key, age_idx, u_str, h_str);

        // Incremental Build Check
        let in_path = self.input_dir.join(format!("{}.in", run_name));
        let sed_path = self.input_dir.join(format!("{}.sed", run_name));

        if in_path.exists() && sed_path.exists() {
            // Check for zero-byte files (optional, but good for robustness)
            if fs::metadata(&in_path)?.len() > 0 && fs::metadata(&sed_path)?.len() > 0 {
                return Ok(in_path);
            }
        }

        // 1. Get SED
        let (wav, lum) = self.bpass.get_sed(z_key, age_idx)?;
        let age_val = self.bpass.log_ages.get(age_idx).cloned().unwrap_or(7.0);
        let age_myr = 10f64.powf(age_val - 6.0);
        
        // 2. Metrics (Using standalone helpers)
        let (l_bol, q_h) = calculate_metrics_internal(&wav, &lum);
        let r0_cm = calculate_radius_internal(q_h, log_u, density);
        
        let log_l_solar = (l_bol / L_SOLAR_ERG_S).log10();
        let log_r0 = r0_cm.log10();

        // 3. Write SED
        let sed_path = self.write_sed_file(&run_name, &wav, &lum)?;
        let sed_filename = sed_path.file_name().unwrap().to_str().unwrap().to_string();

        // 4. Render Template
        let metal_val = parse_z_key(z_key);
        
        let context_data = TemplateData {
            sed_file: sed_filename,
            metallicity: metal_val,
            age: format!("{:.2}", age_myr),
            log_luminosity_solar: format!("{:.4}", log_l_solar),
            radius_log_cm: format!("{:.4}", log_r0),
            log_u: format!("{:.4}", log_u),
            density,
            output_name: run_name.clone(),
        };

        let context = Context::from_serialize(&context_data)?;
        let content = self.tera.render("cloudy.in.j2", &context)?;

        // 5. Write Input
        fs::write(&in_path, content)?;

        Ok(in_path)
    }
}

// --- Standalone Logic & Python Wrappers ---

// Internal implementation
fn calculate_metrics_internal(wav: &[f64], lum: &[f64]) -> (f64, f64) {
    // 1. Total Bolometric Luminosity (Trapezoid)
    // L_lam * L_SOLAR_ERG_S
    let l_erg_s_a: Vec<f64> = lum.iter().map(|&x| x * L_SOLAR_ERG_S).collect();
    
    let l_bol_erg_s = trapezoid_integration(wav, &l_erg_s_a);

    // 2. Q(H)
    let limit = 911.6;
    let mut w_ion = Vec::new();
    let mut n_lam = Vec::new();
    
    for (i, &w) in wav.iter().enumerate() {
        if w < limit && w > 0.0 {
            w_ion.push(w);
            // N_lam = L_lam * lambda / hc
            // lambda in cm
            // l_erg_s_a is L_lam
            let val = l_erg_s_a[i] * (w * ANGSTROM_TO_CM) / HC_ERG_CM;
            n_lam.push(val);
        }
    }

    let q_h = if w_ion.is_empty() {
        1e40 
    } else {
        trapezoid_integration(&w_ion, &n_lam)
    };

    (l_bol_erg_s, q_h)
}

fn calculate_radius_internal(q_h: f64, log_u: f64, hden: f64) -> f64 {
    let n_h = 10f64.powf(hden);
    let u = 10f64.powf(log_u);
    let r0_sq = q_h / (4.0 * std::f64::consts::PI * n_h * C_CM_S * u);
    r0_sq.sqrt()
}

// Python Wrappers

#[pyfunction]
#[pyo3(name = "calculate_metrics")]
pub fn calculate_metrics_py(wav: Vec<f64>, lum: Vec<f64>) -> PyResult<(f64, f64)> {
    if wav.len() != lum.len() {
        return Err(PyErr::new::<pyo3::exceptions::PyValueError, _>("Wavelength and Luminosity arrays must have same length."));
    }
    Ok(calculate_metrics_internal(&wav, &lum))
}

#[pyfunction]
#[pyo3(name = "calculate_radius")]
pub fn calculate_radius_py(q_h: f64, log_u: f64, hden: f64) -> PyResult<f64> {
    Ok(calculate_radius_internal(q_h, log_u, hden))
}

// Helper: Adaptive Float Formatting
// Matches Python logic: 2.0 -> "2.0", 2.22 -> "2.22"
fn format_float_adaptive(val: f64) -> String {
    if val.fract().abs() < 1e-9 {
        format!("{:.1}", val)
    } else {
        format!("{}", val)
    }
}

// Helper: Trapezoid Integration
fn trapezoid_integration(x: &[f64], y: &[f64]) -> f64 {
    let mut sum = 0.0;
    for i in 0..x.len()-1 {
        let dx = x[i+1] - x[i];
        let avg_y = (y[i] + y[i+1]) * 0.5;
        sum += dx * avg_y;
    }
    sum
}

// Helper: Z Key Parsing
fn parse_z_key(key: &str) -> f64 {
    if key.starts_with("zem") {
        let exp: i32 = key[3..].parse().unwrap_or(5);
        10f64.powi(-exp)
    } else if key.starts_with("z") {
        let val_str = &key[1..];
        format!("0.{}", val_str).parse().unwrap_or(0.020)
    } else {
        0.020
    }
}

// PyO3 Entry Point
#[pyfunction]
pub fn generate_grid(
    template_dir: String,
    output_dir: String,
    bpass_path: String,
    metallicities: Vec<f64>, // Passed as floats
    log_ages: Vec<f64>,
    log_us: Vec<f64>,
    hdens: Vec<f64>
) -> PyResult<Vec<String>> {
    
    // Prepare
    fs::create_dir_all(Path::new(&output_dir).join("in"))?;
    fs::create_dir_all(Path::new(&output_dir).join("out"))?;

    let generator = GridGenerator::new(&template_dir, &output_dir, &bpass_path)
        .map_err(|e| PyErr::new::<pyo3::exceptions::PyRuntimeError, _>(e.to_string()))?;

    // Pre-calculate job parameters to a Vec for Rayon
    // Flatten the grid
    // Flatten the grid
    let mut tasks = Vec::new();
    
    // Iterate over parameters
    
    for &z in &metallicities {
        let z_key = map_z_to_key(z);
        for &age in &log_ages {
            // map age to index
            // age is 6.0, 6.1 ... 
            // idx = (age - 6.0) * 10 
            let idx = ((age - 6.0) * 10.0).round() as usize;
            
            for &u in &log_us {
                for &h in &hdens {
                    tasks.push((z_key.clone(), idx, u, h));
                }
            }
        }
    }
    
    println!("Rust Generator: Processing {} models with {} threads...", tasks.len(), rayon::current_num_threads());

    let results: Vec<Result<PathBuf>> = tasks.par_iter()
        .map(|(z, idx, u, h)| generator.generate_single(z, *idx, *u, *h))
        .collect();

    // Collect outputs
    let mut out_paths = Vec::new();
    for r in results {
        match r {
            Ok(p) => out_paths.push(p.to_string_lossy().to_string()),
            Err(e) => return Err(PyErr::new::<pyo3::exceptions::PyRuntimeError, _>(e.to_string())),
        }
    }

    Ok(out_paths)
}

fn map_z_to_key(z: f64) -> String {
    // Limited map for standard BPASS
    if (z - 1e-5).abs() < 1e-9 { return "zem5".to_string(); }
    if (z - 1.0e-4).abs() < 1e-9 { return "zem4".to_string(); }
    
    // For others > 0.001, extract digits
    // 0.014 -> z014
    // 0.001 -> z001
    // Multiply by 1000 and format?
    let val = (z * 1000.0).round() as i32;
    format!("z{:03}", val)
}
