import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AddDownloadPayload,
  DownloadEvent,
  DownloadRecord,
  EngineInfo,
  ProbeMetadata,
  Segment,
} from "./types";

export const api = {
  getEngineInfo: () => invoke<EngineInfo>("get_engine_info"),
  listDownloads: () => invoke<DownloadRecord[]>("list_downloads"),
  getSegments: (downloadId: string) =>
    invoke<Segment[]>("get_segments", { downloadId }),
  probeUrl: (url: string, headers: Record<string, string> = {}) =>
    invoke<ProbeMetadata>("probe_url", { url, headers }),
  addAndStartDownload: (payload: AddDownloadPayload) =>
    invoke<DownloadRecord>("add_and_start_download", { payload }),
  pauseDownload: (downloadId: string) =>
    invoke<void>("pause_download", { downloadId }),
  resumeDownload: (downloadId: string) =>
    invoke<void>("resume_download", { downloadId }),
  refreshDownloadLink: (downloadId: string, newUrl: string) =>
    invoke<void>("refresh_download_link", { downloadId, newUrl }),
  deleteDownload: (downloadId: string, deleteFiles: boolean) =>
    invoke<void>("delete_download", { downloadId, deleteFiles }),
  setGlobalSpeedLimit: (limitBps: number | null) =>
    invoke<void>("set_global_speed_limit", { limitBps }),
  openFileInOs: (path: string) => invoke<void>("open_file_in_os", { path }),
  revealInExplorer: (path: string) =>
    invoke<void>("reveal_in_explorer", { path }),
  onEvent: (handler: (event: DownloadEvent) => void): Promise<UnlistenFn> =>
    listen<DownloadEvent>("vayulyn://event", (evt) => handler(evt.payload)),
};

export function formatBytes(bytes?: number | null): string {
  if (bytes === null || bytes === undefined) return "—";
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KiB", "MiB", "GiB", "TiB"];
  let value = bytes / 1024;
  let unitIdx = 0;
  while (value >= 1024 && unitIdx < units.length - 1) {
    value /= 1024;
    unitIdx++;
  }
  return `${value.toFixed(value >= 100 ? 0 : value >= 10 ? 1 : 2)} ${units[unitIdx]}`;
}

export function formatEta(seconds?: number | null): string {
  if (seconds === null || seconds === undefined || !Number.isFinite(seconds)) {
    return "--";
  }
  if (seconds < 60) return `${Math.max(0, Math.round(seconds))}s`;
  const mins = Math.floor(seconds / 60);
  const secs = Math.round(seconds % 60);
  if (mins < 60) return `${mins}m ${secs}s`;
  const hrs = Math.floor(mins / 60);
  return `${hrs}h ${mins % 60}m`;
}
