# Product roadmap

| Release | Theme | Acceptance target | Status |
| --- | --- | --- | --- |
| v0.1 | Bend Foundation | Desktop shell, identity, local storage, safe boundaries | In progress |
| v0.2 | Bend Library | Discovery, compatibility, reviewed profiles, verification | On-demand process detection, targeted Steam discovery, executable fingerprint inspection, and direct launch implemented; trainer support planned |
| v0.3 | Bend Saves | Supported adapters, backups, restore, comparison | Sandbox adapter and byte-for-byte local save vault for three requested games; structured commercial save editing remains planned |
| v0.5 | Bend Lab | Controlled memory investigation and trainer development | Sandbox and registered-library scans with one verified manual adjustment per workspace, and local manifest authoring/import/export/manual build-bound application implemented; automatic activation planned |
| v1.0 | Public release | Reviewed offline integrations, signed installer, updates, documentation | Planned |

Bend's everyday workspace remains simple. Bend Lab contains technical investigation, authoring, scripting, and diagnostics. Both will share the same native engine when those capabilities are ready.

## v0.1 acceptance notes

- Desktop shell and navigation: implemented.
- Local SQLite storage for games, profiles, and preferences: implemented.
- Original campaign and fictional-world artwork: implemented.
- Native process and memory engine: sandbox and registered-library process identification, bounded exact byte, 16-bit, 32-bit, 64-bit, float, double, UTF-8 text, hex byte, and wildcard byte-pattern scans for registered library games, plus threshold scans, bounded unknown-initial numeric scans, sequential changed, unchanged, increased, and decreased refinement, read-only memory-region inspection, direct-pointer candidate search, and read-only inspection of manually supplied pointer chains. One verified manual 32-bit integer adjustment per workspace is implemented; other scan types are read-only and reviewed game-specific integrations are pending.
- Targeted Steam discovery: implemented for three requested games; compatibility unverified.
- Executable SHA-256 inspection: implemented on demand for registered games; observed builds documented, trainer behavior unverified.
- Controlled sandbox target: command-line game, native scan, and one direct adjustment path implemented.
- Threat model: documented in `docs/security/threat-model.md`.

Do not treat the later milestones as shipped because their navigation destinations exist.

## Release prerequisites

The owner does not yet have a code-signing certificate or update-signing key. Signed installers and automatic updates remain blocked until credentials, a trusted update endpoint, and recovery testing are available. See [integration candidates](integrations/candidates.md) for the initial commercial game research queue.
