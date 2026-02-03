---
trigger: model_decision
description: Rust Post-Edit Cleanup: Run Check & Remove Meta-comments
---

# Rust Post-Edit Workflow

Whenever you have finished modifying or generating Rust code (`.rs` files), you must strictly follow this cleanup and verification protocol:

1.  **Remove "Thought" Comments:**
    * Scan the modified code for any comments that represent your internal chain of thought, planning, or scratchpad notes (e.g., comments starting with `// thinking:`, `// plan:`, or verbose explanations of *why* you are doing something that isn't permanent documentation).
    * **Delete these comments.**
    * **Keep** standard documentation comments (e.g., `///` docstrings or `//!` module docs) and essential explanatory comments for complex logic.

2.  **Verify with Cargo:**
    * Immediately run `cargo check` in the terminal to verify type safety and compilation.
    * If `cargo check` fails, prioritize fixing the errors before marking the task as complete.