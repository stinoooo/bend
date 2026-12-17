import { useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import {
  BookmarkPlus,
  Download,
  FolderOpen,
  RotateCcw,
  Save,
  ShieldCheck,
} from "lucide-react";
import { toast } from "sonner";
import { pickExportPath, pickLocalFile } from "./filePicker";
import "./SandboxSaveEditor.css";
import GameSaveVault from "./GameSaveVault";

type SandboxSave = {
  format: string;
  version: number;
  health: number;
  stamina: number;
  currency: number;
  experience: number;
  movement_speed: number;
  resource_consumption: number;
  inventory: string[];
  turn: number;
};
type Preview = { save: SandboxSave; hash: string };
type Backup = { path: string; modifiedSeconds: number; label: string | null };
const fields: {
  key: keyof SandboxSave;
  label: string;
  min: number;
  max: number;
  step: number;
}[] = [
  { key: "health", label: "Health", min: 0, max: 100, step: 1 },
  { key: "stamina", label: "Stamina", min: 0, max: 100, step: 1 },
  { key: "currency", label: "Currency", min: 0, max: 2147483647, step: 1 },
  { key: "experience", label: "Experience", min: 0, max: 2147483647, step: 1 },
  {
    key: "movement_speed",
    label: "Movement speed",
    min: 0.1,
    max: 5,
    step: 0.1,
  },
  {
    key: "resource_consumption",
    label: "Resource consumption",
    min: 0.1,
    max: 5,
    step: 0.1,
  },
];

export default function SandboxSaveEditor() {
  const [path, setPath] = useState("");
  const [preview, setPreview] = useState<Preview | null>(null);
  const [edited, setEdited] = useState<SandboxSave | null>(null);
  const [backups, setBackups] = useState<Backup[]>([]);
  const [snapshotName, setSnapshotName] = useState("");
  const [busy, setBusy] = useState(false);

  async function open(event: React.FormEvent) {
    event.preventDefault();
    if (!isTauri()) {
      toast.error("Open the desktop app to read a local save file");
      return;
    }
    setBusy(true);
    try {
      const [result, history] = await Promise.all([
        invoke<Preview>("preview_sandbox_save", { path }),
        invoke<Backup[]>("list_sandbox_backups", { path }),
      ]);
      setPreview(result);
      setEdited({ ...result.save });
      setBackups(history);
      toast.success("Save opened for preview");
    } catch (error) {
      toast.error(String(error));
      setPreview(null);
      setEdited(null);
      setBackups([]);
    } finally {
      setBusy(false);
    }
  }

  async function write() {
    if (!preview || !edited) return;
    setBusy(true);
    try {
      await invoke<string>("write_sandbox_save", {
        path,
        save: edited,
        expectedHash: preview.hash,
      });
      const result = await invoke<Preview>("preview_sandbox_save", { path });
      const history = await invoke<Backup[]>("list_sandbox_backups", { path });
      setPreview(result);
      setEdited({ ...result.save });
      setBackups(history);
      toast.success("Save updated; original backed up");
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function restore(backupPath: string) {
    if (
      !preview ||
      !window.confirm(
        "Restore this backup? Bend will back up the current version first.",
      )
    )
      return;
    setBusy(true);
    try {
      await invoke<string>("restore_sandbox_backup", {
        path,
        backupPath,
        expectedHash: preview.hash,
      });
      const result = await invoke<Preview>("preview_sandbox_save", { path });
      const history = await invoke<Backup[]>("list_sandbox_backups", { path });
      setPreview(result);
      setEdited({ ...result.save });
      setBackups(history);
      toast.success("Previous save restored");
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function snapshot() {
    if (!preview || !snapshotName.trim()) return;
    setBusy(true);
    try {
      await invoke<string>("snapshot_sandbox_save", {
        path,
        label: snapshotName,
        expectedHash: preview.hash,
      });
      setBackups(await invoke<Backup[]>("list_sandbox_backups", { path }));
      setSnapshotName("");
      toast.success("Snapshot saved without changing the game save");
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function exportCopy() {
    if (!preview) return;
    setBusy(true);
    try {
      const defaultPath = path.replace(/\.bendsave$/i, "-export.bendsave");
      const destination = await pickExportPath(defaultPath);
      if (!destination) return;
      await invoke<string>("export_sandbox_save", {
        path,
        destination,
        expectedHash: preview.hash,
      });
      toast.success("Save copy exported");
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <div className="heading">
        <div>
          <span className="eyebrow">LOCAL SAVES</span>
          <h1>Save editor</h1>
          <p>Manage supported local saves and edit Bend Sandbox Game saves.</p>
        </div>
      </div>
      <GameSaveVault />
      <div className="settings-panel">
        <h2>Open a sandbox save</h2>
        <p>
          Close the sandbox game before editing. Only its version 1 .bendsave
          format is supported.
        </p>
        <form className="save-open" onSubmit={open}>
          <input
            aria-label="Save file path"
            required
            value={path}
            onChange={(event) => {
              setPath(event.target.value);
              setPreview(null);
              setEdited(null);
              setBackups([]);
            }}
            placeholder="C:\path\to\game.bendsave"
          />
          <button
            type="button"
            className="button secondary"
            onClick={async () => {
              try {
                const chosen = await pickLocalFile(
                  "Bend Sandbox saves",
                  "bendsave",
                );
                if (chosen) {
                  setPath(chosen);
                  setPreview(null);
                  setEdited(null);
                  setBackups([]);
                }
              } catch (error) {
                toast.error(String(error));
              }
            }}
          >
            <FolderOpen size={16} /> Browse
          </button>
          <button className="button primary" disabled={busy}>
            Preview save
          </button>
        </form>
      </div>
      {preview && edited && (
        <div className="settings-panel">
          <div className="save-header">
            <div>
              <h2>Sandbox save · turn {edited.turn}</h2>
              <p>
                Review changes before writing. This edit is persistent until
                restored.
              </p>
            </div>
            <ShieldCheck color="var(--green)" />
          </div>
          <div className="save-fields">
            {fields.map((field) => (
              <label key={field.key}>
                {field.label}
                <input
                  type="number"
                  min={field.min}
                  max={field.max}
                  step={field.step}
                  value={edited[field.key] as number}
                  onChange={(event) =>
                    setEdited({
                      ...edited,
                      [field.key]: Number(event.target.value),
                    })
                  }
                />
                <small>Original: {preview.save[field.key] as number}</small>
              </label>
            ))}
          </div>
          <div className="save-inventory">
            <strong>Inventory</strong>
            <span>
              {edited.inventory.length ? edited.inventory.join(", ") : "Empty"}
            </span>
          </div>
          <div className="save-actions">
            <button
              className="button secondary"
              disabled={busy}
              onClick={exportCopy}
            >
              <Download size={16} /> Export copy
            </button>
            <button
              className="button primary"
              disabled={
                busy ||
                fields.every(
                  (field) => edited[field.key] === preview.save[field.key],
                )
              }
              onClick={write}
            >
              <Save size={16} /> Save changes
            </button>
          </div>
        </div>
      )}
      {preview && (
        <div className="settings-panel">
          <h2>Backup history</h2>
          <div className="save-open">
            <input
              aria-label="Snapshot name"
              value={snapshotName}
              maxLength={40}
              placeholder="Snapshot name"
              onChange={(event) => setSnapshotName(event.target.value)}
            />
            <button
              className="button secondary"
              disabled={busy || !snapshotName.trim()}
              onClick={snapshot}
            >
              <BookmarkPlus size={16} /> Create snapshot
            </button>
          </div>
          {backups.length === 0 ? (
            <p>No backups for this save yet.</p>
          ) : (
            <div className="backup-list">
              {backups.map((backup) => (
                <div className="backup-item" key={backup.path}>
                  <div>
                    <strong>
                      {backup.label ? `${backup.label} · ` : "Automatic · "}
                      {new Date(backup.modifiedSeconds * 1000).toLocaleString()}
                    </strong>
                    <small title={backup.path}>{backup.path}</small>
                  </div>
                  <button
                    className="button secondary"
                    disabled={busy}
                    onClick={() => restore(backup.path)}
                  >
                    <RotateCcw size={15} /> Restore
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </>
  );
}
