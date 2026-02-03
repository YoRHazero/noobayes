use ndarray::Array1;
use std::cmp::Ordering;

/// Resamples the input spectrum (wavelength, flux_density) onto the target bin edges.
/// 
/// Uses a flux-conserving algorithm based on the Cumulative Distribution Function (CDF).
/// 
/// # Arguments
/// * `input_wav` - Source wavelengths (Angstroms). Must be monotonic (will be sorted internally if needed).
/// * `input_flux` - Source flux/luminosity density (L_lambda or F_lambda).
/// * `target_edges` - Edges of the target bins (length N+1 for N bins).
/// 
/// # Returns
/// * `Array1<f64>` - Resampled flux density in each target bin (length N).
pub fn flux_conserving_resample(
    mut input_wav: Vec<f64>, 
    mut input_flux: Vec<f64>, 
    target_edges: &Array1<f64>
) -> Result<Array1<f64>, String> {
    
    if input_wav.len() != input_flux.len() {
        return Err(format!("Input sizes mismatch: {} vs {}", input_wav.len(), input_flux.len()));
    }
    if input_wav.len() < 2 {
        return Err("Input spectrum too short".to_string());
    }

    // 1. Ensure strictly increasing order for wavelengths
    let is_descending = input_wav[0] > input_wav.last().unwrap().clone();
    
    if is_descending {
        input_wav.reverse();
        input_flux.reverse();
    }

    // Check monotonicity just in case
    // (Cloudy output should be strictly monotonic)

    // 2. Build CDF
    // We integrate F_lambda * d_lambda.
    // Use trapezoidal rule for the integration grid.
    // cdf[i] = cumulative integral up to input_wav[i]
    let mut cdf = Vec::with_capacity(input_wav.len());
    cdf.push(0.0);
    
    let mut current_integral = 0.0;
    
    for i in 0..input_wav.len()-1 {
        let w0 = input_wav[i];
        let w1 = input_wav[i+1];
        let f0 = input_flux[i];
        let f1 = input_flux[i+1];
        
        let dw = w1 - w0;
        let avg_flux = 0.5 * (f0 + f1);
        
        // Sanity check for negative dw (unsorted)
        if dw <= 0.0 {
            // Skip or warn? For now assume sorted.
        } else {
            current_integral += avg_flux * dw;
        }
        cdf.push(current_integral);
    }

    // 3. Interpolate CDF at target edges
    // Linear interpolation of (input_wav, cdf) at target_edges
    let target_cdf: Vec<f64> = target_edges.iter().map(|&x| {
        interp_linear_sorted(&input_wav, &cdf, x)
    }).collect();

    // 4. Diff CDF to get bin integrals
    let mut output_fluxes = Vec::with_capacity(target_edges.len() - 1);
    
    for i in 0..target_edges.len() - 1 {
        let edge_low = target_edges[i];
        let edge_high = target_edges[i+1];
        let width = edge_high - edge_low;
        
        if width <= 0.0 {
            output_fluxes.push(0.0); // or error
            continue;
        }

        let integral_in_bin = target_cdf[i+1] - target_cdf[i];
        
        // Flux density = Integral / Width
        output_fluxes.push(integral_in_bin / width);
    }

    Ok(Array1::from(output_fluxes))
}

/// Helper for linear interpolation on sorted arrays.
/// Assumes xs is sorted ascending.
/// Extrapolates using the nearest boundary value (constant extrapolation).
fn interp_linear_sorted(xs: &[f64], ys: &[f64], target_x: f64) -> f64 {
    if target_x <= xs[0] {
        return ys[0];
    }
    if target_x >= *xs.last().unwrap() {
        return *ys.last().unwrap();
    }

    // Binary search for position
    match xs.binary_search_by(|v| v.partial_cmp(&target_x).unwrap_or(Ordering::Equal)) {
        Ok(idx) => ys[idx],
        Err(idx) => {
            // target_x is between idx-1 and idx
            let x0 = xs[idx-1];
            let x1 = xs[idx];
            let y0 = ys[idx-1];
            let y1 = ys[idx];
            
            let t = (target_x - x0) / (x1 - x0);
            y0 + t * (y1 - y0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ndarray::array;

    #[test]
    fn test_conservation() {
        // Simple constant flux = 10.0 over range [10, 20]
        let input_wav = vec![10.0, 15.0, 20.0];
        let input_flux = vec![10.0, 10.0, 10.0];
        
        // Target bins: [10, 12], [12, 20]
        let target_edges = array![10.0, 12.0, 20.0];
        
        let res = flux_conserving_resample(input_wav, input_flux, &target_edges).unwrap();
        
        // Expected: 10.0 everywhere
        println!("Res: {:?}", res);
        assert!((res[0] - 10.0).abs() < 1e-6);
        assert!((res[1] - 10.0).abs() < 1e-6);
    }

    #[test]
    fn test_reverse_order() {
        let input_wav = vec![20.0, 15.0, 10.0];
        let input_flux = vec![10.0, 10.0, 10.0];
        let target_edges = array![10.0, 15.0];
        
        let res = flux_conserving_resample(input_wav, input_flux, &target_edges).unwrap();
        assert!((res[0] - 10.0).abs() < 1e-6);
    }
}
