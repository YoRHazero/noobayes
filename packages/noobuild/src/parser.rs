use std::fs::File;
use std::io::{self, BufRead};
use std::path::Path;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum ParserError {
    #[error("IO error: {0}")]
    Io(#[from] io::Error),
    #[error("Float parse error at line {0}: {1}")]
    Parse(usize, std::num::ParseFloatError),
    #[error("Malformed line {0}: expected at least {1} columns, found {2}")]
    Malformed(usize, usize, usize),
}

/// Parses a Cloudy .cont file.
/// Returns (wavelengths_angstrom, flux_nu_Fnu).
/// 
/// # Columns (0-based indexing from split_whitespace)
/// 0: nu (Wavelength in Angstroms, if 'units Angstrom' was used)
/// 6: total (Total Flux, usually nuF_nu or similar)
pub fn parse_cloudy_output(path: &Path) -> Result<(Vec<f64>, Vec<f64>), ParserError> {
    let file = File::open(path)?;
    let reader = io::BufReader::new(file);

    let mut wavelengths = Vec::new();
    let mut fluxes = Vec::new();

    const COL_WAV: usize = 0;
    // Default to 6 if no header found or "total" not found (backward compatibility)
    let mut col_flux: usize = 6; 
    let mut header_parsed = false;

    for (i, line) in reader.lines().enumerate() {
        let line = line?;
        let trimmed = line.trim();
        
        // Skip empty lines
        if trimmed.is_empty() {
            continue;
        }

        // Header Detection (First line usually)
        if !header_parsed && trimmed.starts_with("#Cont") {
            // Parse Header
            // The header is tab-separated in Cloudy: "#Cont\tnu\tincident..."
            // But we should be careful about spaces vs tabs. 
            // The user observed tabs.
            let parts: Vec<&str> = line.split('\t').collect();
            
            // Find "total" column
            if let Some(idx) = parts.iter().position(|&h| h.trim() == "total") {
                col_flux = idx;
            } else {
                // Warning? Or stick to default
            }
            header_parsed = true;
            continue;
        }

        // Skip other comments
        if trimmed.starts_with('#') {
            header_parsed = true; // Assume we passed headers if we see comments
            continue;
        }

        // Data Parsing
        // Data lines are space-separated numbers
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        
        // Ensure we have enough columns for Total Flux
        if parts.len() <= col_flux {
            // Check if it looks like a partial data line or just junk
            // If the first column is a valid float, we treat it as a malformed spectral line
            if parts.len() > 0 && parts[0].parse::<f64>().is_ok() {
                 return Err(ParserError::Malformed(i + 1, col_flux + 1, parts.len()));
            } else {
                // Likely end of file stats or empty
                continue; 
            }
        }

        let wav_str = parts[COL_WAV];
        let flux_str = parts[col_flux];

        let wav = wav_str.parse::<f64>().map_err(|e| ParserError::Parse(i + 1, e))?;
        let flux = flux_str.parse::<f64>().map_err(|e| ParserError::Parse(i + 1, e))?;

        wavelengths.push(wav);
        fluxes.push(flux);
    }

    Ok((wavelengths, fluxes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_parse_real_file() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        // ../../../data/raw/cloudy/grid_test/out/z014_age10_u-2.0_hden2.0.cont
        let data_path = manifest_dir
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("data/raw/cloudy/grid_test/out/z014_age10_u-2.0_hden2.0.cont");
        
        println!("Test data path: {:?}", data_path);
        // Only run this test if the file exists (it is generated data, not repo data)
        if !data_path.exists() {
            println!("Skipping test: Data file not found");
            return;
        }

        let (wav, flux) = parse_cloudy_output(&data_path).expect("Failed to parse file");

        assert!(!wav.is_empty());
        assert!(!flux.is_empty());
        assert_eq!(wav.len(), flux.len());

        // Check first line values manually inspected
        // Line 2: 2.99293e+11 ... 2.545e+30 (Total)
        let epsilon = 1e-4; // generous relative error
        
        // Find index 0
        assert!((wav[0] - 2.99293e11).abs() / 2.99293e11 < epsilon, "Wav Mismatch: {} != {}", wav[0], 2.99293e11);
        assert!((flux[0] - 2.545e30).abs() / 2.545e30 < epsilon, "Flux Mismatch: {} != {}", flux[0], 2.545e30);
        
        println!("Parsed {} points.", wav.len());
    }
}
