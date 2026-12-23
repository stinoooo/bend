# Bend

**Play your way.** Bend is a local-first Windows desktop application for organising single-player PC games and, over time, customising supported offline sessions.

## Current state

Version 0.1.0 provides a Tauri desktop shell, original visual identity, local game library, local profile storage, settings, read-only running-game detection, a separate Bend Lab workspace, and a narrow save editor for Bend's own sandbox game. Games can be added by executable path, launched, favourited, searched, and removed from the library. The Library can discover local Steam installations of Blood of Rome, Defilade, and Norland on demand and calculate a registered executable's SHA-256 fingerprint. Discovery reads Steam installation metadata and checks for the expected executable; neither discovery nor a fingerprint verifies trainer compatibility. The Active game view detects running executables that match library entries on demand. Bend Lab supports bounded typed scans for registered library games, plus 32-bit integer scans and one controlled value adjustment in the original sandbox process. Profiles store numeric values but do not apply them to games. The fictional worlds on Home are artwork concepts, not playable games or supported integrations.

Automatic trainer activation, structured save editing for commercial games, signed updates, and verified commercial game trainers are **not implemented**. Blood of Rome, Defilade, and Norland saves can be backed up and restored byte-for-byte; their fields are not decoded. Bend Lab provides bounded scans and one manually selected, verified signed 32-bit adjustment per workspace with conditional restore. The **Restore all active adjustments** action attempts both guarded restores and reports each result; it cannot safely restore a value that the game has since changed. Game-mode eligibility cannot be detected automatically; the user must confirm an eligible single-player session. Bend Lab can create, store, import, review, and export version 1 local trainer manifests. Sandbox definitions can be manually applied to a selected scan address; library-game definitions additionally require an exact executable SHA-256 match, and the three targeted Steam games require matching app and build IDs. See [the manifest format](docs/trainers/manifest-v1.md), [the integration candidates](docs/integrations/candidates.md), and [the roadmap](docs/ROADMAP.md).

## Bend Lab sandbox scan

Start the sandbox with `cargo run` from `apps/sandbox-game`, then open Bend Lab in the desktop app and refresh the process list. Select the sandbox PID, enter a signed 32-bit integer from the game's `status` output, and choose **New scan**. After the game value changes, enter the new value and choose **Refine results**. You can stop an active scan. The scan reads committed private read/write memory only and also stops at 64 MiB, 1,000 matches, or twelve seconds. Returned addresses are temporary observations, not stable trainer pointers. Select an address and enter a replacement value to make one sandbox adjustment. Bend verifies the old and new values. Restore is available while the same process still holds the applied value; if the game changes it, Bend refuses an unsafe restore. You can then explicitly forget the adjustment tracking. The restoration record is held in the running Bend application; closing Bend removes that record. Changes to live sandbox memory disappear when the process exits unless the game saves them. The scanner opens the process with query and read permissions; the adjustment command requests write permissions only for the sandbox.

## Bend Lab library scan

Add a game's exact executable to the Library, start it, then use **Library process investigation** in Bend Lab. Refresh, select the running game, confirm that the session is eligible for local single-player inspection, and choose a value type. Exact byte, signed 16-bit, signed 32-bit, signed 64-bit, 32-bit float, 64-bit double, UTF-8 text, hex byte, and byte pattern scans can be refined. Text, hex, and pattern scans match at any byte address, accept up to 64 bytes, and are read-only. Hex input can be contiguous or space-separated, such as `DE AD BE EF`. A byte pattern uses space-separated pairs and `??` wildcards, such as `48 8B ?? 90`, and requires at least one concrete byte. Only signed 32-bit results can be adjusted; other types remain read-only. Enter 64-bit integers as decimal text so they retain full precision. **New scan** and **Refine results** use a bounded, cancellable scanner. Each library scan reads at most 512 MiB of committed private read/write memory and stops after 1,000 matches or twelve seconds. **Scan next range** continues from a limited scan while the value is unchanged; accumulated results stop at 1,000 addresses. Filter matching addresses by hexadecimal fragment and move through results in pages of 100. Select an address and use **Read current value** to compare two manual observations without writing memory. Bend verifies the registered executable path, process ID, and start time for each operation. Results are temporary addresses. Select a signed 32-bit result and enter a replacement value to apply a single adjustment; Bend checks the current value and verifies the write. **Restore original** works while the same process still holds the applied value. If restoration is unsafe or the process has exited, **Forget tracking** clears the in-memory record without writing. Closing Bend also loses this record, so restore before closing if needed. No automatic activation or compatibility guarantee is provided. Do not use this tool in online, competitive, or anti-cheat protected sessions.

For numeric library scans, **Refine by comparison** checks each retained address against its value at the previous scan. Changed and unchanged compare raw bytes; increased and decreased compare typed numbers. Each refinement updates the baseline for surviving addresses. Unreadable addresses are dropped, and the in-memory history is limited to 1,000 addresses and discarded when Bend closes. New scans also support greater than, less than, and inclusive between numeric bounds. Threshold and comparison results are read-only until an exact refine establishes the current signed 32-bit value. **Inspect regions** shows up to 100 memory regions per page using query permission only; the scannable flag reflects the scanner's committed private read/write filter. **Unknown initial value** captures up to 4 MiB from a chosen hexadecimal start address, retains its numeric candidates in memory, and supports successive changed, unchanged, increased, and decreased comparisons. It shows at most 1,000 addresses per pass. An exact refine moves matching addresses into the standard results; only a verified signed 32-bit match can be considered for a manual adjustment.

A selected scan result can be saved as an address note with a description and optional group. Notes are kept in local SQLite storage for the registered game and exact process session. Bend can re-read a note only while that same process instance is running and the user has confirmed an eligible session. Notes from earlier sessions remain visible for investigation, but their absolute addresses are not reused for writes or treated as stable pointers.

## Sandbox game and saves

The original command-line sandbox in `apps/sandbox-game` supports travel, gathering, rest, and save/load. Run it with `cargo run` from that folder; type `help` for commands. Its `.bendsave` files use a version 1 JSON format. In the Bend desktop Save editor, enter the full path to a `.bendsave` file to preview it, edit bounded numeric fields, and save. Bend creates a same-folder backup before replacement and lists valid backups for later restoration. You can also create a named snapshot without changing the current save. Snapshot names use letters, numbers, spaces, hyphens, and underscores; spaces appear as hyphens in backup history. Export copy writes the current, validated save to a new `.bendsave` path and refuses to overwrite an existing file. Close the sandbox before editing its save.

## Run locally

Requires Windows 11 x64, Rust stable with the MSVC toolchain, Node.js, Microsoft C++ Build Tools, and WebView2.

```powershell
cd apps/desktop
npm ci
npm run tauri dev
```

For a browser layout preview, run `npm run dev`. The preview uses browser local storage; the desktop build stores data in a versioned SQLite database in the application data directory. The Windows desktop app offers native file pickers for game executables, sandbox saves, and trainer manifests. The native backend validates selected paths before using them.

The Library's Launch button starts the stored executable directly from its installation directory after a fresh path check. Some storefront games require their own launcher or arguments and may need to be started from that storefront instead. Launch does not activate a trainer.

## Checks

```powershell
cd apps/desktop
npm run build
npm run lint
cd src-tauri
cargo test
cd ../../sandbox-game
cargo test
```

The application is unsigned in development. Local NSIS and MSI development installers have been built successfully, but no signing certificate, update endpoint, or update-signing key is configured. Do not distribute those artifacts as a signed public release.
