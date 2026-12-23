# Threat model (foundation)

## Assets and trust boundaries

The user owns local game paths, future trainer manifests and save files. The Tauri webview is a lower-trust input source; Rust commands validate input and own the SQLite connection. Artwork is bundled locally. Bend has no account, telemetry, network service, updater endpoint, or remote script execution in v0.1.

## Current controls

- Tauri exposes the application commands, `core:default`, and scoped file-open and file-save dialog permissions to the main window.
- Selected paths still pass through native validation before import, export, save editing, or library storage.
- The desktop content security policy limits content to bundled resources and local IPC.
- Game names and profile values are bounded. Native game entries require an existing `.exe` path. Launch accepts only a stored library ID, rechecks its canonical executable path, and starts it directly without a shell or additional arguments.
- Database writes use parameterised SQL. Data lives in the application data directory.
- The sandbox save adapter accepts only bounded version 1 `.bendsave` data, checks for intervening file changes, creates a backup before replacing a file, and restricts restore to a backup beside the original. Named snapshots use validated names, stay beside the original, and do not alter the current save. Write, snapshot, and restore flows have native tests.
- Running-game detection compares the canonical executable path of a process with a local library entry when the user requests a refresh. It does not open a process handle for memory access.
- Targeted Steam discovery reads local registry and Steam manifest data only when requested. It accepts known app IDs, validates the installation folder, and verifies that the resolved executable stays inside the Steam library's common directory. A discovered game is a library candidate, not an approved trainer target.
- Executable inspection reads only the stored canonical `.exe` path, streams a bounded file into a SHA-256 digest on a background worker, and rejects files that change size or modification time during inspection. The digest stays local and is not a trainer compatibility verdict.
- Bend Lab can read a running sandbox process or a process whose canonical executable path exactly matches a local library entry. It rejects known system, security, launcher, and anti-cheat executables and verifies the PID, start time, and path before and after each scan. Scans request query and read rights only, close the handle after the operation, and are limited to committed private read/write pages, bytes, result count, region count, and elapsed time. The user initiates and can cancel each scan. Library scans and adjustments require explicit single-player eligibility acknowledgement; Bend cannot detect every online mode or protection layer. One manual adjustment can be active per workspace. Write commands request write and operation rights, check the prior value and writable region, verify the result, and restore only when the same process still holds the applied value. Library adjustments are not approved trainers or a compatibility guarantee.
- Direct-pointer search is read-only, scans at most 64 MiB per pass, limits results to 1,000, and permits offsets no greater than 4,096 bytes. Candidate pointers remain process-session observations, not compatibility evidence or automatic modifications.
- Trainer imports are bounded, strictly parsed `.bendtrainer` JSON and stored with a SHA-256 digest. Unknown fields and script content are rejected. Imported definitions are always unverified and never run automatically; manifest claims about authorship or compatibility are not trusted. Personal definitions are validated before storage. Sandbox definitions can be applied to a selected scan address. Library-game definitions additionally require an exact executable filename and SHA-256 match; the three targeted Steam games also require their current app and build IDs. The native engine verifies the expected current value and write. Neither build identity nor the user's acknowledgement proves gameplay-mode or trainer compatibility.

## Later gates

Before enabling automatic library-game trainer activation, require reviewed per-game profiles, stronger protected-process exclusions, lifecycle cleanup, and native integration tests for each supported version. Before enabling imported trainers or scripts, validate manifests, require review, and sandbox scripting. Before adding other save adapters, validate each format and test backup and restoration behaviour. Before distributing an updater, configure signed artifacts and verify recovery behaviour.

These gates are implementation requirements, not claims that the current version already provides them.
