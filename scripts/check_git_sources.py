#!/usr/bin/env python3
"""Check the sources of git dependencies against Cargo.toml.

Usage: check_git_sources.py METADATA_JSON  (output of `cargo metadata --locked --format-version 1`)

Every `[workspace.dependencies]` entry with `git` and `rev` is declared; every
locked package whose source starts with `git+<URL>` must have the source
`git+<URL>?rev=<rev>#<rev>`, and every declared dependency must appear. With no git sources
declared, the locked graph must be free of git dependencies.
"""
import json
import sys
import tomllib
from pathlib import Path

root = Path(__file__).resolve().parent.parent
declared = {}
for name, spec in tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["dependencies"].items():
    if isinstance(spec, dict) and "git" in spec and "rev" in spec:
        declared[name] = (spec["git"], spec["rev"])
packages = json.loads(Path(sys.argv[1]).read_text())["packages"]
errors = []
urls = {url: rev for url, rev in declared.values()}
for package in packages:
    source = package.get("source") or ""
    if not declared and source.startswith("git+"):
        errors.append(f'{package["name"]}: unexpected git source {source}')
    for url, rev in urls.items():
        if source.startswith(f"git+{url}"):
            expected = f"git+{url}?rev={rev}#{rev}"
            if source != expected:
                errors.append(f'{package["name"]}: source {source}, expected {expected}')
for name in declared:
    if not any(p["name"] == name and (p.get("source") or "").startswith("git+") for p in packages):
        errors.append(f"{name}: declared git dependency not found in metadata")
if errors:
    print("\n".join(errors))
    sys.exit(1)
print("git sources ok:", ", ".join(sorted(declared)) or "none")
