import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { FileJson, FolderOpen, Plus, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { pickLocalFile } from "./filePicker";
import "./TrainerLibrary.css";

type Adjustment = {
  id: string;
  name: string;
  description: string;
  valueType: "i32";
  expected: number;
  replacement: number;
  minimum: number;
  maximum: number;
};
type Trainer = {
  id: number;
  manifest: {
    schemaVersion: number;
    gameId: string;
    name: string;
    author: string;
    version: string;
    supportedExecutable: string;
    adjustments: Adjustment[];
  };
  sha256: string;
  importedAt: number;
  trust: "unverified_import";
};

export default function TrainerLibrary() {
  const [trainers, setTrainers] = useState<Trainer[]>([]);
  const [path, setPath] = useState("");
  const [busy, setBusy] = useState(false);

  async function reload() {
    setTrainers(await invoke<Trainer[]>("list_trainers"));
  }
  useEffect(() => {
    if (!isTauri()) return;
    void invoke<Trainer[]>("list_trainers")
      .then(setTrainers)
      .catch((error) => toast.error(String(error)));
  }, []);

  async function importFile(event: React.FormEvent) {
    event.preventDefault();
    if (!isTauri()) {
      toast.error("Trainer import is available in the Windows desktop app");
      return;
    }
    setBusy(true);
    try {
      await invoke<number>("import_trainer", { path });
      await reload();
      setPath("");
      toast.success("Trainer manifest imported for review");
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function addExample() {
    if (!isTauri()) {
      toast.error("Trainer examples are available in the Windows desktop app");
      return;
    }
    setBusy(true);
    try {
      await invoke<number>("install_example_trainer");
      await reload();
      toast.success("Sandbox example added for review");
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function remove(trainer: Trainer) {
    if (
      !window.confirm(
        `Remove ${trainer.manifest.name} from Bend? The source file will stay on your computer.`,
      )
    )
      return;
    setBusy(true);
    try {
      await invoke("remove_trainer", { id: trainer.id });
      await reload();
      toast.success("Trainer manifest removed");
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="settings-panel trainer-library">
      <div className="trainer-heading">
        <div>
          <h2>Local trainer manifests</h2>
          <p>
            Review versioned trainer definitions. Imported files are unverified
            and never run automatically.
          </p>
        </div>
        <button
          className="button secondary"
          onClick={addExample}
          disabled={busy}
        >
          <Plus size={16} /> Add sandbox example
        </button>
      </div>
      <form className="trainer-import" onSubmit={importFile}>
        <input
          aria-label="Trainer file path"
          value={path}
          required
          onChange={(event) => setPath(event.target.value)}
          placeholder="C:\path\to\trainer.bendtrainer"
        />
        <button
          type="button"
          className="button secondary"
          onClick={async () => {
            try {
              const chosen = await pickLocalFile(
                "Bend trainer manifests",
                "bendtrainer",
              );
              if (chosen) setPath(chosen);
            } catch (error) {
              toast.error(String(error));
            }
          }}
        >
          <FolderOpen size={16} /> Browse
        </button>
        <button className="button secondary" disabled={busy || !path.trim()}>
          <FileJson size={16} /> Import file
        </button>
      </form>
      {trainers.length === 0 ? (
        <p>No trainer manifests imported yet.</p>
      ) : (
        <div className="trainer-list">
          {trainers.map((trainer) => (
            <div className="trainer-item" key={trainer.id}>
              <div>
                <strong>{trainer.manifest.name}</strong>
                <small>
                  {trainer.manifest.gameId} · v{trainer.manifest.version} ·
                  claimed author: {trainer.manifest.author}
                </small>
                <span>
                  {trainer.manifest.adjustments.length} adjustment
                  {trainer.manifest.adjustments.length === 1 ? "" : "s"} ·
                  Unverified import · Inactive
                </span>
                <details>
                  <summary>Review definitions</summary>
                  {trainer.manifest.adjustments.map((item) => (
                    <p key={item.id}>
                      {item.name}: {item.expected} → {item.replacement} (
                      {item.valueType}, range {item.minimum}–{item.maximum}).{" "}
                      {item.description}
                    </p>
                  ))}
                </details>
              </div>
              <button
                className="icon-button"
                aria-label={`Remove ${trainer.manifest.name}`}
                disabled={busy}
                onClick={() => remove(trainer)}
              >
                <Trash2 size={17} />
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
