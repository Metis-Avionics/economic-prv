# TETANUS contract

This document is the human-readable projection of the machine-enforced
`tetanus.toml` contract. The TOML file and `scripts/tetanus-check.py` are the
authoritative rule configuration and checker.

## Enforcement

- `python scripts/tetanus-check.py` enforces the Power-of-10 Rust rules.
- `python scripts/check_contracts.py` validates every spec and every
  `TETANUS.md` contract document.
- `cargo xtask verify --profile pr` runs both checks through the `contract` gate.
- CI and repository hooks run the same assurance entry point.

Generated documents are projections, not alternate sources of truth.
Numerical and static assurance validates implementation behavior; it does not
validate the economic hypothesis.
