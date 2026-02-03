
# Physical Constants (CGS)
C_CM_S = 2.99792458e10
C_ANGSTROM_S = 2.99792458e18
L_SOLAR_ERG_S = 3.828e33
H_ERG_S = 6.62607015e-27
HC_ERG_CM = H_ERG_S * C_CM_S
ANGSTROM_TO_CM = 1e-8

# BPASS Configuration Constants
# Valid metallicities in BPASS v2.3
# Standard BPASS v2.3 Constants
BPASS_METALLICITY_MAP = {
    0.00001: "zem5",  # 10^-5
    0.0001: "zem4",   # 10^-4
    0.001: "z001",
    0.002: "z002",
    0.003: "z003",
    0.004: "z004",
    0.006: "z006",
    0.008: "z008",
    0.010: "z010",
    0.014: "z014",    # Solar
    0.020: "z020",
    0.030: "z030",
    0.040: "z040",
}

BPASS_METALLICITIES = sorted(list(BPASS_METALLICITY_MAP.keys()))

# Valid Log Ages (6.0 to 11.0, step 0.1)
# BPASS ages are discrete.
import numpy as np
BPASS_LOG_AGES = np.round(np.arange(6.0, 11.1, 0.1), 1).tolist()
