import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { RefreshCw, RotateCcw, Search, Square } from "lucide-react";
import { toast } from "sonner";
import "./SandboxLab.css";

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
  nextAddress: string | null;
};
type UnknownScanResult = ScanResult & { candidateCount: number };
type MemoryRegionPage = {
  regions: {
    base: string;
    sizeBytes: string;
    state: string;
    kind: string;
    protection: string;
    scannable: boolean;
  }[];
  nextAddress: string | null;
};
type PointerInspection = {
  steps: {
    readAddress: string;
    pointer: string;
    offset: string;
    nextAddress: string;
  }[];
  finalAddress: string;
  value: string;
};
type PointerSearchResult = {
  candidates: { address: string; offset: string }[];
  bytesScanned: number;
  limited: boolean;
  cancelled: boolean;
  nextAddress: string | null;
};
type Observation = {
  address: string;
  previous: string | null;
  current: string;
};
type AddressNote = {
  id: number;
  gameId: number;
  pid: number;
  startTime: number;
  address: string;
  valueType: ScanType;
  scanValue: string;
  description: string;
  groupName: string;
};
type ScanType =
  "u8" | "i16" | "i32" | "i64" | "f32" | "f64" | "utf8" | "hex" | "aob";
type ComparisonMode = "changed" | "unchanged" | "increased" | "decreased";
type ScanMode = "exact" | "greater_than" | "less_than" | "between";
const scanModeLabels: Record<ScanMode, string> = {
  exact: "Exact value",
  greater_than: "Greater than",
  less_than: "Less than",
  between: "Between (inclusive)",
};
const comparisonLabels: Record<ComparisonMode, string> = {
  changed: "Changed",
  unchanged: "Unchanged",
  increased: "Increased",
  decreased: "Decreased",
};
const numericScanTypes: ScanType[] = ["u8", "i16", "i32", "i64", "f32", "f64"];
const scanLabels: Record<ScanType, string> = {
  u8: "Byte (unsigned)",
  i16: "Signed 16-bit integer",
  i32: "Signed 32-bit integer",
  i64: "Signed 64-bit integer",
  f32: "32-bit float",
  f64: "64-bit double",
  utf8: "UTF-8 text",
  hex: "Hex bytes",
  aob: "Byte pattern",
};

function validScanValue(type: ScanType, raw: string): boolean {
  const value = raw.trim();
  if (!value) return false;
  if (type === "utf8") return new TextEncoder().encode(value).length <= 64;
  if (type === "hex") {
    const compact = value.replace(/\s/g, "");
    return (
      compact.length >= 2 &&
      compact.length <= 128 &&
      compact.length % 2 === 0 &&
      /^[\da-fA-F]+$/.test(compact)
    );
  }
  if (type === "aob") {
    const tokens = value.split(/\s+/);
    return (
      tokens.length <= 64 &&
      tokens.some((token) => token !== "??") &&
      tokens.every((token) => token === "??" || /^[\da-fA-F]{2}$/.test(token))
    );
  }
  if (type === "f32" || type === "f64") {
    if (!/^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?$/.test(value)) {
      return false;
    }
    const number = Number(value);
    return (
      Number.isFinite(number) &&
      (type === "f64" || number === 0 || Math.fround(number) !== 0) &&
      (type === "f64" || Number.isFinite(Math.fround(number)))
    );
  }
  if (!/^[+-]?\d+$/.test(value)) return false;
  try {
    const number = BigInt(value);
    const [minimum, maximum] = {
      u8: [0n, 255n],
      i16: [-32768n, 32767n],
      i32: [-2147483648n, 2147483647n],
      i64: [-9223372036854775808n, 9223372036854775807n],
    }[type];
    return number >= minimum && number <= maximum;
  } catch {
    return false;
  }
}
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

export default function LibraryLab({
  restoreEpoch = 0,
}: {
  restoreEpoch?: number;
}) {
  const [processes, setProcesses] = useState<LibraryProcess[]>([]);
  const [selected, setSelected] = useState("");
  const [value, setValue] = useState("");
  const [scanType, setScanType] = useState<ScanType>("i32");
  const [unknownType, setUnknownType] = useState<ScanType>("i32");
  const [unknownStart, setUnknownStart] = useState("");
  const [unknownMode, setUnknownMode] = useState<ComparisonMode>("changed");
  const [unknownExact, setUnknownExact] = useState("");
  const [unknownResult, setUnknownResult] = useState<UnknownScanResult | null>(
    null,
  );
  const [unknownAddress, setUnknownAddress] = useState("");
  const [unknownRead, setUnknownRead] = useState("");
  const [scanMode, setScanMode] = useState<ScanMode>("exact");
  const [upperValue, setUpperValue] = useState("");
  const [comparisonMode, setComparisonMode] =
    useState<ComparisonMode>("changed");
  const [lastComparison, setLastComparison] = useState<ComparisonMode | null>(
    null,
  );
  const [acknowledged, setAcknowledged] = useState(false);
  const [result, setResult] = useState<ScanResult | null>(null);
  const [regionPage, setRegionPage] = useState<MemoryRegionPage | null>(null);
  const [pointerBase, setPointerBase] = useState("");
  const [pointerOffsets, setPointerOffsets] = useState("0");
  const [pointerType, setPointerType] = useState<ScanType>("i32");
  const [pointerInspection, setPointerInspection] =
    useState<PointerInspection | null>(null);
  const [pointerTarget, setPointerTarget] = useState("");
  const [pointerMaxOffset, setPointerMaxOffset] = useState("256");
  const [pointerSearchStart, setPointerSearchStart] = useState("");
  const [pointerSearch, setPointerSearch] =
    useState<PointerSearchResult | null>(null);
  const [pointerSearchCriteria, setPointerSearchCriteria] = useState("");
  const [resultValue, setResultValue] = useState("");
  const [resultQuery, setResultQuery] = useState("");
  const [comparisonReady, setComparisonReady] = useState(false);
  const [addressFilter, setAddressFilter] = useState("");
  const [resultPage, setResultPage] = useState(0);
  const [scannedValue, setScannedValue] = useState<number | null>(null);
  const [selectedAddress, setSelectedAddress] = useState("");
  const [observation, setObservation] = useState<Observation | null>(null);
  const [addressNotes, setAddressNotes] = useState<AddressNote[]>([]);
  const [noteDescription, setNoteDescription] = useState("");
  const [noteGroup, setNoteGroup] = useState("");
  const [noteRead, setNoteRead] = useState<{
    id: number;
    value: string;
  } | null>(null);
  const [replacement, setReplacement] = useState("");
  const [adjustment, setAdjustment] = useState<Adjustment | null>(null);
  const activeAdjustmentPid = adjustment?.pid;
  const activeAdjustmentStartTime = adjustment?.startTime;
  const [trainers, setTrainers] = useState<Trainer[]>([]);
  const [busy, setBusy] = useState(false);
  const [scanning, setScanning] = useState(false);
  const process = processes.find(
    (item) => `${item.gameId}:${item.pid}:${item.startTime}` === selected,
  );
  const selectedGameId = process?.gameId;
  const visibleAddressNotes = addressNotes.filter(
    (note) => note.gameId === selectedGameId,
  );
  const filteredAddresses = (result?.addresses ?? []).filter((address) =>
    address
      .toLowerCase()
      .includes(addressFilter.trim().replace(/^0x/i, "").toLowerCase()),
  );
  const resultPageCount = Math.max(
    1,
    Math.ceil(filteredAddresses.length / 100),
  );
  const visibleAddresses = filteredAddresses.slice(
    resultPage * 100,
    (resultPage + 1) * 100,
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

  useEffect(() => {
    if (!isTauri() || restoreEpoch === 0) return;
    void invoke<Adjustment | null>("current_library_adjustment")
      .then(setAdjustment)
      .catch((error) => toast.error(String(error)));
  }, [restoreEpoch]);

  useEffect(() => {
    if (!isTauri() || selectedGameId === undefined) return;
    let active = true;
    void invoke<AddressNote[]>("list_library_address_notes", {
      gameId: selectedGameId,
    })
      .then((notes) => {
        if (active) setAddressNotes(notes);
      })
      .catch((error) => {
        if (active) toast.error(String(error));
      });
    return () => {
      active = false;
    };
  }, [selected, selectedGameId]);

  useEffect(() => {
    if (
      !isTauri() ||
      activeAdjustmentPid === undefined ||
      activeAdjustmentStartTime === undefined
    )
      return;
    const timer = window.setInterval(() => {
      void invoke<Adjustment | null>("current_library_adjustment")
        .then(setAdjustment)
        .catch(() => undefined);
    }, 5000);
    return () => window.clearInterval(timer);
  }, [activeAdjustmentPid, activeAdjustmentStartTime]);

  async function refresh() {
    if (!isTauri()) {
      toast.error("Process scanning is available in the Windows desktop app");
      return;
    }
    setBusy(true);
    try {
      const found = await invoke<LibraryProcess[]>("list_library_processes");
      setProcesses(found);
      setAdjustment(
        await invoke<Adjustment | null>("current_library_adjustment"),
      );
      if (
        !found.some(
          (item) => `${item.gameId}:${item.pid}:${item.startTime}` === selected,
        )
      ) {
        setSelected("");
        setAddressNotes([]);
        setResult(null);
        setUnknownResult(null);
        setUnknownAddress("");
        setUnknownRead("");
        setRegionPage(null);
        setPointerInspection(null);
        setPointerSearch(null);
        setAddressFilter("");
        setResultPage(0);
        setSelectedAddress("");
        setObservation(null);
        setLastComparison(null);
        setComparisonReady(false);
        setScannedValue(null);
        setAcknowledged(false);
      }
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function scan(refine: boolean, startAddress?: string) {
    if (!process || !acknowledged) return;
    const mode = !refine && scanMode !== "exact" ? scanMode : null;
    const query = JSON.stringify([
      scanType,
      mode,
      value.trim(),
      mode === "between" ? upperValue.trim() : null,
    ]);
    if (startAddress && resultQuery !== query) {
      toast.error("Restore the scan criteria or start a new scan");
      return;
    }
    if (!validScanValue(scanType, value)) {
      toast.error(`Enter a valid ${scanLabels[scanType].toLowerCase()} value`);
      return;
    }
    if (mode === "between" && !validScanValue(scanType, upperValue)) {
      toast.error("Enter a valid numeric upper bound");
      return;
    }
    setBusy(true);
    setScanning(!refine);
    try {
      const request = {
        gameId: process.gameId,
        pid: process.pid,
        startTime: process.startTime,
        valueType: scanType,
        value: value.trim(),
      };
      const next = await invoke<ScanResult>(
        refine ? "refine_library_typed" : "scan_library_typed",
        refine
          ? { ...request, addresses: result?.addresses ?? [] }
          : {
              request: {
                ...request,
                startAddress,
                mode,
                upper: mode === "between" ? upperValue.trim() : null,
              },
            },
      );
      const addresses = startAddress
        ? [...new Set([...(result?.addresses ?? []), ...next.addresses])].slice(
            0,
            1000,
          )
        : next.addresses;
      setResult(
        startAddress
          ? {
              ...next,
              addresses,
              bytesScanned: (result?.bytesScanned ?? 0) + next.bytesScanned,
              nextAddress: addresses.length < 1000 ? next.nextAddress : null,
            }
          : next,
      );
      setResultValue(value.trim());
      setResultQuery(query);
      setComparisonReady(numericScanTypes.includes(scanType) && mode === null);
      setObservation(null);
      setLastComparison(null);
      if (!startAddress) {
        setAddressFilter("");
        setResultPage(0);
      }
      setScannedValue(
        scanType === "i32" && mode === null ? Number(value) : null,
      );
      if ((!refine && !startAddress) || !addresses.includes(selectedAddress)) {
        setSelectedAddress("");
      }
    } catch (error) {
      setResult(null);
      setSelectedAddress("");
      setScannedValue(null);
      setComparisonReady(false);
      toast.error(String(error));
    } finally {
      setBusy(false);
      setScanning(false);
    }
  }

  async function inspectRegions(startAddress?: string) {
    if (!process || !acknowledged) return;
    setBusy(true);
    try {
      setRegionPage(
        await invoke<MemoryRegionPage>("list_library_memory_regions", {
          gameId: process.gameId,
          pid: process.pid,
          startTime: process.startTime,
          startAddress,
        }),
      );
    } catch (error) {
      setRegionPage(null);
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function cancel() {
    try {
      await invoke<boolean>("cancel_lab_scan");
    } catch (error) {
      toast.error(String(error));
    }
  }

  async function compare() {
    if (
      !process ||
      !acknowledged ||
      !result?.addresses.length ||
      !numericScanTypes.includes(scanType)
    )
      return;
    setBusy(true);
    try {
      const next = await invoke<ScanResult>("refine_library_relative", {
        gameId: process.gameId,
        pid: process.pid,
        startTime: process.startTime,
        mode: comparisonMode,
      });
      setResult(next);
      setScannedValue(null);
      setSelectedAddress("");
      setObservation(null);
      setResultPage(0);
      setLastComparison(comparisonMode);
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function inspectSelectedAddress() {
    if (!process || !selectedAddress || !result) return;
    const address = selectedAddress;
    setBusy(true);
    try {
      const current = await invoke<string>("read_library_scan_value", {
        gameId: process.gameId,
        pid: process.pid,
        startTime: process.startTime,
        valueType: scanType,
        scanValue: resultValue,
        address,
      });
      setObservation((prior) => ({
        address,
        previous: prior?.address === address ? prior.current : null,
        current,
      }));
    } catch (error) {
      setObservation(null);
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function inspectPointerChain() {
    if (!process || !acknowledged) return;
    const baseAddress = pointerBase.trim().replace(/^0x/i, "");
    const offsets = pointerOffsets
      .split(",")
      .map((item) => item.trim().replace(/^0x/i, ""));
    if (
      !/^[\da-fA-F]{1,16}$/.test(baseAddress) ||
      offsets.length < 1 ||
      offsets.length > 4 ||
      offsets.some((item) => !/^[\da-fA-F]{1,6}$/.test(item))
    ) {
      toast.error("Enter a hex base address and one to four hex offsets");
      return;
    }
    setBusy(true);
    setPointerInspection(null);
    try {
      setPointerInspection(
        await invoke<PointerInspection>("inspect_library_pointer_chain", {
          gameId: process.gameId,
          pid: process.pid,
          startTime: process.startTime,
          baseAddress,
          offsets,
          valueType: pointerType,
          acknowledged,
        }),
      );
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function searchPointers(startAddress?: string) {
    if (!process || !acknowledged) return;
    const targetAddress = pointerTarget.trim().replace(/^0x/i, "");
    const initialAddress = pointerSearchStart.trim().replace(/^0x/i, "");
    const maxOffset = Number(pointerMaxOffset);
    const criteria = JSON.stringify([targetAddress, maxOffset]);
    if (
      !/^[\da-fA-F]{1,16}$/.test(targetAddress) ||
      (initialAddress && !/^[\da-fA-F]{1,16}$/.test(initialAddress)) ||
      !Number.isInteger(maxOffset) ||
      maxOffset < 0 ||
      maxOffset > 4096
    ) {
      toast.error(
        "Enter a hex target and an offset limit from 0 to 4096 bytes",
      );
      return;
    }
    if (startAddress && pointerSearchCriteria !== criteria) {
      toast.error("Search criteria changed. Start a new pointer search");
      return;
    }
    setBusy(true);
    setScanning(true);
    try {
      const next = await invoke<PointerSearchResult>(
        "search_library_pointers",
        {
          gameId: process.gameId,
          pid: process.pid,
          startTime: process.startTime,
          targetAddress,
          maxOffset,
          startAddress: startAddress ?? (initialAddress || null),
          acknowledged,
        },
      );
      setPointerSearch(next);
      setPointerSearchCriteria(criteria);
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
      setScanning(false);
    }
  }

  async function captureUnknown() {
    if (!process || !acknowledged) return;
    const startAddress = unknownStart.trim().replace(/^0x/i, "");
    if (startAddress && !/^[\da-fA-F]{1,16}$/.test(startAddress)) {
      toast.error("Enter a hexadecimal start address of up to 16 digits");
      return;
    }
    setBusy(true);
    setScanning(true);
    try {
      const next = await invoke<UnknownScanResult>("scan_library_unknown", {
        gameId: process.gameId,
        pid: process.pid,
        startTime: process.startTime,
        valueType: unknownType,
        startAddress: startAddress || null,
      });
      if (!next.cancelled) {
        setUnknownResult(next);
        setUnknownAddress("");
        setUnknownRead("");
      }
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
      setScanning(false);
    }
  }

  async function refineUnknown() {
    if (!process || !acknowledged || !unknownResult) return;
    setBusy(true);
    setScanning(true);
    try {
      const next = await invoke<UnknownScanResult>("refine_library_unknown", {
        gameId: process.gameId,
        pid: process.pid,
        startTime: process.startTime,
        valueType: unknownType,
        mode: unknownMode,
      });
      setUnknownResult(next);
      setUnknownAddress("");
      setUnknownRead("");
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
      setScanning(false);
    }
  }

  async function refineUnknownExact() {
    if (!process || !acknowledged || !unknownResult) return;
    if (!validScanValue(unknownType, unknownExact)) {
      toast.error(
        `Enter a valid ${scanLabels[unknownType].toLowerCase()} value`,
      );
      return;
    }
    setBusy(true);
    setScanning(true);
    try {
      const next = await invoke<UnknownScanResult>(
        "refine_library_unknown_exact",
        {
          gameId: process.gameId,
          pid: process.pid,
          startTime: process.startTime,
          valueType: unknownType,
          value: unknownExact.trim(),
        },
      );
      setUnknownResult(next);
      setUnknownAddress("");
      setUnknownRead("");
      setScanType(unknownType);
      setScanMode("exact");
      setValue(unknownExact.trim());
      setResultValue(unknownExact.trim());
      setResult({ ...next, nextAddress: null });
      setResultQuery(
        JSON.stringify([unknownType, null, unknownExact.trim(), null]),
      );
      setScannedValue(unknownType === "i32" ? Number(unknownExact) : null);
      setComparisonReady(true);
      setLastComparison(null);
      setSelectedAddress("");
      setAddressFilter("");
      setResultPage(0);
      toast.success(
        "Exact matches are now available in the standard results below",
      );
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
      setScanning(false);
    }
  }

  async function readUnknownAddress() {
    if (!process || !acknowledged || !unknownAddress) return;
    setBusy(true);
    try {
      const current = await invoke<string>("read_library_scan_value", {
        gameId: process.gameId,
        pid: process.pid,
        startTime: process.startTime,
        valueType: unknownType,
        scanValue: "0",
        address: unknownAddress,
      });
      setUnknownRead(current);
    } catch (error) {
      setUnknownRead("");
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function saveAddressNote() {
    if (!process || !acknowledged || !selectedAddress || !result) return;
    const description = noteDescription.trim();
    const groupName = noteGroup.trim();
    if (!description || description.length > 100 || groupName.length > 40) {
      toast.error(
        "Enter a description of 1–100 characters and an optional group of up to 40 characters",
      );
      return;
    }
    setBusy(true);
    try {
      await invoke<number>("save_library_address_note", {
        gameId: process.gameId,
        pid: process.pid,
        startTime: process.startTime,
        address: selectedAddress,
        valueType: scanType,
        scanValue: resultValue,
        description,
        groupName,
        acknowledged,
      });
      setAddressNotes(
        await invoke<AddressNote[]>("list_library_address_notes", {
          gameId: process.gameId,
        }),
      );
      setNoteDescription("");
      toast.success("Address note saved for this process session");
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function readAddressNote(note: AddressNote) {
    if (
      !process ||
      !acknowledged ||
      note.pid !== process.pid ||
      note.startTime !== process.startTime
    )
      return;
    setBusy(true);
    try {
      const current = await invoke<string>("read_library_scan_value", {
        gameId: note.gameId,
        pid: note.pid,
        startTime: note.startTime,
        valueType: note.valueType,
        scanValue: note.scanValue,
        address: note.address,
      });
      setNoteRead({ id: note.id, value: current });
    } catch (error) {
      setNoteRead(null);
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function removeAddressNote(note: AddressNote) {
    setBusy(true);
    try {
      await invoke("remove_library_address_note", { id: note.id });
      setAddressNotes((notes) => notes.filter((item) => item.id !== note.id));
      if (noteRead?.id === note.id) setNoteRead(null);
      toast.success("Address note removed");
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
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
              setUnknownResult(null);
              setUnknownAddress("");
              setUnknownRead("");
              setAddressNotes([]);
              setNoteRead(null);
              setResult(null);
              setRegionPage(null);
              setPointerInspection(null);
              setPointerSearch(null);
              setAddressFilter("");
              setResultPage(0);
              setSelectedAddress("");
              setObservation(null);
              setLastComparison(null);
              setComparisonReady(false);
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
          onChange={(event) => {
            setAcknowledged(event.target.checked);
            if (!event.target.checked) {
              setRegionPage(null);
              setPointerInspection(null);
            }
          }}
        />
        I am inspecting an eligible single-player session.
      </label>
      {process && acknowledged && (
        <div className="settings-panel">
          <div className="lab-controls">
            <h3>Memory regions</h3>
            <button
              className="button secondary"
              disabled={busy}
              onClick={() => inspectRegions()}
            >
              Inspect regions
            </button>
            {regionPage?.nextAddress && (
              <button
                className="button secondary"
                disabled={busy}
                onClick={() =>
                  inspectRegions(regionPage.nextAddress ?? undefined)
                }
              >
                Next region page
              </button>
            )}
          </div>
          <p>
            Query-only view of up to 100 regions per page. Scannable marks
            committed private read/write memory considered by the scanner.
            Protection shows the Windows flag value.
          </p>
          {regionPage && (
            <div className="lab-region-scroll">
              <table className="lab-region-table">
                <thead>
                  <tr>
                    <th>Base</th>
                    <th>Bytes</th>
                    <th>State</th>
                    <th>Kind</th>
                    <th>Protection</th>
                    <th>Scan</th>
                  </tr>
                </thead>
                <tbody>
                  {regionPage.regions.map((region) => (
                    <tr key={region.base}>
                      <td>0x{region.base}</td>
                      <td>{BigInt(region.sizeBytes).toLocaleString()}</td>
                      <td>{region.state}</td>
                      <td>{region.kind}</td>
                      <td>{region.protection}</td>
                      <td>{region.scannable ? "Yes" : "No"}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </div>
      )}
      {process && acknowledged && (
        <div className="settings-panel">
          <h3>Find direct pointers</h3>
          <p>
            Search committed private read/write memory for 64-bit pointers to an
            address, allowing an offset of up to 4096 bytes. Each pass reads at
            most 64 MiB and shows at most 1,000 candidates. Results are
            temporary and do not establish a stable pointer path.
          </p>
          <div className="lab-controls">
            <label>
              Target address (hex)
              <input
                value={pointerTarget}
                disabled={busy}
                onChange={(event) => {
                  setPointerTarget(event.target.value);
                  setPointerSearch(null);
                }}
                placeholder={selectedAddress || "7FF6..."}
              />
            </label>
            <label>
              Maximum offset (bytes)
              <input
                type="number"
                min="0"
                max="4096"
                value={pointerMaxOffset}
                disabled={busy}
                onChange={(event) => {
                  setPointerMaxOffset(event.target.value);
                  setPointerSearch(null);
                }}
              />
            </label>
            <label>
              Start address (hex, optional)
              <input
                value={pointerSearchStart}
                disabled={busy}
                onChange={(event) => setPointerSearchStart(event.target.value)}
              />
            </label>
            <button
              className="button secondary"
              disabled={busy || !pointerTarget.trim()}
              onClick={() => searchPointers()}
            >
              Find pointers
            </button>
            {selectedAddress && (
              <button
                className="button secondary"
                disabled={busy}
                onClick={() => {
                  setPointerTarget(selectedAddress);
                  setPointerSearch(null);
                }}
              >
                Use selected result
              </button>
            )}
            {scanning && (
              <button className="button secondary" onClick={cancel}>
                <Square size={15} /> Stop
              </button>
            )}
          </div>
          {pointerSearch && (
            <>
              <p role="status">
                {pointerSearch.candidates.length} candidates ·{" "}
                {pointerSearch.bytesScanned.toLocaleString()} bytes read.
                {pointerSearch.cancelled && " Search stopped."}
                {pointerSearch.limited && " Resource limit reached."}
              </p>
              {pointerSearch.nextAddress && (
                <button
                  className="button secondary"
                  disabled={busy}
                  onClick={() =>
                    searchPointers(pointerSearch.nextAddress ?? undefined)
                  }
                >
                  Search next range
                </button>
              )}
              <div className="lab-results">
                {pointerSearch.candidates.map((candidate) => (
                  <button
                    className="lab-address"
                    type="button"
                    key={candidate.address}
                    onClick={() => {
                      setPointerBase(candidate.address);
                      setPointerOffsets(candidate.offset);
                      setPointerInspection(null);
                    }}
                  >
                    0x{candidate.address} + 0x{candidate.offset}
                  </button>
                ))}
              </div>
            </>
          )}
        </div>
      )}
      {process && acknowledged && (
        <div className="settings-panel">
          <h3>Pointer chain inspection</h3>
          <p>
            Read a known absolute pointer address and up to four hexadecimal
            offsets in this process session. Each step reads a 64-bit pointer,
            then adds its offset. This only inspects memory; it does not save a
            stable pointer or change a value.
          </p>
          <div className="lab-controls">
            <label>
              Pointer address (hex)
              <input
                value={pointerBase}
                disabled={busy}
                maxLength={18}
                onChange={(event) => {
                  setPointerBase(event.target.value);
                  setPointerInspection(null);
                }}
                placeholder="7FF6..."
              />
            </label>
            <label>
              Offsets (hex, comma separated)
              <input
                value={pointerOffsets}
                disabled={busy}
                maxLength={40}
                onChange={(event) => {
                  setPointerOffsets(event.target.value);
                  setPointerInspection(null);
                }}
                placeholder="0, 20"
              />
            </label>
            <label>
              Final value type
              <select
                value={pointerType}
                disabled={busy}
                onChange={(event) => {
                  setPointerType(event.target.value as ScanType);
                  setPointerInspection(null);
                }}
              >
                {numericScanTypes.map((type) => (
                  <option value={type} key={type}>
                    {scanLabels[type]}
                  </option>
                ))}
              </select>
            </label>
            <button
              className="button secondary"
              disabled={busy || !pointerBase.trim()}
              onClick={inspectPointerChain}
            >
              Inspect chain
            </button>
          </div>
          {pointerInspection && (
            <div className="lab-region-scroll">
              <table className="lab-region-table">
                <thead>
                  <tr>
                    <th>Read pointer at</th>
                    <th>Pointer</th>
                    <th>Offset</th>
                    <th>Next address</th>
                  </tr>
                </thead>
                <tbody>
                  {pointerInspection.steps.map((step) => (
                    <tr key={step.readAddress}>
                      <td>0x{step.readAddress}</td>
                      <td>0x{step.pointer}</td>
                      <td>0x{step.offset}</td>
                      <td>0x{step.nextAddress}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
              <p>
                Final address 0x{pointerInspection.finalAddress} ·{" "}
                {scanLabels[pointerType]}: {pointerInspection.value}
              </p>
            </div>
          )}
        </div>
      )}
      {process && acknowledged && (
        <div className="settings-panel">
          <h3>Unknown initial value</h3>
          <p>
            Capture up to 4 MiB of numeric memory from a hexadecimal start
            address, then compare the same process session. The first 1,000
            candidates are shown; an exact refine moves matches into the
            standard results.
          </p>
          <div className="lab-controls">
            <label>
              Value type
              <select
                value={unknownType}
                disabled={busy}
                onChange={(event) => {
                  setUnknownType(event.target.value as ScanType);
                  setUnknownResult(null);
                  setUnknownAddress("");
                }}
              >
                {numericScanTypes.map((type) => (
                  <option key={type} value={type}>
                    {scanLabels[type]}
                  </option>
                ))}
              </select>
            </label>
            <label>
              Start address (hex, optional)
              <input
                value={unknownStart}
                maxLength={18}
                onChange={(event) => setUnknownStart(event.target.value)}
                placeholder="0 or region base"
              />
            </label>
            <button
              className="button secondary"
              disabled={busy}
              onClick={captureUnknown}
            >
              Capture baseline
            </button>
            {scanning && (
              <button className="button secondary" onClick={cancel}>
                <Square size={15} /> Stop
              </button>
            )}
          </div>
          {unknownResult && (
            <>
              <div className="lab-controls">
                <label>
                  Compare with baseline
                  <select
                    value={unknownMode}
                    disabled={busy}
                    onChange={(event) =>
                      setUnknownMode(event.target.value as ComparisonMode)
                    }
                  >
                    {(Object.keys(comparisonLabels) as ComparisonMode[]).map(
                      (mode) => (
                        <option key={mode} value={mode}>
                          {comparisonLabels[mode]}
                        </option>
                      ),
                    )}
                  </select>
                </label>
                <button
                  className="button secondary"
                  disabled={busy || !unknownResult.candidateCount}
                  onClick={refineUnknown}
                >
                  Refine unknown scan
                </button>
              </div>
              <div className="lab-controls">
                <label>
                  Exact value after comparison
                  <input
                    value={unknownExact}
                    onChange={(event) => setUnknownExact(event.target.value)}
                    placeholder={scanLabels[unknownType]}
                  />
                </label>
                <button
                  className="button secondary"
                  disabled={
                    busy ||
                    !unknownResult.candidateCount ||
                    !unknownExact.trim()
                  }
                  onClick={refineUnknownExact}
                >
                  Exact refine into standard results
                </button>
              </div>
              <p role="status">
                {unknownResult.candidateCount.toLocaleString()} candidates ·{" "}
                {unknownResult.bytesScanned.toLocaleString()} bytes read this
                pass.
                {unknownResult.limited && " Resource or display limit reached."}
                {unknownResult.nextAddress &&
                  ` Next start address: 0x${unknownResult.nextAddress}.`}
              </p>
              {unknownResult.addresses.length > 0 && (
                <div className="lab-results">
                  {unknownResult.addresses.map((address) => (
                    <button
                      className={`lab-address ${unknownAddress === address ? "selected" : ""}`}
                      type="button"
                      key={address}
                      onClick={() => {
                        setUnknownAddress(address);
                        setUnknownRead("");
                      }}
                    >
                      0x{address}
                    </button>
                  ))}
                </div>
              )}
              {unknownAddress && (
                <div className="lab-controls">
                  <button
                    className="button secondary"
                    disabled={busy}
                    onClick={readUnknownAddress}
                  >
                    <RefreshCw size={15} /> Read selected value
                  </button>
                  {unknownRead && (
                    <span>
                      0x{unknownAddress} · {unknownRead}
                    </span>
                  )}
                </div>
              )}
            </>
          )}
        </div>
      )}
      <div className="lab-controls">
        <label>
          Value type
          <select
            value={scanType}
            disabled={busy}
            onChange={(event) => {
              const nextType = event.target.value as ScanType;
              setScanType(nextType);
              if (!numericScanTypes.includes(nextType)) setScanMode("exact");
              setResult(null);
              setAddressFilter("");
              setResultPage(0);
              setSelectedAddress("");
              setObservation(null);
              setLastComparison(null);
              setComparisonReady(false);
              setScannedValue(null);
            }}
          >
            {(Object.keys(scanLabels) as ScanType[]).map((type) => (
              <option key={type} value={type}>
                {scanLabels[type]}
                {type !== "i32" && " · inspection only"}
              </option>
            ))}
          </select>
        </label>
        {numericScanTypes.includes(scanType) && (
          <label>
            New scan mode
            <select
              value={scanMode}
              disabled={busy}
              onChange={(event) => setScanMode(event.target.value as ScanMode)}
            >
              {(Object.keys(scanModeLabels) as ScanMode[]).map((mode) => (
                <option key={mode} value={mode}>
                  {scanModeLabels[mode]}
                </option>
              ))}
            </select>
          </label>
        )}
        <label>
          {scanMode === "between" ? "Lower bound" : scanModeLabels[scanMode]} ·{" "}
          {scanLabels[scanType].toLowerCase()}
          <input
            type="text"
            inputMode={
              scanType === "utf8" || scanType === "hex" || scanType === "aob"
                ? "text"
                : "decimal"
            }
            placeholder={
              scanType === "hex"
                ? "DE AD BE EF"
                : scanType === "aob"
                  ? "48 8B ?? 90"
                  : undefined
            }
            value={value}
            disabled={busy}
            onChange={(event) => setValue(event.target.value)}
          />
        </label>
        {scanMode === "between" && (
          <label>
            Upper bound
            <input
              type="text"
              inputMode="decimal"
              value={upperValue}
              disabled={busy}
              onChange={(event) => setUpperValue(event.target.value)}
            />
          </label>
        )}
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
          Exact refine
        </button>
        {scanning && (
          <button className="button secondary" onClick={cancel}>
            <Square size={15} /> Stop scan
          </button>
        )}
        {result?.nextAddress &&
          result.addresses.length < 1000 &&
          resultQuery ===
            JSON.stringify([
              scanType,
              scanMode === "exact" ? null : scanMode,
              value.trim(),
              scanMode === "between" ? upperValue.trim() : null,
            ]) && (
            <button
              className="button secondary"
              disabled={!process || !acknowledged || busy}
              onClick={() => scan(false, result.nextAddress ?? undefined)}
            >
              Scan next range
            </button>
          )}
      </div>
      {result && comparisonReady && (
        <div className="lab-controls">
          <label>
            Compare with previous scan
            <select
              value={comparisonMode}
              disabled={busy}
              onChange={(event) =>
                setComparisonMode(event.target.value as ComparisonMode)
              }
            >
              {(Object.keys(comparisonLabels) as ComparisonMode[]).map(
                (mode) => (
                  <option key={mode} value={mode}>
                    {comparisonLabels[mode]}
                  </option>
                ),
              )}
            </select>
          </label>
          <button
            className="button secondary"
            disabled={
              !process || !acknowledged || !result.addresses.length || busy
            }
            onClick={compare}
          >
            Refine by comparison
          </button>
          <span>
            Each comparison updates the observed baseline. Use an exact refine
            before applying a value.
          </span>
        </div>
      )}
      {result && (
        <div>
          <h3>{result.addresses.length} matching addresses</h3>
          <p>
            {result.bytesScanned.toLocaleString()} bytes read.
            {lastComparison &&
              ` ${comparisonLabels[lastComparison]} since the previous scan.`}
            {numericScanTypes.includes(scanType) &&
              !comparisonReady &&
              " Threshold results are read-only until an exact refine."}
            {result.cancelled && " Scan stopped by user."}
            {result.limited &&
              " A per-scan resource limit was reached; more matches may exist."}{" "}
            Addresses are temporary and can change after a restart or load.
            {scanType !== "i32" && " Results for this type are read-only."}
            {(scanType === "f32" || scanType === "f64") &&
              " Floating-point values use exact IEEE 754 representations and may differ from rounded game displays."}
          </p>
          <div className="lab-controls">
            <label>
              Filter addresses
              <input
                type="search"
                placeholder="Hex address fragment"
                value={addressFilter}
                onChange={(event) => {
                  setAddressFilter(event.target.value);
                  setResultPage(0);
                }}
              />
            </label>
            <span>{filteredAddresses.length} shown after filtering</span>
          </div>
          <div className="lab-results">
            {visibleAddresses.map((address) => (
              <button
                className={`lab-address ${selectedAddress === address ? "selected" : ""}`}
                key={address}
                type="button"
                onClick={() => {
                  setSelectedAddress(address);
                  setObservation(null);
                }}
              >
                0x{address}
              </button>
            ))}
          </div>
          {resultPageCount > 1 && (
            <div className="lab-controls">
              <button
                className="button secondary"
                disabled={resultPage === 0}
                onClick={() => setResultPage((page) => page - 1)}
              >
                Previous
              </button>
              <span>
                Page {resultPage + 1} of {resultPageCount}
              </span>
              <button
                className="button secondary"
                disabled={resultPage + 1 >= resultPageCount}
                onClick={() => setResultPage((page) => page + 1)}
              >
                Next
              </button>
            </div>
          )}
        </div>
      )}
      {selectedAddress && result && (
        <div className="lab-controls">
          <button
            className="button secondary"
            disabled={!process || !acknowledged || busy}
            onClick={inspectSelectedAddress}
          >
            <RefreshCw size={15} /> Read current value
          </button>
          {observation?.address === selectedAddress && (
            <span>
              0x{selectedAddress} · Previous read: {observation.previous ?? "—"}
              {" · "}Current read: {observation.current}
            </span>
          )}
        </div>
      )}
      {process && (
        <div className="settings-panel">
          <h3>Saved address notes</h3>
          <p>
            Notes retain an absolute address for one process session. They never
            activate a trainer or transfer to a restarted game.
          </p>
          {selectedAddress && result && acknowledged && (
            <div className="lab-controls">
              <label>
                Description for 0x{selectedAddress}
                <input
                  value={noteDescription}
                  maxLength={100}
                  onChange={(event) => setNoteDescription(event.target.value)}
                  placeholder="What this address may represent"
                />
              </label>
              <label>
                Group (optional)
                <input
                  value={noteGroup}
                  maxLength={40}
                  onChange={(event) => setNoteGroup(event.target.value)}
                  placeholder="Investigation group"
                />
              </label>
              <button
                className="button secondary"
                disabled={busy || !noteDescription.trim()}
                onClick={saveAddressNote}
              >
                Save address
              </button>
            </div>
          )}
          {visibleAddressNotes.length === 0 ? (
            <p>No saved address notes for this game.</p>
          ) : (
            <div className="lab-region-scroll">
              <table className="lab-region-table">
                <thead>
                  <tr>
                    <th>Group</th>
                    <th>Description</th>
                    <th>Address</th>
                    <th>Type</th>
                    <th>Session</th>
                    <th>Current read</th>
                    <th>Actions</th>
                  </tr>
                </thead>
                <tbody>
                  {visibleAddressNotes.map((note) => {
                    const sameSession =
                      note.pid === process.pid &&
                      note.startTime === process.startTime;
                    return (
                      <tr key={note.id}>
                        <td>{note.groupName || "—"}</td>
                        <td>{note.description}</td>
                        <td>0x{note.address}</td>
                        <td>{scanLabels[note.valueType]}</td>
                        <td>{sameSession ? "Current" : "Previous"}</td>
                        <td>
                          {noteRead?.id === note.id ? noteRead.value : "—"}
                        </td>
                        <td>
                          <button
                            className="button secondary"
                            disabled={!sameSession || !acknowledged || busy}
                            onClick={() => readAddressNote(note)}
                          >
                            Read
                          </button>{" "}
                          <button
                            className="button secondary"
                            disabled={busy}
                            onClick={() => removeAddressNote(note)}
                          >
                            Remove
                          </button>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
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
