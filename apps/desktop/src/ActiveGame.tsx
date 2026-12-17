import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { Activity, RefreshCw, ShieldCheck } from "lucide-react";
import "./ActiveGame.css";

type RunningGame = { gameId: number; name: string; pid: number };

export default function ActiveGame() {
  const [running, setRunning] = useState<RunningGame[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  async function refresh() {
    if (!isTauri()) {
      setError(
        "Running-game detection is available in the Windows desktop app.",
      );
      return;
    }
    setLoading(true);
    try {
      setRunning(await invoke<RunningGame[]>("list_running_games"));
      setError("");
    } catch (reason) {
      setError(String(reason));
    } finally {
      setLoading(false);
    }
  }
  useEffect(() => {
    void Promise.resolve().then(refresh);
  }, []);
  return (
    <>
      <div className="heading">
        <div>
          <span className="eyebrow">SESSION</span>
          <h1>Active game</h1>
          <p>See which games in your library are currently running.</p>
        </div>
        <button
          className="button secondary"
          onClick={refresh}
          disabled={loading}
        >
          <RefreshCw size={16} /> {loading ? "Checking…" : "Refresh"}
        </button>
      </div>
      <div className="active-note">
        <ShieldCheck size={19} />
        <span>
          This view only detects running library games. Manual process and
          memory tools are available in Bend Lab.
        </span>
      </div>
      {error ? (
        <div className="empty">
          <span className="empty-icon">
            <Activity />
          </span>
          <h2>Could not check running games</h2>
          <p>{error}</p>
        </div>
      ) : running.length === 0 ? (
        <div className="empty">
          <span className="empty-icon">
            <Activity />
          </span>
          <h2>No library games running</h2>
          <p>
            Start a game that you added to your library, then refresh this view.
            Detection compares executable paths on this computer.
          </p>
        </div>
      ) : (
        <div className="running-list">
          {running.map((game) => (
            <div className="running-item" key={`${game.gameId}-${game.pid}`}>
              <span className="running-indicator" />
              <div>
                <strong>{game.name}</strong>
                <small>Running · PID {game.pid}</small>
              </div>
              <span className="running-label">DETECTED</span>
            </div>
          ))}
        </div>
      )}
    </>
  );
}
