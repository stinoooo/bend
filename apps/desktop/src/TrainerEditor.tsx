import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Plus, Trash2 } from "lucide-react";
import { toast } from "sonner";

type AdjustmentDraft = {
  id: string;
  name: string;
  description: string;
  expected: string;
  replacement: string;
  minimum: string;
  maximum: string;
};

const emptyAdjustment = (): AdjustmentDraft => ({
  id: "",
  name: "",
  description: "",
  expected: "",
  replacement: "",
  minimum: "-2147483648",
  maximum: "2147483647",
});

export default function TrainerEditor({
  onCreated,
  onClose,
}: {
  onCreated: () => Promise<void>;
  onClose: () => void;
}) {
  const [gameId, setGameId] = useState("");
  const [name, setName] = useState("");
  const [author, setAuthor] = useState("");
  const [version, setVersion] = useState("1.0.0");
  const [executable, setExecutable] = useState("");
  const [supportedSha256, setSupportedSha256] = useState("");
  const [adjustments, setAdjustments] = useState<AdjustmentDraft[]>([
    emptyAdjustment(),
  ]);
  const [busy, setBusy] = useState(false);

  function update(index: number, patch: Partial<AdjustmentDraft>) {
    setAdjustments((current) =>
      current.map((item, position) =>
        position === index ? { ...item, ...patch } : item,
      ),
    );
  }

  async function create(event: React.FormEvent) {
    event.preventDefault();
    const numeric = adjustments.map((item) => ({
      ...item,
      valueType: "i32" as const,
      expected: Number(item.expected),
      replacement: Number(item.replacement),
      minimum: Number(item.minimum),
      maximum: Number(item.maximum),
    }));
    if (
      adjustments.some((item) =>
        [item.expected, item.replacement, item.minimum, item.maximum].some(
          (field) => !field.trim(),
        ),
      ) ||
      numeric.some((item) =>
        [item.expected, item.replacement, item.minimum, item.maximum].some(
          (value) =>
            !Number.isInteger(value) ||
            value < -2147483648 ||
            value > 2147483647,
        ),
      )
    ) {
      toast.error("Adjustment values must be signed 32-bit integers");
      return;
    }
    setBusy(true);
    try {
      await invoke<number>("create_personal_trainer", {
        manifest: {
          schemaVersion: 1,
          gameId,
          name,
          author,
          version,
          supportedExecutable: executable,
          ...(supportedSha256.trim()
            ? { supportedSha256: supportedSha256.trim().toLowerCase() }
            : {}),
          adjustments: numeric,
        },
      });
      await onCreated();
      toast.success("Personal trainer definition saved");
      onClose();
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="trainer-editor">
      <h2>Create a personal trainer definition</h2>
      <p>
        Record expected and replacement values for your own single-player
        project. A library-game definition needs the exact executable SHA-256
        shown by Library inspection. Address selection remains manual.
      </p>
      <form onSubmit={create}>
        <div className="trainer-editor-grid">
          <label>
            Game ID
            <input
              required
              maxLength={100}
              value={gameId}
              onChange={(event) => setGameId(event.target.value)}
              placeholder="my-single-player-game"
            />
          </label>
          <label>
            Trainer name
            <input
              required
              maxLength={100}
              value={name}
              onChange={(event) => setName(event.target.value)}
              placeholder="Exploration values"
            />
          </label>
          <label>
            Author
            <input
              required
              maxLength={100}
              value={author}
              onChange={(event) => setAuthor(event.target.value)}
              placeholder="Your chosen name"
            />
          </label>
          <label>
            Version
            <input
              required
              maxLength={30}
              value={version}
              onChange={(event) => setVersion(event.target.value)}
            />
          </label>
          <label>
            Executable filename
            <input
              required
              maxLength={150}
              value={executable}
              onChange={(event) => setExecutable(event.target.value)}
              placeholder="game.exe"
            />
          </label>
          <label>
            Executable SHA-256 for library games
            <input
              pattern="[a-fA-F0-9]{64}"
              maxLength={64}
              value={supportedSha256}
              onChange={(event) => setSupportedSha256(event.target.value)}
              placeholder="Optional for the sandbox"
            />
          </label>
        </div>
        <div className="trainer-heading">
          <h3>Adjustments</h3>
          <button
            type="button"
            className="button secondary"
            disabled={adjustments.length >= 64}
            onClick={() => setAdjustments([...adjustments, emptyAdjustment()])}
          >
            <Plus size={16} /> Add adjustment
          </button>
        </div>
        {adjustments.map((item, index) => (
          <fieldset className="trainer-adjustment" key={index}>
            <legend>Adjustment {index + 1}</legend>
            <div className="trainer-editor-grid">
              <label>
                ID
                <input
                  required
                  maxLength={50}
                  pattern="[a-z0-9_-]+"
                  value={item.id}
                  onChange={(event) =>
                    update(index, { id: event.target.value })
                  }
                  placeholder="health"
                />
              </label>
              <label>
                Name
                <input
                  required
                  maxLength={80}
                  value={item.name}
                  onChange={(event) =>
                    update(index, { name: event.target.value })
                  }
                  placeholder="Health"
                />
              </label>
              <label>
                Expected value
                <input
                  required
                  type="number"
                  step="1"
                  value={item.expected}
                  onChange={(event) =>
                    update(index, { expected: event.target.value })
                  }
                />
              </label>
              <label>
                Replacement value
                <input
                  required
                  type="number"
                  step="1"
                  value={item.replacement}
                  onChange={(event) =>
                    update(index, { replacement: event.target.value })
                  }
                />
              </label>
              <label>
                Minimum
                <input
                  required
                  type="number"
                  step="1"
                  value={item.minimum}
                  onChange={(event) =>
                    update(index, { minimum: event.target.value })
                  }
                />
              </label>
              <label>
                Maximum
                <input
                  required
                  type="number"
                  step="1"
                  value={item.maximum}
                  onChange={(event) =>
                    update(index, { maximum: event.target.value })
                  }
                />
              </label>
              <label>
                Description
                <input
                  maxLength={500}
                  value={item.description}
                  onChange={(event) =>
                    update(index, { description: event.target.value })
                  }
                />
              </label>
            </div>
            {adjustments.length > 1 && (
              <button
                type="button"
                className="text-button"
                onClick={() =>
                  setAdjustments(
                    adjustments.filter((_, position) => position !== index),
                  )
                }
              >
                <Trash2 size={15} /> Remove adjustment
              </button>
            )}
          </fieldset>
        ))}
        <div className="save-actions">
          <button type="button" className="button secondary" onClick={onClose}>
            Cancel
          </button>
          <button className="button primary" disabled={busy}>
            {busy ? "Saving…" : "Save definition"}
          </button>
        </div>
      </form>
    </div>
  );
}
