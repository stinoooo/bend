import { isTauri } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";

export async function pickLocalFile(name: string, extension: string) {
  if (!isTauri()) {
    throw new Error("File selection is available in the Windows desktop app");
  }
  const selected = await open({
    multiple: false,
    directory: false,
    filters: [{ name, extensions: [extension] }],
  });
  return typeof selected === "string" ? selected : null;
}

export async function pickExportPath(
  defaultPath: string,
  name = "Bend Sandbox saves",
  extension = "bendsave",
) {
  if (!isTauri()) {
    throw new Error("Save export is available in the Windows desktop app");
  }
  return save({
    defaultPath,
    filters: [{ name, extensions: [extension] }],
  });
}
