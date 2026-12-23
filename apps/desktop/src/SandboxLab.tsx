import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import {
  FlaskConical,
  RefreshCw,
  Search,
  Square,
  RotateCcw,
} from "lucide-react";
import { toast } from "sonner";
import "./SandboxLab.css";
import TrainerLibrary from "./TrainerLibrary";
import LibraryLab from "./LibraryLab";

type Process = { pid: number; startTime: number; executablePath: string };
type ScanResult = {
  addresses: string[];
  bytesScanned: number;
  limited: boolean;
  cancelled: boolean;
};
type Adjustment = {
  pid: number;
  startTime: number;
  address: string;
  original: number;
  replacement: number;
};
type RestoreOutcome = {
  status: "not_active" | "restored" | "failed";
  error: string | null;
};
type RestoreAllReport = { sandbox: RestoreOutcome; library: RestoreOutcome };

export default function SandboxLab() {
  const [processes, setProcesses] = useState<Process[]>([]);
  const [selected, setSelected] = useState("");
  const [value, setValue] = useState("100");
  const [result, setResult] = useState<ScanResult | null>(null);
  const [scannedValue, setScannedValue] = useState<number | null>(null);
  const [selectedAddress, setSelectedAddress] = useState("");
  const [replacement, setReplacement] = useState("");
  const [adjustment, setAdjustment] = useState<Adjustment | null>(null);
  const [restoreReport, setRestoreReport] = useState<RestoreAllReport | null>(
    null,
  );
  const [restoreEpoch, setRestoreEpoch] = useState(0);
  const [busy, setBusy] = useState(false);
  const [scanning, setScanning] = useState(false);
  const process = processes.find(
    (item) => `${item.pid}:${item.startTime}` === selected,
  );

  async function refresh() {
    if (!isTauri()) {
      toast.error(
        "Process investigation is available in the Windows desktop app",
      );
      return;
    }
    setBusy(true);
    try {
      const found = await invoke<Process[]>("list_sandbox_processes");
      setProcesses(found);
      if (!found.some((item) => `${item.pid}:${item.startTime}` === selected)) {
        setSelected("");
        setResult(null);
        setSelectedAddress("");
      }
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function cancel() {
    try {
      await invoke<boolean>("cancel_sandbox_scan");
    } catch (error) {
      toast.error(String(error));
    }
  }

  useEffect(() => {
    if (!isTauri()) return;
    void invoke<Process[]>("list_sandbox_processes")
      .then(setProcesses)
      .catch((error) => toast.error(String(error)));
    void invoke<Adjustment | null>("current_sandbox_adjustment")
      .then(setAdjustment)
      .catch((error) => toast.error(String(error)));
  }, []);

  async function scan(refine: boolean) {
    if (!process) return;
    const number = Number(value);
    if (
      !Number.isInteger(number) ||
      number < -2147483648 ||
      number > 2147483647
    ) {
      toast.error("Enter a 32-bit integer value");
      return;
    }
    setBusy(true);
    setScanning(!refine);
    try {
      const next = await invoke<ScanResult>(
        refine ? "refine_sandbox_exact" : "scan_sandbox_exact",
        {
          pid: process.pid,
          startTime: process.startTime,
          value: number,
          ...(refine ? { addresses: result?.addresses ?? [] } : {}),
        },
      );
      setResult(next);
      setScannedValue(number);
      setSelectedAddress("");
    } catch (error) {
      toast.error(String(error));
      setResult(null);
      setSelectedAddress("");
    } finally {
      setBusy(false);
      setScanning(false);
    }
  }

  async function apply() {
    if (!process || !selectedAddress || scannedValue === null) return;
    const next = Number(replacement);
    if (!Number.isInteger(next) || next < -2147483648 || next > 2147483647) {
      toast.error("Enter a 32-bit integer replacement value");
      return;
    }
    if (
      !window.confirm(
        "Change this address in the Bend Sandbox Game? A matching number may not be the gameplay value you intended.",
      )
    )
      return;
    setBusy(true);
    try {
      const applied = await invoke<Adjustment>("apply_sandbox_value", {
        pid: process.pid,
        startTime: process.startTime,
        address: selectedAddress,
        expected: scannedValue,
        replacement: next,
      });
      setAdjustment(applied);
      setResult(null);
      setSelectedAddress("");
      toast.success("Sandbox value changed and verified");
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function restore() {
    setBusy(true);
    try {
      await invoke("restore_sandbox_value");
      setAdjustment(null);
      toast.success("Original sandbox value restored");
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function restoreAll() {
    setBusy(true);
    try {
      const report = await invoke<RestoreAllReport>("restore_all_adjustments");
      setRestoreReport(report);
      setAdjustment(
        await invoke<Adjustment | null>("current_sandbox_adjustment"),
      );
      setRestoreEpoch((epoch) => epoch + 1);
      if (
        report.sandbox.status === "failed" ||
        report.library.status === "failed"
      ) {
        toast.error("Some adjustments could not be restored safely");
      } else if (
        report.sandbox.status === "restored" ||
        report.library.status === "restored"
      ) {
        toast.success("Active adjustments restored where safe");
      } else {
        toast.info("No active adjustments to restore");
      }
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function discard() {
    if (
      !window.confirm(
        "Forget this adjustment? Bend will not change the sandbox value. Use this only when restoration is no longer safe or needed.",
      )
    )
      return;
    setBusy(true);
    try {
      await invoke("discard_sandbox_adjustment");
      setAdjustment(null);
      toast.success("Adjustment tracking cleared");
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
          <span className="eyebrow">ADVANCED WORKSPACE</span>
          <h1>Bend Lab</h1>
          <p>
            Investigate the original sandbox and eligible games in your library.
          </p>
        </div>
      </div>
      <div className="lab-intro">
        <FlaskConical size={28} />
        <div>
          <h2>Sandbox memory scan</h2>
          <p>
            Exact 32-bit integer scanning and one controlled adjustment. Start
            the sandbox game, choose its process, and search for a value shown
            by its status command. Scans stop after 64 MiB, 1,000 matches, or
            twelve seconds. A selected address may be changed after
            confirmation; restoration requires the same process and value.
          </p>
        </div>
      </div>
      <div className="settings-panel">
        <div className="lab-controls">
          <div>
            <h2>Active adjustments</h2>
            <p>
              Restore all active Lab adjustments when their original values can
              still be verified.
            </p>
          </div>
          <button
            className="button secondary"
            disabled={busy || !isTauri()}
            onClick={restoreAll}
          >
            <RotateCcw size={16} /> Restore all active adjustments
          </button>
        </div>
        {restoreReport && (
          <div role="status">
            <p>
              Sandbox: {restoreReport.sandbox.status.replace("_", " ")}
              {restoreReport.sandbox.error &&
                ` — ${restoreReport.sandbox.error}`}
            </p>
            <p>
              Library: {restoreReport.library.status.replace("_", " ")}
              {restoreReport.library.error &&
                ` — ${restoreReport.library.error}`}
            </p>
          </div>
        )}
      </div>
      <div className="settings-panel">
        <div className="lab-controls">
          <label>
            Sandbox process
            <select
              value={selected}
              onChange={(event) => {
                setSelected(event.target.value);
                setResult(null);
                setSelectedAddress("");
              }}
              disabled={busy}
            >
              <option value="">Select a running sandbox</option>
              {processes.map((item) => (
                <option
                  key={`${item.pid}:${item.startTime}`}
                  value={`${item.pid}:${item.startTime}`}
                >
                  PID {item.pid} · {item.executablePath}
                </option>
              ))}
            </select>
          </label>
          <button
            className="button secondary"
            onClick={refresh}
            disabled={busy}
          >
            <RefreshCw size={16} /> Refresh
          </button>
        </div>
        <div className="lab-controls">
          <label>
            Exact 32-bit integer
            <input
              type="number"
              step="1"
              min="-2147483648"
              max="2147483647"
              value={value}
              onChange={(event) => setValue(event.target.value)}
              disabled={busy}
            />
          </label>
          <button
            className="button primary"
            disabled={!process || busy}
            onClick={() => scan(false)}
          >
            <Search size={16} /> {busy ? "Scanning…" : "New scan"}
          </button>
          <button
            className="button secondary"
            disabled={!process || !result?.addresses.length || busy}
            onClick={() => scan(true)}
          >
            Refine results
          </button>
          {scanning && (
            <button className="button secondary" onClick={cancel}>
              <Square size={15} /> Stop scan
            </button>
          )}
        </div>
      </div>
      {result && (
        <div className="settings-panel">
          <h2>{result.addresses.length} matching addresses</h2>
          <p>
            {result.bytesScanned.toLocaleString()} bytes read.
            {result.cancelled && " Scan stopped by user."}
            {result.limited &&
              " The scan reached its resource limit; more matches may exist."}{" "}
            Addresses can change when the game restarts or loads a save.
          </p>
          <div className="lab-results">
            {result.addresses.slice(0, 100).map((address) => (
              <button
                className={
                  selectedAddress === address
                    ? "lab-address selected"
                    : "lab-address"
                }
                key={address}
                onClick={() => setSelectedAddress(address)}
                disabled={busy || !!adjustment}
              >
                0x{address}
              </button>
            ))}
          </div>
          {result.addresses.length > 100 && (
            <p>Showing the first 100 addresses.</p>
          )}
          {selectedAddress && !adjustment && (
            <div className="lab-controls">
              <label>
                New 32-bit value for 0x{selectedAddress}
                <input
                  type="number"
                  step="1"
                  min="-2147483648"
                  max="2147483647"
                  value={replacement}
                  onChange={(event) => setReplacement(event.target.value)}
                />
              </label>
              <button
                className="button primary"
                disabled={busy || !replacement.trim()}
                onClick={apply}
              >
                Apply to sandbox
              </button>
            </div>
          )}
        </div>
      )}
      {adjustment && (
        <div className="settings-panel">
          <h2>Active sandbox adjustment</h2>
          <p>
            PID {adjustment.pid} · 0x{adjustment.address} ·{" "}
            {adjustment.original} → {adjustment.replacement}
          </p>
          <p>
            Restoration is attempted only if the same process still holds the
            applied value.
          </p>
          <button
            className="button secondary"
            disabled={busy}
            onClick={restore}
          >
            <RotateCcw size={16} /> Restore original value
          </button>
          <button
            className="button secondary"
            disabled={busy}
            onClick={discard}
          >
            Forget adjustment
          </button>
        </div>
      )}
      <LibraryLab restoreEpoch={restoreEpoch} />
      <TrainerLibrary
        target={
          process && selectedAddress && scannedValue !== null && !adjustment
            ? {
                pid: process.pid,
                startTime: process.startTime,
                address: selectedAddress,
                value: scannedValue,
              }
            : null
        }
        onApplied={(applied) => {
          setAdjustment(applied);
          setResult(null);
          setSelectedAddress("");
        }}
      />
    </>
  );
}
