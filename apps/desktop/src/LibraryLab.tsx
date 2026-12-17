import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { RefreshCw, RotateCcw, Search, Square } from "lucide-react";
import { toast } from "sonner";

type LibraryProcess = {
  gameId: number;
  name: string;
  pid: number;
  startTime: number;
  executablePath: string;
};
type ScanResult = {
  addresses: string[];
  bytesScanned: number;
  limited: boolean;
  cancelled: boolean;
};
type Adjustment = {
  gameId: number;
  pid: number;
  startTime: number;
  address: string;
  original: number;
  replacement: number;
};
type Trainer = {
  id: number;
  trust: "personal" | "unverified_import";
  manifest: {
    name: string;
    supportedExecutable: string;
    supportedSha256?: string;
    supportedSteamAppId?: number;
    supportedSteamBuildId?: string;
    adjustments: {
      id: string;
      name: string;
      expected: number;
      replacement: number;
    }[];
  };
};

export default function LibraryLab() {
  const [processes, setProcesses] = useState<LibraryProcess[]>([]);
  const [selected, setSelected] = useState("");
  const [value, setValue] = useState("");
  const [scanType, setScanType] = useState<"i32" | "f32">("i32");
  const [acknowledged, setAcknowledged] = useState(false);
  const [result, setResult] = useState<ScanResult | null>(null);
  const [scannedValue, setScannedValue] = useState<number | null>(null);
  const [selectedAddress, setSelectedAddress] = useState("");
  const [replacement, setReplacement] = useState("");
  const [adjustment, setAdjustment] = useState<Adjustment | null>(null);
  const [trainers, setTrainers] = useState<Trainer[]>([]);
  const [busy, setBusy] = useState(false);
  const [scanning, setScanning] = useState(false);
  const process = processes.find(
    (item) => `${item.gameId}:${item.pid}:${item.startTime}` === selected,
  );
  const executableName = process?.executablePath.split(/[\\/]/).pop();
  const matchingDefinitions = trainers.flatMap((trainer) =>
    trainer.manifest.supportedSha256 &&
    trainer.manifest.supportedExecutable.toLowerCase() ===
      executableName?.toLowerCase()
      ? trainer.manifest.adjustments
          .filter((item) => item.expected === scannedValue)
          .map((item) => ({ trainer, item }))
      : [],
  );

  useEffect(() => {
    if (!isTauri()) return;
    void invoke<LibraryProcess[]>("list_library_processes")
      .then(setProcesses)
      .catch((error) => toast.error(String(error)));
    void invoke<Adjustment | null>("current_library_adjustment")
      .then(setAdjustment)
      .catch((error) => toast.error(String(error)));
    void invoke<Trainer[]>("list_trainers")
      .then(setTrainers)
      .catch((error) => toast.error(String(error)));
  }, []);

  async function refresh() {
    if (!isTauri()) {
      toast.error("Process scanning is available in the Windows desktop app");
      return;
    }
    setBusy(true);
    try {
      const found = await invoke<LibraryProcess[]>("list_library_processes");
      setProcesses(found);
      if (
        !found.some(
          (item) => `${item.gameId}:${item.pid}:${item.startTime}` === selected,
        )
      ) {
        setSelected("");
        setResult(null);
        setSelectedAddress("");
        setScannedValue(null);
        setAcknowledged(false);
      }
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function scan(refine: boolean) {
    if (!process || !acknowledged) return;
    const number = Number(value);
    const valid =
      !!value.trim() &&
      Number.isFinite(number) &&
      (scanType === "i32"
        ? Number.isInteger(number) &&
          number >= -2147483648 &&
          number <= 2147483647
        : Math.abs(number) <= 3.4028234663852886e38 &&
          (number === 0 || Math.fround(number) !== 0));
    if (!valid) {
      toast.error(
        scanType === "i32"
          ? "Enter a signed 32-bit integer"
          : "Enter a finite 32-bit floating-point value",
      );
      return;
    }
    setBusy(true);
    setScanning(!refine);
    try {
      const next = await invoke<ScanResult>(
        scanType === "i32"
          ? refine
            ? "refine_library_exact"
            : "scan_library_exact"
          : refine
            ? "refine_library_float"
            : "scan_library_float",
        {
          gameId: process.gameId,
          pid: process.pid,
          startTime: process.startTime,
          value: number,
          ...(refine ? { addresses: result?.addresses ?? [] } : {}),
        },
      );
      setResult(next);
      setScannedValue(scanType === "i32" ? number : null);
      if (!refine || !next.addresses.includes(selectedAddress)) {
        setSelectedAddress("");
      }
    } catch (error) {
      setResult(null);
      setSelectedAddress("");
      setScannedValue(null);
      toast.error(String(error));
    } finally {
      setBusy(false);
      setScanning(false);
    }
  }

  async function cancel() {
    try {
      await invoke<boolean>("cancel_lab_scan");
    } catch (error) {
      toast.error(String(error));
    }
  }

  async function apply() {
    if (!process || !acknowledged || !selectedAddress || scannedValue === null)
      return;
    const number = Number(replacement);
    if (
      !replacement.trim() ||
      !Number.isInteger(number) ||
      number < -2147483648 ||
      number > 2147483647
    ) {
      toast.error("Enter a signed 32-bit replacement value");
      return;
    }
    setBusy(true);
    try {
      const applied = await invoke<Adjustment>("apply_library_value", {
        gameId: process.gameId,
        pid: process.pid,
        startTime: process.startTime,
        address: selectedAddress,
        expected: scannedValue,
        replacement: number,
        acknowledged,
      });
      setAdjustment(applied);
      setResult(null);
      setSelectedAddress("");
      toast.success("Value changed and verified");
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function restore() {
    setBusy(true);
    try {
      await invoke("restore_library_value");
      setAdjustment(null);
      toast.success("Original value restored");
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function forget() {
    if (!window.confirm("Forget this adjustment without changing game memory?"))
      return;
    setBusy(true);
    try {
      await invoke("discard_library_adjustment");
      setAdjustment(null);
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function refreshTrainers() {
    try {
      setTrainers(await invoke<Trainer[]>("list_trainers"));
    } catch (error) {
      toast.error(String(error));
    }
  }

  async function applyTrainer(
    trainer: Trainer,
    item: Trainer["manifest"]["adjustments"][number],
  ) {
    if (!process || !acknowledged || !selectedAddress) return;
    if (
      !window.confirm(
        `Apply ${item.name} from ${trainer.manifest.name} to 0x${selectedAddress}?\n\n${trainer.trust === "personal" ? "Personal definition" : "Unverified imported definition"}\nExpected: ${item.expected}\nReplacement: ${item.replacement}\n\nBend will check the executable SHA-256, targeted Steam build ID, and current value before writing.`,
      )
    )
      return;
    setBusy(true);
    try {
      const applied = await invoke<Adjustment>(
        "apply_library_trainer_adjustment",
        {
          id: trainer.id,
          adjustmentId: item.id,
          gameId: process.gameId,
          pid: process.pid,
          startTime: process.startTime,
          address: selectedAddress,
          acknowledged,
        },
      );
      setAdjustment(applied);
      setResult(null);
      setSelectedAddress("");
      toast.success("Trainer value applied and verified");
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="settings-panel">
      <h2>Library process investigation</h2>
      <p>
        Inspect a running game already in your local library. Bend cannot
        reliably detect every game&apos;s online mode. Use this only in an
        eligible single-player session. Manual value changes require a scan and
        native verification.
      </p>
      <div className="lab-controls">
        <label>
          Running library game
          <select
            value={selected}
            disabled={busy}
            onChange={(event) => {
              setSelected(event.target.value);
              setResult(null);
              setSelectedAddress("");
              setScannedValue(null);
              setAcknowledged(false);
            }}
          >
            <option value="">Select a running game</option>
            {processes.map((item) => (
              <option
                key={`${item.gameId}:${item.pid}:${item.startTime}`}
                value={`${item.gameId}:${item.pid}:${item.startTime}`}
              >
                {item.name} · PID {item.pid}
              </option>
            ))}
          </select>
        </label>
        <button className="button secondary" disabled={busy} onClick={refresh}>
          <RefreshCw size={16} /> Refresh
        </button>
      </div>
      {process && (
        <p className="lab-process-path" title={process.executablePath}>
          {process.executablePath}
        </p>
      )}
      <label className="lab-acknowledgement">
        <input
          type="checkbox"
          checked={acknowledged}
          disabled={!process || busy}
          onChange={(event) => setAcknowledged(event.target.checked)}
        />
        I am inspecting an eligible single-player session.
      </label>
      <div className="lab-controls">
        <label>
          Value type
          <select
            value={scanType}
            disabled={busy}
            onChange={(event) => {
              setScanType(event.target.value as "i32" | "f32");
              setResult(null);
              setSelectedAddress("");
              setScannedValue(null);
            }}
          >
            <option value="i32">Signed 32-bit integer</option>
            <option value="f32">32-bit float · inspection only</option>
          </select>
        </label>
        <label>
          {scanType === "i32" ? "Exact 32-bit integer" : "Exact 32-bit float"}
          <input
            type="number"
            step={scanType === "i32" ? "1" : "any"}
            min={scanType === "i32" ? "-2147483648" : undefined}
            max={scanType === "i32" ? "2147483647" : undefined}
            value={value}
            disabled={busy}
            onChange={(event) => setValue(event.target.value)}
          />
        </label>
        <button
          className="button primary"
          disabled={!process || !acknowledged || busy}
          onClick={() => scan(false)}
        >
          <Search size={16} /> New scan
        </button>
        <button
          className="button secondary"
          disabled={
            !process || !acknowledged || !result?.addresses.length || busy
          }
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
      {result && (
        <div>
          <h3>{result.addresses.length} matching addresses</h3>
          <p>
            {result.bytesScanned.toLocaleString()} bytes read.
            {result.cancelled && " Scan stopped by user."}
            {result.limited &&
              " The 512 MiB, 1,000 match, or twelve second limit was reached; more matches may exist."}{" "}
            Addresses are temporary and can change after a restart or load.
            {scanType === "f32" &&
              " Floating-point results are read-only; exact IEEE 754 values may differ from rounded game displays."}
          </p>
          <div className="lab-results">
            {result.addresses.slice(0, 100).map((address) => (
              <button
                className={`lab-address ${selectedAddress === address ? "selected" : ""}`}
                key={address}
                type="button"
                onClick={() => setSelectedAddress(address)}
              >
                0x{address}
              </button>
            ))}
          </div>
          {result.addresses.length > 100 && (
            <p>Showing the first 100 addresses.</p>
          )}
        </div>
      )}
      {selectedAddress && scannedValue !== null && !adjustment && (
        <div className="lab-controls">
          <label>
            Replacement for 0x{selectedAddress}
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
            disabled={!acknowledged || busy}
            onClick={apply}
          >
            Apply once
          </button>
        </div>
      )}
      {selectedAddress && scannedValue !== null && !adjustment && (
        <div className="settings-panel">
          <div className="lab-controls">
            <h3>Build-bound trainer definitions</h3>
            <button
              className="button secondary"
              disabled={busy}
              onClick={refreshTrainers}
            >
              <RefreshCw size={15} /> Refresh definitions
            </button>
          </div>
          {matchingDefinitions.length === 0 ? (
            <p>
              No stored definition matches this executable name and scanned
              value. Create or import one below, then refresh. A SHA-256
              fingerprint is required for library games.
            </p>
          ) : (
            matchingDefinitions.map(({ trainer, item }) => (
              <div className="lab-controls" key={`${trainer.id}:${item.id}`}>
                <span>
                  {trainer.manifest.name} · {item.name}: {item.expected} →{" "}
                  {item.replacement} ·{" "}
                  {trainer.trust === "personal"
                    ? "Personal"
                    : "Unverified import"}
                  {trainer.manifest.supportedSteamBuildId &&
                    ` · Steam build ${trainer.manifest.supportedSteamBuildId}`}
                </span>
                <button
                  className="button secondary"
                  disabled={busy || !acknowledged}
                  onClick={() => applyTrainer(trainer, item)}
                >
                  Check build and apply
                </button>
              </div>
            ))
          )}
        </div>
      )}
      {adjustment && (
        <div className="settings-panel">
          <h3>Active library adjustment</h3>
          <p>
            PID {adjustment.pid} · 0x{adjustment.address} ·{" "}
            {adjustment.original}
            {" → "}
            {adjustment.replacement}. Restore while the same process still holds
            the applied value. Closing Bend forgets this record.
          </p>
          <div className="lab-controls">
            <button
              className="button secondary"
              disabled={busy}
              onClick={restore}
            >
              <RotateCcw size={16} /> Restore original
            </button>
            <button
              className="button secondary"
              disabled={busy}
              onClick={forget}
            >
              Forget tracking
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
