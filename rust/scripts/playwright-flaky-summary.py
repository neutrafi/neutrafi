#!/usr/bin/env python3
"""Write a Markdown summary of e2e tests that passed only on retry.

Usage: python3 -I rust/scripts/playwright-flaky-summary.py <e2e-results.json>

Playwright's JSON reporter marks such tests with status "flaky". The output
goes to $GITHUB_STEP_SUMMARY in CI. A missing report is not an error: the run
may have failed before any test started.
"""

import json
import sys
from pathlib import Path


def walk(suite: dict, prefix: str, flaky: list[str]) -> None:
    title = suite.get("title", "")
    path = f"{prefix} › {title}" if prefix and title else (prefix or title)
    for spec in suite.get("specs", []):
        for test in spec.get("tests", []):
            if test.get("status") == "flaky":
                flaky.append(f"{path} › {spec.get('title', '')}".strip(" ›"))
    for child in suite.get("suites", []):
        walk(child, path, flaky)


def main(argv: list[str]) -> int:
    if len(argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    report_path = Path(argv[1])
    print("## E2E retry summary")
    if not report_path.is_file():
        print("No e2e report was written, so no retry data is available.")
        return 0

    report = json.loads(report_path.read_text(encoding="utf-8"))
    flaky: list[str] = []
    for suite in report.get("suites", []):
        walk(suite, "", flaky)

    print(f"{len(flaky)} test(s) passed only on retry (Playwright marks them flaky).")
    for name in flaky:
        print(f"- {name}")
    if flaky:
        print()
        print(
            "Fix each one, or tag it `@quarantine` and list it in "
            "`rust/ui/e2e/QUARANTINE.md`."
        )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
