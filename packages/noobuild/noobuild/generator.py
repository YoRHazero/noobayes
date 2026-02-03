import os
from pathlib import Path
from noobuild import _noobuild

class GridGenerator:
    """
    High-performance Grid Generator matching BPASS spectral models to Cloudy input files.
    
    This class wraps the underlying Rust implementation for maximum speed and parallelism.
    """
    def __init__(self, template_dir: Path, output_dir: Path, bpass_root: Path):
        self.template_dir = template_dir
        self.output_dir = output_dir
        self.bpass_root = bpass_root

    def generate_batch(self, metallicities: list[float], log_ages: list[float], log_us: list[float], hdens: list[float]) -> list[Path]:
        """
        Generates the entire grid batch using Rust.
        
        Args:
            metallicities: List of metallicity fractions (e.g. 0.014).
            log_ages: List of log10(age/years) (e.g. 7.0).
            log_us: List of log10(ionization parameter).
            hdens: List of log10(hydrogen density).
            
        Returns:
            List of generated input file paths (Path objects).
        """
        try:
            results = _noobuild.generate_grid(
                str(self.template_dir),
                str(self.output_dir),
                str(self.bpass_root),
                metallicities,
                log_ages,
                log_us,
                hdens
            )
            return [Path(p) for p in results]
        except Exception as e:
            raise RuntimeError(f"Rust generation failed: {e}")

# --- Physics Helper Functions ---

def calculate_metrics(wavelengths: list[float], luminosity: list[float]) -> tuple[float, float]:
    """
    Calculate Bolometric Luminosity and Ionizing Photon Rate from a spectrum.
    
    Args:
        wavelengths: Wavelengths in Angstroms.
        luminosity: Luminosity density (L_lambda) in erg/s/A.
        
    Returns:
        (l_bol_erg_s, q_h_photon_s):
            - l_bol_erg_s: Total Bolometric Luminosity [erg/s]
            - q_h_photon_s: Ionizing Photon Rate (H-ionizing, < 911.6 A) [photons/s]
    """
    return _noobuild.calculate_metrics(wavelengths, luminosity)

def calculate_radius(q_h: float, log_u: float, hden: float) -> float:
    """
    Calculate the inner radius (r0) for a spherical geometry.
    
    Args:
        q_h: Ionizing Photon Rate [photons/s].
        log_u: log10(Ionization Parameter U).
        hden: log10(Hydrogen Density n_H) [cm^-3].
        
    Returns:
        r0_cm: Inner radius [cm].
    """
    return _noobuild.calculate_radius(q_h, log_u, hden)
