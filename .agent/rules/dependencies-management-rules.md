---
trigger: always_on
---

# Dependency Management Rules

## Core Principle: CLI First
Do NOT edit `pyproject.toml` or `Cargo.toml` manually to add, remove, or update dependencies. Always use the CLI tools (`uv` and `cargo`). This ensures lock files are synchronized and syntax errors are avoided.

## 1. Python Strategy (via `uv`)
When add a Python library (e.g., "numpy"):
- **Context:** Check if the project is a Workspace.
- **Action:** Run `uv add <dependency> --package <target_package_name>`.
- **Dev Dependencies:** If it's for testing/linting, use `uv add --dev <dependency> --package <target_package_name>`.
- **Peer Dependencies:** If adding a local package (e.g., noobayes depends on nooband), use `uv add <local_package_name> --package <target_package_name>`.

**Example:**
> User: "Add numpy to noobayes"
> AI Action: Execute `uv add numpy --package noobayes`

## 2. Rust Strategy (via `cargo`)
When the user asks to add a Rust crate (e.g., "add serde"):
- **Action:** Run `cargo add <crate> -p <target_package_name>`.
- **Features:** If features are needed, use `-F <feature_name>`.
- **Removal:** Use `cargo remove <crate> -p <target_package_name>`.

**Example:**
> User: "Add serde with derive to noobuild"
> AI Action: Execute `cargo add serde -F derive -p noobuild`

## 3. Workspace Awareness
- **Never** run `uv add` or `cargo add` in the root directory without specifying a target package (unless specifically modifying the workspace root itself).
- Always identify which sub-package (e.g., `noobuild`, `nooband`, `noobayes`) the user is focusing on. If unclear, ask for clarification before executing.

## 4. Exceptions (When to Edit TOML Manually)
Only edit `toml` files manually in these specific cases:
1. **Workspace Inheritance:** When implementing `workspace = true` in Rust to share versions across the monorepo (e.g., adding `serde = { workspace = true }` to `packages/noobayes/Cargo.toml`).
2. **Build Configuration:** Configuring `[tool.maturin]` or `[build-system]` settings.
3. **Metadata:** Updating authors, descriptions, or license information.
4. **Complex Constraints:** When complex platform-specific version constraints are requested that are difficult to express via CLI.

## 5. Lock File Integrity
- After any manual edit to a TOML file (if absolutely necessary), immediately run `uv sync` or `cargo check` to refresh the lock files.