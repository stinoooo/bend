# Trainer manifest version 1

Bend Lab accepts local `.bendtrainer` JSON files up to 256 KiB. See [the sandbox example](../../trainers/examples/sandbox-probe.bendtrainer) for a complete document. You can create a personal definition in Bend Lab, import an existing file, review definitions, and export a copy. Imports and personal definitions are stored in the local SQLite database. No definition executes automatically. For Bend Sandbox Game only, a reviewed definition can be applied manually to an address the user selected from an exact scan. This uses the same verified, single-adjustment sandbox engine as direct value editing.

Required top-level fields:

| Field | Meaning |
| --- | --- |
| `schemaVersion` | Must be `1` |
| `gameId` | Game identifier, 1–100 characters |
| `name` | Trainer display name, 1–100 characters |
| `author` | Claimed author, 1–100 characters; import does not verify identity |
| `version` | Trainer version label, 1–30 characters |
| `supportedExecutable` | Executable filename ending in `.exe`, without directories |
| `adjustments` | 1–64 definitions |

Each adjustment requires a unique lowercase `id` of up to 50 letters, digits, hyphens, or underscores; a `name`; an optional description (the field is required but may be empty); `valueType: "i32"`; `expected` and `replacement` signed 32-bit integers; and `minimum` and `maximum` bounds containing both values. Unknown fields are rejected, including script references. This initial schema records intent; it has no address locator or game fingerprint. A later schema must add verified resolution and compatibility data before automatic activation is allowed.

Every imported manifest is labeled **Unverified import** regardless of its claimed author. Definitions created in Bend Lab are labeled **Personal**; the author is whatever the user entered and is not verified. Exports refuse to overwrite existing files. Bend does not infer a signature, safety, game-mode compatibility, or working trainer from successful creation or import. The bundled sandbox example is development content, not a commercial game integration.
