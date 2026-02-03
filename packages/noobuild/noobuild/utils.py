def format_float_adaptive(val: float) -> str:
    """
    Matches Rust's format_float_adaptive logic: 
    Ensures at least 1 decimal place for integers (2.0 -> '2.0'),
    otherwise prints as is (2.22 -> '2.22').
    """
    if abs(val % 1) < 1e-9:
        return f"{val:.1f}"
    else:
        return f"{val}"
