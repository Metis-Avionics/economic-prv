#!/usr/bin/env python3
"""Fail-closed validation of the repository's TETANUS and TOML contracts."""
from __future__ import annotations

import pathlib
import re
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
SPEC_RE = re.compile(r"^\s*Spec:\s+(specs/[A-Za-z0-9_.-]+\.toml)\s*$", re.MULTILINE)


def main() -> int:
    errors: list[str] = []
    tetanus = ROOT / "tetanus.toml"
    checker = ROOT / "scripts" / "tetanus-check.py"
    root_doc = ROOT / "TETANUS.md"
    for path, label in ((tetanus, "tetanus.toml"), (checker, "scripts/tetanus-check.py"), (root_doc, "root TETANUS.md")):
        if not path.is_file():
            errors.append(f"{label} is missing")
    if root_doc.is_file():
        body = root_doc.read_text(encoding="utf-8")
        for required in ("tetanus.toml", "scripts/tetanus-check.py", "cargo xtask verify"):
            if required not in body:
                errors.append(f"TETANUS.md does not reference {required}")
    specs_dir = ROOT / "specs"
    specs = sorted(specs_dir.glob("*.toml")) if specs_dir.is_dir() else []
    if not specs:
        errors.append("specs/*.toml inventory is empty")
    for path in specs:
        try:
            data = tomllib.loads(path.read_text(encoding="utf-8"))
            if not isinstance(data, dict) or not data:
                errors.append(f"{path.relative_to(ROOT)} has no contract content")
        except (OSError, tomllib.TOMLDecodeError) as exc:
            errors.append(f"{path.relative_to(ROOT)} is invalid TOML: {exc}")
    docs = sorted(ROOT.rglob("TETANUS.md"))
    for path in docs:
        if path == root_doc:
            continue
        match = SPEC_RE.search(path.read_text(encoding="utf-8"))
        if match is None:
            errors.append(f"{path.relative_to(ROOT)} must contain a `Spec: specs/*.toml` reference")
        elif not (ROOT / match.group(1)).is_file():
            errors.append(f"{path.relative_to(ROOT)} references missing {match.group(1)}")

    # Blanket Clippy suppressions hide new diagnostics and defeat the ratchet.
    # Every remaining allowance must name a concrete lint.
    for source in sorted((ROOT / "crates").rglob("*.rs")):
        body = source.read_text(encoding="utf-8")
        if "clippy::all" in body or "clippy::pedantic" in body or "clippy::nursery" in body or "clippy::restriction" in body:
            errors.append(f"{source.relative_to(ROOT)} contains a blanket Clippy allowance")
    if tetanus.is_file():
        try:
            configured = tomllib.loads(tetanus.read_text(encoding="utf-8")).get("tetanus", {}).get("checker")
            if configured != "scripts/tetanus-check.py":
                errors.append("tetanus.toml must configure scripts/tetanus-check.py")
        except (OSError, tomllib.TOMLDecodeError) as exc:
            errors.append(f"tetanus.toml is invalid: {exc}")
    if errors:
        for error in errors:
            print(f"contracts: error: {error}")
        print(f"contracts: {len(errors)} error(s)")
        return 1
    print(f"contracts: {len(specs)} spec(s), {len(docs)} TETANUS document(s), 0 errors")
    return 0


if __name__ == "__main__":
    sys.exit(main())
