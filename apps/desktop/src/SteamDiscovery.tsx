import { useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { Plus, Search } from "lucide-react";
import { toast } from "sonner";
import "./SteamDiscovery.css";

type Candidate = {
  appId: number;
  name: string;
  executablePath: string;
  observedBuildId: string | null;
};

export default function SteamDiscovery({
  existingPaths,
  onAdd,
}: {
  existingPaths: string[];
  onAdd: (name: string, executablePath: string) => Promise<void>;
}) {
  const [candidates, setCandidates] = useState<Candidate[] | null>(null);
  const [busy, setBusy] = useState(false);
  async function discover() {
    if (!isTauri()) {
      toast.error("Steam discovery is available in the Windows desktop app");
      return;
    }
    setBusy(true);
    try {
      setCandidates(await invoke<Candidate[]>("discover_steam_candidates"));
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }
  return (
    <div className="steam-discovery">
      <div className="steam-discovery-head">
        <div>
          <strong>Installed Steam games</strong>
          <span>
            Find Blood of Rome, Defilade and Norland from local Steam metadata.
          </span>
        </div>
        <button className="button secondary" onClick={discover} disabled={busy}>
          <Search size={16} />
          {busy ? "Checking…" : "Find games"}
        </button>
      </div>
      {candidates &&
        (candidates.length === 0 ? (
          <p>No matching installations found in your Steam libraries.</p>
        ) : (
          <div className="steam-candidates">
            {candidates.map((candidate) => {
              const added = existingPaths.some(
                (path) =>
                  path.toLowerCase() === candidate.executablePath.toLowerCase(),
              );
              return (
                <div className="steam-candidate" key={candidate.appId}>
                  <div>
                    <strong>{candidate.name}</strong>
                    <small>
                      Steam app {candidate.appId}
                      {candidate.observedBuildId &&
                        ` · observed build ${candidate.observedBuildId}`}
                    </small>
                    <span title={candidate.executablePath}>
                      {candidate.executablePath}
                    </span>
                    <em>Trainer compatibility has not been verified.</em>
                  </div>
                  <button
                    className="button secondary"
                    disabled={added || busy}
                    onClick={async () => {
                      setBusy(true);
                      try {
                        await onAdd(candidate.name, candidate.executablePath);
                      } finally {
                        setBusy(false);
                      }
                    }}
                  >
                    {added ? (
                      "Added"
                    ) : (
                      <>
                        <Plus size={15} /> Add
                      </>
                    )}
                  </button>
                </div>
              );
            })}
          </div>
        ))}
    </div>
  );
}
