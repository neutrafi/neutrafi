#!/usr/bin/env python3
"""Fail when a tracked source file is longer than 700 lines.

Long files are split by topic into modules instead. Vendored code in
rust/third_party is exempt. Run with `python3 -I` from anywhere inside the
repository.
"""

import subprocess
import sys
from pathlib import Path

MAX_LINES = 700
EXTENSIONS = {
    ".rs", ".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".m", ".mm", ".h", ".c", ".py", ".sh",
    ".swift", ".kt", ".kts", ".java",
}
EXEMPT_PREFIXES = ("rust/third_party/",)


def checked(path):
    return Path(path).suffix in EXTENSIONS and not path.startswith(EXEMPT_PREFIXES)


def too_long(files):
    """(path, lines) for every checked file over the limit; files maps path to text."""
    return [(path, text.count("\n")) for path, text in files.items() if checked(path) and text.count("\n") > MAX_LINES]


def self_test():
    long_text = "x\n" * (MAX_LINES + 1)
    files = {
        "rust/a.rs": long_text,
        "mobile/ios/M.swift": long_text,
        "rust/ok.rs": "x\n" * MAX_LINES,
        "rust/third_party/v.rs": long_text,
        "README.md": long_text,
    }
    assert too_long(files) == [("rust/a.rs", MAX_LINES + 1), ("mobile/ios/M.swift", MAX_LINES + 1)], too_long(files)
    print("file size self-test passed")


def main():
    if "--self-test" in sys.argv[1:]:
        self_test()
        return 0
    root = Path(subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True).stdout.strip())
    paths = subprocess.run(["git", "ls-files", "-z"], cwd=root, capture_output=True, text=True, check=True).stdout.split("\0")
    files = {path: (root / path).read_text(encoding="utf-8", errors="replace") for path in paths if path and checked(path) and (root / path).is_file()}
    failures = too_long(files)
    for path, lines in sorted(failures):
        print(f"{path}: {lines} lines, limit {MAX_LINES}; split it by topic into modules")
    if failures:
        return 1
    print(f"file size check passed: {len(files)} files at most {MAX_LINES} lines")
    return 0


if __name__ == "__main__":
    sys.exit(main())
