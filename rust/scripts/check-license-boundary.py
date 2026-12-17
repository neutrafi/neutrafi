#!/usr/bin/env python3
"""Keep AGPL crates out of the MIT/Apache-2.0 parts of the repository.

Checks that nf-remote-proto has no direct or transitive dependency on a
non-permissive workspace crate, and that mobile/package.json depends on no
non-permissive package from this repository. Run with `python3 -I`.
"""

import json
import subprocess
import sys
from pathlib import Path

ALLOWED_LICENSES = {"MIT", "Apache-2.0"}
PERMISSIVE_ROOT = "nf-remote-proto"


class BoundaryError(Exception):
    pass


def license_is_permissive(expression):
    if not isinstance(expression, str) or not expression.strip():
        return False
    tokens = [token for token in expression.replace("(", " ").replace(")", " ").split() if token not in {"OR", "AND", "WITH"}]
    return bool(tokens) and all(token in ALLOWED_LICENSES for token in tokens)


def check_proto(metadata):
    packages = {package["id"]: package for package in metadata["packages"]}
    workspace_ids = set(metadata["workspace_members"])
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}

    root_id = next(
        (package_id for package_id, package in packages.items() if package["name"] == PERMISSIVE_ROOT),
        None,
    )
    if root_id is None:
        raise BoundaryError(f"workspace package {PERMISSIVE_ROOT} not found")

    errors = []
    if not license_is_permissive(packages[root_id].get("license")):
        errors.append(
            f"{PERMISSIVE_ROOT} license is {packages[root_id].get('license')!r}, expected MIT OR Apache-2.0"
        )

    seen = set()
    pending = [root_id]
    while pending:
        package_id = pending.pop()
        if package_id in seen:
            continue
        seen.add(package_id)
        package = packages.get(package_id)
        if package is None:
            continue
        if package_id in workspace_ids and package_id != root_id:
            if not license_is_permissive(package.get("license")):
                manifest = package.get("manifest_path", package["name"])
                errors.append(
                    f"{PERMISSIVE_ROOT} depends on non-permissive workspace crate "
                    f"{package['name']} ({package.get('license')!r}) at {manifest}"
                )
        node = nodes.get(package_id)
        if node is not None:
            pending.extend(dependency["pkg"] for dependency in node.get("deps", []))
    return errors


def load_repo_packages(repo_root):
    result = subprocess.run(
        ["git", "ls-files", "-z"],
        cwd=repo_root,
        check=True,
        capture_output=True,
    )
    packages = {}
    for raw_path in result.stdout.split(b"\0"):
        if not raw_path:
            continue
        path = repo_root / raw_path.decode()
        if path.name != "package.json":
            continue
        try:
            data = json.loads(path.read_text())
        except (OSError, ValueError):
            continue
        name = data.get("name")
        if isinstance(name, str) and name:
            packages[name] = {"license": data.get("license"), "path": str(path.relative_to(repo_root))}
    return packages


def check_mobile(mobile_manifest, repo_packages):
    errors = []
    own_name = mobile_manifest.get("name")
    for section in ("dependencies", "devDependencies", "optionalDependencies", "peerDependencies"):
        for name in mobile_manifest.get(section) or {}:
            if name == own_name:
                continue
            package = repo_packages.get(name)
            if package is None:
                continue
            if not license_is_permissive(package["license"]):
                errors.append(
                    f"mobile/package.json {section} depends on repository package "
                    f"{name} ({package['license']!r}) at {package['path']}"
                )
    return errors


def self_test():
    def package(package_id, name, license_text):
        return {
            "id": package_id,
            "name": name,
            "license": license_text,
            "manifest_path": f"/repo/{name}/Cargo.toml",
        }

    def metadata(packages, edges):
        return {
            "packages": packages,
            "workspace_members": [item["id"] for item in packages],
            "resolve": {"nodes": [{"id": key, "deps": [{"pkg": value} for value in values]} for key, values in edges.items()]},
        }

    proto = package("proto", "nf-remote-proto", "MIT OR Apache-2.0")
    eq = package("eq", "nf-eq", "AGPL-3.0-only")
    dep = package("dep", "serde", "MIT OR Apache-2.0")
    good = metadata([proto, dep], {"proto": ["dep"], "dep": []})
    assert check_proto(good) == [], "permissive dependency must pass"

    direct_bad = metadata([proto, eq], {"proto": ["eq"], "eq": []})
    assert any("nf-eq" in error for error in check_proto(direct_bad)), "AGPL dependency must fail"

    mid = package("mid", "nf-mid", "MIT")
    transitive_bad = metadata([proto, mid, eq], {"proto": ["mid"], "mid": ["eq"], "eq": []})
    assert any("nf-eq" in error for error in check_proto(transitive_bad)), "transitive AGPL dependency must fail"

    mobile = {"name": "mobile", "dependencies": {"allowed": "^1", "blocked": "^1", "external": "^1"}}
    repo = {
        "allowed": {"license": "MIT OR Apache-2.0", "path": "allowed/package.json"},
        "blocked": {"license": "AGPL-3.0-only", "path": "blocked/package.json"},
    }
    errors = check_mobile(mobile, repo)
    assert len(errors) == 1 and "blocked" in errors[0], "AGPL repository package must fail"
    assert check_mobile({"name": "mobile", "dependencies": {"allowed": "^1"}}, repo) == [], "permissive package must pass"
    print("license boundary self-test passed")


def main():
    if "--self-test" in sys.argv[1:]:
        self_test()
        return 0
    repo_root = Path(__file__).resolve().parents[2]
    try:
        result = subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--locked"],
            cwd=repo_root / "rust",
            check=True,
            capture_output=True,
            text=True,
        )
        metadata = json.loads(result.stdout)
        errors = check_proto(metadata)
        mobile_manifest = json.loads((repo_root / "mobile" / "package.json").read_text())
        errors.extend(check_mobile(mobile_manifest, load_repo_packages(repo_root)))
    except (subprocess.CalledProcessError, ValueError, OSError, BoundaryError) as error:
        print(f"license boundary check failed: {error}", file=sys.stderr)
        return 1
    if errors:
        for error in errors:
            print(error, file=sys.stderr)
        return 1
    print("license boundary check passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
