#!/usr/bin/env python3
"""Fail when the parts of Neutrafi do not all have the same version.

`[workspace.package] version` in rust/Cargo.toml is the product version. Pass a
release tag, such as `v0.1.0`, to compare it as well. Run with `python3 -I`
from anywhere inside the repository.
"""

import json
import re
import subprocess
import sys
import tomllib
from pathlib import Path

# The App Store accepts plain numbers only, so no `-alpha.1` suffix.
PLAIN = re.compile(r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)")
JSON_FILES = {
    "rust/apps/desktop/tauri.conf.json": ("version",),
    "rust/ui/package.json": ("version",),
    "mobile/app.json": ("expo", "version"),
    "mobile/package.json": ("version",),
}


def problems(product, others, tag=None):
    """Messages for a bad product version, a part that differs from it, and a wrong tag."""
    found = []
    if not PLAIN.fullmatch(product):
        found.append(f"rust/Cargo.toml: {product!r} is not a plain MAJOR.MINOR.PATCH version")
    found += [f"{name}: {version!r}, expected {product!r}" for name, version in others.items() if version != product]
    if tag is not None and tag != f"v{product}":
        found.append(f"tag {tag!r}, expected 'v{product}'")
    return found


def self_test():
    assert problems("0.1.0", {"a": "0.1.0"}, "v0.1.0") == []
    assert problems("0.1.0", {"a": "1.0.0"}) == ["a: '1.0.0', expected '0.1.0'"]
    assert problems("0.1.0", {"a": None}) == ["a: None, expected '0.1.0'"]
    assert problems("0.1.0", {}, "0.1.0") == ["tag '0.1.0', expected 'v0.1.0'"]
    assert len(problems("0.1.0-alpha.1", {})) == 1
    assert len(problems("0.01.0", {})) == 1
    print("version self-test passed")


def json_version(path, keys):
    value = json.loads(path.read_text(encoding="utf-8"))
    for key in keys:
        value = value.get(key, {})
    return value or None


def main(args):
    if "--self-test" in args:
        self_test()
        return 0
    root = Path(subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True).stdout.strip())
    workspace = tomllib.loads((root / "rust/Cargo.toml").read_text(encoding="utf-8"))["workspace"]
    product = workspace["package"]["version"]
    others = {name: json_version(root / name, keys) for name, keys in JSON_FILES.items()}
    for member in workspace["members"]:
        version = tomllib.loads((root / "rust" / member / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
        others[f"rust/{member}/Cargo.toml"] = product if version == {"workspace": True} else version
    failures = problems(product, others, args[0] if args else None)
    for failure in failures:
        print(failure)
    if failures:
        return 1
    print(f"version check passed: {len(others)} files at {product}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
