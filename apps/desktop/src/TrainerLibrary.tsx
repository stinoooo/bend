import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { Download, FileJson, FolderOpen, Plus, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { pickExportPath, pickLocalFile } from "./filePicker";
import TrainerEditor from "./TrainerEditor";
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
    supportedSha256?: string;
    supportedSteamAppId?: number;
    supportedSteamBuildId?: string;
    adjustments: Adjustment[];
  };
  sha256: string;
  importedAt: number;
  trust: "unverified_import" | "personal";
};

type SandboxTarget = {
  pid: number;
  startTime: number;
  address: string;
  value: number;
};
type AppliedAdjustment = {
  pid: number;
  startTime: number;
  address: string;
  original: number;
  replacement: number;
};

export default function TrainerLibrary({
  target,
  onApplied,
}: {
  target: SandboxTarget | null;
  onApplied: (adjustment: AppliedAdjustment) => void;
}) {
  const [trainers, setTrainers] = useState<Trainer[]>([]);
  const [path, setPath] = useState("");
  const [busy, setBusy] = useState(false);
  const [creating, setCreating] = useState(false);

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

  async function exportFile(trainer: Trainer) {
    setBusy(true);
    try {
      const filename =
        trainer.manifest.name
          .toLowerCase()
          .replace(/[^a-z0-9_-]+/g, "-")
          .replace(/^-|-$/g, "") || "trainer";
      const destination = await pickExportPath(
        `${filename}.bendtrainer`,
        "Bend trainer manifests",
        "bendtrainer",
      );
      if (!destination) return;
      await invoke<string>("export_trainer", { id: trainer.id, destination });
      toast.success("Trainer definition exported");
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function applyDefinition(trainer: Trainer, item: Adjustment) {
    if (!target) return;
    const warning =
      trainer.trust === "unverified_import"
        ? "This imported definition is unverified. Review its values before continuing.\n\n"
        : "";
    if (
      !window.confirm(
        `${warning}Apply ${item.name} from ${trainer.manifest.name} to sandbox address 0x${target.address}?\n\nExpected: ${item.expected}\nReplacement: ${item.replacement}\n\nBend will verify the old and new values.`,
      )
    )
      return;
    setBusy(true);
    try {
      const applied = await invoke<AppliedAdjustment>(
        "apply_sandbox_trainer_adjustment",
        {
          id: trainer.id,
          adjustmentId: item.id,
          pid: target.pid,
          startTime: target.startTime,
          address: target.address,
        },
      );
      onApplied(applied);
      toast.success("Sandbox trainer value applied and verified");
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
        <div className="trainer-heading-actions">
          <button
            className="button primary"
            onClick={() => setCreating(true)}
            disabled={busy || creating}
          >
            <Plus size={16} /> Create trainer
          </button>
          <button
            className="button secondary"
            onClick={addExample}
            disabled={busy}
          >
            Add sandbox example
          </button>
        </div>
      </div>
      {creating && (
        <TrainerEditor onCreated={reload} onClose={() => setCreating(false)} />
      )}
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
                  {trainer.trust === "personal" ? "author" : "claimed author"}:{" "}
                  {trainer.manifest.author}
                </small>
                <span>
                  {trainer.manifest.adjustments.length} adjustment
                  {trainer.manifest.adjustments.length === 1 ? "" : "s"} ·
                  {trainer.trust === "personal"
                    ? "Personal"
                    : "Unverified import"}{" "}
                  · Inactive
                </span>
                {trainer.manifest.supportedSha256 && (
                  <small title={trainer.manifest.supportedSha256}>
                    Bound to executable SHA-256{" "}
                    {trainer.manifest.supportedSha256}
                  </small>
                )}
                {trainer.manifest.supportedSteamAppId && (
                  <small>
                    Steam app {trainer.manifest.supportedSteamAppId} · build{" "}
                    {trainer.manifest.supportedSteamBuildId}
                  </small>
                )}
                <details>
                  <summary>Review definitions</summary>
                  {trainer.manifest.adjustments.map((item) => (
                    <div className="trainer-definition" key={item.id}>
                      <p>
                        {item.name}: {item.expected} → {item.replacement} (
                        {item.valueType}, range {item.minimum}–{item.maximum}).{" "}
                        {item.description}
                      </p>
                      {target &&
                        trainer.manifest.gameId === "bend-sandbox-game" &&
                        trainer.manifest.supportedExecutable.toLowerCase() ===
                          "bend-sandbox-game.exe" &&
                        item.expected === target.value && (
                          <button
                            className="button secondary"
                            disabled={busy}
                            onClick={() => applyDefinition(trainer, item)}
                          >
                            Apply to selected sandbox address
                          </button>
                        )}
                    </div>
                  ))}
                </details>
              </div>
              <div className="trainer-item-actions">
                <button
                  className="icon-button"
                  aria-label={`Export ${trainer.manifest.name}`}
                  disabled={busy}
                  onClick={() => exportFile(trainer)}
                >
                  <Download size={17} />
                </button>
                <button
                  className="icon-button"
                  aria-label={`Remove ${trainer.manifest.name}`}
                  disabled={busy}
                  onClick={() => remove(trainer)}
                >
                  <Trash2 size={17} />
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
