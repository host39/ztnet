---
paths:
  - "**/*.rs"
---

# Rust Imports

From the RustInit template's rule of the same name, for ZTNET's own Rust code (`apps/`).

- Within a crate, use absolute `crate::` paths in `use` and `pub use`.
- Never `super::` or bare relative module paths. The one exception is `use super::*;` as the first line of a colocated `#[cfg(test)] mod tests`. `scripts/lint-rust-imports.sh` (part of `make check`) enforces the `super::` part.
- Re-export each crate's public API from `lib.rs` and import from the crate root when a re-export exists.
- No glob imports outside test modules.
- Group imports as `std`, then external crates, then `crate::`, with one blank line between groups.
- Log with `tracing` and dotted keys (`mcp.tool.failed`), details as fields; no `println!`, `eprintln!` or `dbg!` (Clippy denies them).
