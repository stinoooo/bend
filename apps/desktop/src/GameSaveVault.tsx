import { useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { BookmarkPlus, RefreshCw, RotateCcw } from "lucide-react";
import { toast } from "sonner";
import "./SandboxSaveEditor.css";

type Game = "blood-of-rome" | "defilade" | "norland";
type SaveInfo = {
  name: string;
  displayTitle: string | null;
  sizeBytes: number;
  modifiedSeconds: number;
  sha256: string;
  format: string;
};
type SnapshotInfo = {
  name: string;
  sizeBytes: number;
  modifiedSeconds: number;
  sha256: string;
};

export default function GameSaveVault() {
  const [game, setGame] = useState<Game>("blood-of-rome");
  const [saves, setSaves] = useState<SaveInfo[]>([]);
  const [selected, setSelected] = useState<SaveInfo | null>(null);
  const [snapshots, setSnapshots] = useState<SnapshotInfo[]>([]);
  const [label, setLabel] = useState("");
  const [busy, setBusy] = useState(false);

  async function refresh(nextGame: Game = game) {
    if (!isTauri()) {
      toast.error("Open the Windows desktop app to inspect local saves");
      return;
    }
    setBusy(true);
    try {
      const entries = await invoke<SaveInfo[]>("list_game_saves", {
        game: nextGame,
      });
      setSaves(entries);
      const current = entries.find((entry) => entry.name === selected?.name);
      setSelected(current ?? null);
      setSnapshots(
        current
          ? await invoke<SnapshotInfo[]>("list_game_snapshots", {
              game: nextGame,
              saveName: current.name,
            })
          : [],
      );
    } catch (error) {
      setSaves([]);
      setSelected(null);
      setSnapshots([]);
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function select(save: SaveInfo) {
    setSelected(save);
    setBusy(true);
    try {
      setSnapshots(
        await invoke<SnapshotInfo[]>("list_game_snapshots", {
          game,
          saveName: save.name,
        }),
      );
    } catch (error) {
      setSnapshots([]);
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function snapshot() {
    if (!selected || !label.trim()) return;
    setBusy(true);
    try {
      await invoke("snapshot_game_save", {
        game,
        saveName: selected.name,
        label,
        expectedHash: selected.sha256,
      });
      setSnapshots(
        await invoke<SnapshotInfo[]>("list_game_snapshots", {
          game,
          saveName: selected.name,
        }),
      );
      setLabel("");
      toast.success("Snapshot saved in Bend's local vault");
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function restore(snapshotName: string) {
    if (
      !selected ||
      !window.confirm(
        `Restore ${selected.name} from this snapshot? Close the game first. Bend will snapshot the current save before restoring. Cloud synchronization may propagate the restored file.`,
      )
    )
      return;
    setBusy(true);
    try {
      await invoke("restore_game_snapshot", {
        game,
        saveName: selected.name,
        snapshotName,
        expectedHash: selected.sha256,
      });
      toast.success("Save restored; previous version retained in the vault");
      await refresh();
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="settings-panel">
      <h2>Game save vault</h2>
      <p>
        Discover and back up local saves for Blood of Rome, Defilade, and
        Norland. Saves are preserved byte for byte; structured editing is not
        available for these formats yet. Restoring is persistent, and cloud sync
        may copy or overwrite the result.
      </p>
      <div className="save-open">
        <select
          aria-label="Game"
          value={game}
          onChange={(event) => {
            const nextGame = event.target.value as Game;
            setGame(nextGame);
            setSaves([]);
            setSelected(null);
            setSnapshots([]);
            void refresh(nextGame);
          }}
        >
          <option value="blood-of-rome">Blood of Rome</option>
          <option value="defilade">Defilade</option>
          <option value="norland">Norland</option>
        </select>
        <button
          className="button secondary"
          onClick={() => refresh()}
          disabled={busy}
        >
          <RefreshCw size={16} /> {busy ? "Checking…" : "Find saves"}
        </button>
      </div>
      {saves.length === 0 && (
        <p>No saves listed. Select a game and find saves.</p>
      )}
      <div className="backup-list">
        {saves.map((save) => (
          <button
            className="vault-save"
            key={save.name}
            onClick={() => select(save)}
            aria-pressed={selected?.name === save.name}
          >
            <strong>{save.displayTitle ?? save.name}</strong>
            <small>
              {save.displayTitle && <>{save.name} · </>}
              {save.format} · {(save.sizeBytes / 1024 / 1024).toFixed(1)} MB ·{" "}
              {new Date(save.modifiedSeconds * 1000).toLocaleString()}
            </small>
          </button>
        ))}
      </div>
      {selected && (
        <>
          <div className="save-header vault-heading">
            <div>
              <h3>{selected.displayTitle ?? selected.name}</h3>
              <p>
                {selected.displayTitle && <>{selected.name} · </>}
                SHA-256: <code>{selected.sha256}</code>
              </p>
            </div>
          </div>
          <div className="save-open">
            <input
              aria-label="Snapshot label"
              placeholder="Snapshot label"
              value={label}
              maxLength={40}
              onChange={(event) => setLabel(event.target.value)}
            />
            <button
              className="button primary"
              disabled={busy || !label.trim()}
              onClick={snapshot}
            >
              <BookmarkPlus size={16} /> Create snapshot
            </button>
          </div>
          <h3>Snapshot history</h3>
          {snapshots.length === 0 && <p>No snapshots for this save yet.</p>}
          <div className="backup-list">
            {snapshots.map((item) => (
              <div className="backup-item" key={item.name}>
                <div>
                  <strong>{item.name}</strong>
                  <small>
                    {new Date(item.modifiedSeconds * 1000).toLocaleString()} ·{" "}
                    {(item.sizeBytes / 1024 / 1024).toFixed(1)} MB ·{" "}
                    {item.sha256.slice(0, 12)}…
                  </small>
                </div>
                <button
                  className="button secondary"
                  disabled={busy}
                  onClick={() => restore(item.name)}
                >
                  <RotateCcw size={15} /> Restore
                </button>
              </div>
            ))}
          </div>
        </>
      )}
    </div>
  );
}
