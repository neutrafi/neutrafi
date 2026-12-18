# Quarantined e2e tests

A quarantined test is a browser test that is flaky. It keeps running, but it
no longer gates merges.

**Proposed policy (14 days, not yet adopted):** each quarantined test must be
fixed or deleted within 14 days of the date it was added to the table below.

## How it works

- Tag the test title with `@quarantine`, for example
  `test('menu opens @quarantine', …)`.
- Normal CI runs `playwright test --grep-invert @quarantine`, so quarantined
  tests are skipped in the gating run.
- The nightly workflow (`.github/workflows/nightly.yml`) runs only the
  quarantined tests, with `--grep @quarantine`.
- Every normal CI run writes the number of tests that passed only on retry to
  its job summary. Playwright marks those tests as flaky.

## Listed tests

Add a row in the same change that adds the tag.

| Test   | Added | Reason | Issue |
| ------ | ----- | ------ | ----- |
| _none_ |       |        |       |
