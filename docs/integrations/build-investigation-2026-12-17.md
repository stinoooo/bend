# Initial installed-build investigation — 17 December 2026

These are executable observations from one Windows machine. Steam manifests and executable SHA-256 hashes were checked locally. They are **not** verified trainer integrations or compatibility promises.

| Game | Steam app ID | Observed Steam build ID | Executable version | Executable SHA-256 |
| --- | ---: | ---: | --- | --- |
| Blood of Rome | 2659460 | 27451366 | 1.028 | `c98d8d8105517e316b2fccbc218f0af5df4a8eb96b07155e5138bc3145be56b8` |
| Defilade | 5246700 | 27478399 | 1.0.0.0 | `7e5d74f3eef845d8e0463d6e323ab0c2ca26f0352f350731d427ffaa117cb9b5` |
| Norland | 1857090 | 26268245 | 0.6157.10308.0 | `5183f8c0e230d56cce9ac1138d652c9ae2ede78bc4f995b3acd5b7e0672d73d9` |

Steam lists [Blood of Rome](https://store.steampowered.com/app/2659460/Blood_of_Rome/) with single-player and online co-op, [Defilade](https://store.steampowered.com/app/5246700/Defilade/) with single-player and online modes, and [Norland](https://store.steampowered.com/app/1857090/Norland/) as single-player. The two mixed-mode games require a reliable gameplay-mode gate before a ready-made trainer could be offered. An acknowledgement alone does not establish such a gate.

During this investigation, Defilade's local Steam manifest advanced from build `27469861` to `27478399` while the executable hash remained unchanged. Content can change outside the executable. Bend therefore checks both the executable hash and the current Steam build ID before applying a targeted game's stored trainer definition.

Norland was launched and an existing save was loaded to inspect the UI. No stable value address, pointer path, pattern, or per-build trainer has been verified for any of the three games. Existing user saves must be preserved while testing.

On 18 December, a byte-for-byte disposable copy of that save was loaded. The game displayed 852,709 gold. A 64 MiB integer scan found no matches and reached its resource limit. A 512 MiB scan found one aligned candidate. Bend changed that candidate to 852,710 and verified the memory write, but the game's displayed gold remained 852,709. Bend then restored the original bytes. After a game restart, a continued 512 MiB scan found another candidate; Bend verified a temporary write to it, but no gold transaction was observed before the process exited. The disposable save was removed after confirming it still matched the original SHA-256. An unchanged display alone does not establish whether the underlying amount changed; both candidates remain unverified and must not be used in a trainer.

On 23 December, another byte-identical disposable copy was loaded with 852,709 displayed gold. The first two 512 MiB scan ranges found no match; the third found one aligned 32-bit candidate, which survived refinement while paused. Bend verified a temporary change from 852,709 to 853,709 at that address. After time resumed, the displayed amount fell to 852,649 and then 852,484 as the game processed gold changes; the added 1,000 was not reflected. Bend refused restoration because the candidate memory no longer held the replacement value. Norland then exited with a Windows application error (`0xc0000005`). The test does not establish whether the memory change caused that crash. No further Norland memory writes should be attempted until an unmodified baseline run and a controlled reproduction explain it. The original save retained SHA-256 `B5DB6B9D9C24435E17BB5A57F5E9FCBBD9D2BB0710C5DE53090FD6F5F21928A8`; the disposable copies were removed after their hashes matched it. This candidate is not a verified gold control and must not be used in a trainer.

A separate unmodified baseline run on 23 December loaded an identical day-26 save entry showing 852,709 gold at 18:55. No Bend process inspection or memory writes occurred during this run. After about 30 real seconds of simulation, the display showed 852,149 gold at 19:28; after about 75 seconds total, it showed 851,769 at 20:16. It later rose to 852,054 at 20:32. The game returned to its main menu and exited normally. No new Norland application error appeared in the Windows Application log. This confirms that the displayed amount can move in both directions during ordinary play and that this one baseline run survived beyond the earlier crash interval. It does not identify a usable gold address or establish whether the earlier write caused the crash. The original save retained the SHA-256 above; the uniquely named disposable copy for this run was removed after its hash matched the original. Memory writes remain suspended pending a controlled reproduction and semantic value verification.

## Local save vault

Bend discovers Blood of Rome `.sav` files in `%LOCALAPPDATA%\BloodofRome\Saved\SaveGames` and Norland `.norland` files in `%LOCALAPPDATA%\Strategy\saves`. The observed Blood files begin with the Unreal `GVAS` signature. The observed Norland files begin with a null-terminated numeric version string. Bend validates these headers and limits reads to 128 MB per file.

For these two games, the Save editor can create named byte-for-byte snapshots under Bend's local application data and restore a selected snapshot after checking the current save hash. It creates an automatic snapshot of the current file before restore and refuses restore while the associated game process is running. These binary formats are not yet decoded for structured editing. Cloud synchronization may propagate or overwrite a restored save.

On 23 December, the local Defilade Steam manifest reported build `27568766` and its executable SHA-256 was `96223DC08AC47C3BD19D0280850367D154B851689913CEE82DB9A189B58B2674`. These differ from the earlier observed build and hash. Neither fingerprint is a verified trainer integration.

Defilade has `front.json` and `defend.json` under `%APPDATA%\Godot\app_userdata\Defilade\campaigns`, but the game's **Saved Games** menu showed no saves while those files existed. They are not confirmed user save slots and Bend does not offer them in the save vault.

A single-player Skirmish RTS match was started from the game's Single Player menu in version `0.1.261`. Saving a named test match created `%APPDATA%\Godot\app_userdata\Defilade\saved_games\game\<16-hex-character slot>\g1.dsav`. The observed file was 29,519,790 bytes and began with `DFLSAVE1` followed by a little-endian version value of 1. Its bounded header also contains the name `Bend format test`, which Bend displays when valid while retaining the slot filename as the storage identity. Bend's vault discovers bounded `.dsav` files under this slot layout, validates the header, and supports byte-for-byte snapshots and guarded restore. The packaged desktop app discovered the test save, created a snapshot, restored it while Defilade was closed, and retained a before-restore snapshot; the displayed SHA-256 remained identical. Defilade then listed the restored slot and loaded it into a paused Skirmish RTS battle with the expected 150 tickets and 840 supply. The test save remains available locally. No gameplay field has been decoded. The menu's Single Player route is useful test context but does not independently prove a running process cannot participate in online play.

### Norland save layout observation — 23 December

Read-only inspection of the original day-26 save (SHA-256 `B5DB6B9D9C24435E17BB5A57F5E9FCBBD9D2BB0710C5DE53090FD6F5F21928A8`) found a 5,686,601-byte file. It begins with the null-terminated version string `0.5588.9777.0` and other binary metadata. A UTF-8 JSON object begins at byte offset 62 and ends at offset 3,865,005; a further binary section follows. The JSON object contains game-state sections including `buildings`, `budget`, and `actors`. The installed executable reports a different version, `0.6157.10308.0`.

This mixed format is not safely editable by replacing JSON alone. The following binary section, length fields, possible checksums, and version compatibility have not been established. Bend continues to treat Norland saves as opaque files for byte-for-byte snapshot and restore. A structured adapter requires a validated parser and writer, round-trip tests across supported versions, and a disposable-save game load before it can expose fields such as gold.

## Verification needed for each trainer

Bend Lab can inspect exact numeric, UTF-8, hex, and wildcard byte-pattern values in a registered running game. Numeric searches also support threshold ranges and sequential changed, unchanged, increased, and decreased refinement. A separate unknown-initial flow retains up to 4 MiB of numeric candidates from a chosen start address and can narrow them through those comparisons and an exact value. The Lab can show memory regions and manually re-read selected addresses. Exact and threshold scans can continue from their resource-limited cursor; the unknown-initial flow replaces its 4 MiB baseline when started again. Only exact signed 32-bit results can be adjusted. Threshold and comparison results require an exact signed 32-bit refinement before adjustment; other value types remain read-only. Floating-point scans use exact IEEE 754 representations, so rounded in-game displays may not correspond to the same bytes. These investigation tools do not validate a trainer for any of the three games.

1. Reproduce a clearly identified single-player game state using a disposable save or test profile.
2. Record the exact executable fingerprint and in-game version before scanning.
3. Identify the semantic gameplay value and rule out display-only and transient matches through several state changes.
4. Verify address resolution after a game restart and save reload, then test controlled application, disable, and restoration.
5. Test process termination, game updates, mismatched fingerprints, inaccessible memory, and value changes during restore.
6. Publish the trainer only with the tested build and precise limitations; retest after each game update.
