# Initial game integration candidates

The user selected these Windows games for future individually tested single-player trainers. Steam installation discovery is implemented for the executable paths listed in `apps/desktop/src-tauri/src/steam.rs`. Discovery means Bend can offer a local library entry; it does **not** mean memory or save compatibility has been established.

| Game | Steam app ID | Store page | Current Bend status |
| --- | ---: | --- | --- |
| Blood of Rome | 2659460 | [Steam](https://store.steampowered.com/app/2659460/Blood_of_Rome/) | Installation discovery only |
| Defilade | 5246700 | [Steam](https://store.steampowered.com/app/5246700/Defilade/) | Installation discovery only |
| Norland | 1857090 | [Steam](https://store.steampowered.com/app/1857090/Norland/) | Installation discovery only |

Blood of Rome and Defilade advertise online modes alongside single-player. Any future trainer for either game must be evaluated against the current game build and its single-player mode. Bend must not imply that local installation detection establishes a safe gameplay mode. Norland also requires per-build compatibility testing before trainer controls are offered.

For each candidate, record a reproducible test plan, executable fingerprint, supported build, observed behaviour, and rollback limitations before claiming an integration. Bend's Library can now calculate a local executable SHA-256 fingerprint on demand. A matching fingerprint identifies a file build; it does not prove a trainer works. The three installed builds inspected during development are recorded in [the build investigation](build-investigation-2026-12-17.md). Use the original Bend artwork for library presentation unless real game artwork is licensed for redistribution.
