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
- Bend Lab can open only a running `bend-sandbox-game.exe` process for memory investigation. It verifies the PID and process start time before and after each scan, requests query and read rights only, and closes the handle after the operation. Exact 32-bit scans are limited to committed private read/write pages and bounded by bytes, result count, region count, and elapsed time. The user initiates and can cancel each scan. One direct sandbox adjustment can be active: the write command requests write and operation rights, checks the prior value and region, verifies the result, and restores only when the process and current value still match. No commercial game process attachment or memory modification is available.
- Trainer imports are bounded, strictly parsed `.bendtrainer` JSON and stored with a SHA-256 digest. Unknown fields and script content are rejected. Imported definitions are always unverified and never run automatically; manifest claims about authorship or compatibility are not trusted. Personal definitions are validated before storage. Only sandbox definitions can be applied, after the user scans and selects an address and reviews the values. The native engine loads those values from SQLite, verifies the expected current value, and verifies the write.

## Later gates

Before enabling broader process attachment, add protected-process exclusions, lifecycle cleanup, cancellation, and native integration tests for each supported game. Before enabling imported trainers or scripts, validate manifests, require review, and sandbox scripting. Before adding other save adapters, validate each format and test backup and restoration behaviour. Before distributing an updater, configure signed artifacts and verify recovery behaviour.

These gates are implementation requirements, not claims that the current version already provides them.
