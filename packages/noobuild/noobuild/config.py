from pathlib import Path
from typing import Any
import math
import tomllib


class ConfigError(Exception):
    """Exception raised for errors in the configuration."""
    pass


from noobuild.constants import BPASS_METALLICITIES, BPASS_LOG_AGES, BPASS_METALLICITY_MAP

# Standard BPASS v2.3 Constants declared in noobuild.constants

# Ensure map compatibility (optional check, or just rely on constants)
# BPASS_METALLICITIES is already imported


def get_bpass_z_string(z: float) -> str:
    """
    Map numerical metallicity to BPASS filename string.
    e.g. 0.014 -> 'z014', 0.001 -> 'z001'
    """
    # Try exact match (handling float precision issues slightly if needed, but keeping strict)
    # Using small epsilon for float comparison safety, but effectively strict.
    for key, val in BPASS_METALLICITY_MAP.items():
        if abs(key - z) < 1e-9:
            return val

    # Strict error if not found
    raise ConfigError(f"Metallicity {z} not supported by BPASS v2.3 standard grid. Supported values: {BPASS_METALLICITIES}")


def get_age_index(log_age: float) -> int:
    """
    Convert log10(age) to BPASS column index.
    """
    # Use rounded value to match the constant list precision
    target = round(log_age, 1)
    
    try:
        return BPASS_LOG_AGES.index(target)
    except ValueError:
        raise ConfigError(f"Log Age {log_age} not in BPASS standard ages. Valid range: {BPASS_LOG_AGES[0]} to {BPASS_LOG_AGES[-1]}")


def load_config(config_path: Path) -> dict[str, Any]:
    """
    Load and validate the configuration from a TOML file.
    """
    try:
        with open(config_path, "rb") as f:
            config = tomllib.load(f)
    except Exception as e:
        raise ConfigError(f"Failed to load TOML config: {e}")

    # Validate required fields
    required_keys = ["bpass_path", "output_path", "metallicities", "log_ages", "log_us", "hden"]
    for k in required_keys:
        if k not in config:
            raise ConfigError(f"Missing required key in config: {k}")

    # Basic Path validation
    bpass_root = Path(config["bpass_path"]).resolve()
    if not bpass_root.exists():
        raise ConfigError(f"BPASS path does not exist: {bpass_root}")
        
    # Validate Ranges
    for z in config["metallicities"]:
        get_bpass_z_string(z) # Will raise error if invalid
        
    for age in config["log_ages"]:
        get_age_index(age) # Will raise error if invalid

    return config
