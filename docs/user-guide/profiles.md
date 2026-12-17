# Profiles

Profiles store named numeric values locally. They are inactive until a compatible trainer applies them; opening Bend never applies a profile automatically.

Use **New profile** to create one, **Edit** to rename or adjust its values, or the copy control to duplicate it. The import and export controls in the Windows desktop app use `.bendprofile` files. Export creates a new file and does not overwrite an existing one. Import accepts only version 1 Bend profile JSON files up to 64 KB, with finite numeric values and bounded names and keys.

An exported file records the associated game's name rather than its local database ID. During import, Bend links the profile only when exactly one game in the local library has that name. Otherwise it imports the values without a game link and shows a notice so the game can be selected in **Edit**.

Profile values are user-defined data. Applying them to a game requires a compatible, verified trainer adjustment; a matching name alone does not establish a memory address or a safe gameplay mode.
