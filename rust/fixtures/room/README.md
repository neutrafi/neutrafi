# Room fixtures

All files here are synthetic and written by Neutrafi contributors for tests.
No third-party microphone calibration, target curve, room measurement or
proprietary project export is included.

| Path | Purpose |
|---|---|
| `mic/synthetic-umik-90.txt` | REW/UMIK-shaped two-column calibration with `Sens Factor`/`SERNO` header. Synthetic values only. |
| `rew/synthetic-response.txt` | REW text export with frequency, SPL and phase columns. Synthetic values only. |
| `profile/example-room-profile.json` | Synthetic version-1 room-profile document matching the profile schema. Paths/hashes are placeholders. |
| `ir/` | Reserved for small generated test IRs; tests write WAVs to the system temp directory so no binary fixtures are required. |
