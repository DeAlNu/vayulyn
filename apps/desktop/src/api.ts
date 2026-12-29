import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AddDownloadPayload,
  BatchQueuePayload,
  DiskSpaceInfo,
  DomainSession,
  DownloadEvent,
  DownloadRecord,
  EngineInfo,
  EngineSettingsPayload,
  GrabbedBatch,
  GrabbedLink,
  InterceptPayload,
  LogEntry,
  MediaExtractInfo,
  ProbeMetadata,
  Segment,
  SidecarStatus,
  SystemHealthStatus,
  VerifiedLink,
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
  expandBatchUrls: (rawText: string) =>
    invoke<string[]>("expand_batch_urls", { rawText }),
  extractGrabbedLinks: (rawText: string) =>
    invoke<GrabbedLink[]>("extract_grabbed_links", { rawText }),
  extractGrabbedBatch: (rawText: string) =>
    invoke<GrabbedBatch>("extract_grabbed_batch", { rawText }),
  verifyBatchUrls: (
    urls: string[],
    headers: Record<string, string> = {},
    resolveHosters = true
  ) =>
    invoke<VerifiedLink[]>("verify_batch_urls", {
      urls,
      headers,
      resolveHosters,
    }),
  addBatchDownloadsPro: (payload: BatchQueuePayload) =>
    invoke<DownloadRecord[]>("add_batch_downloads_pro", { payload }),
  addBatchDownloads: (
    urls: string[],
    saveDir: string | undefined,
    maxConnections: number,
    startImmediately: boolean
  ) =>
    invoke<DownloadRecord[]>("add_batch_downloads", {
      urls,
      saveDir,
      maxConnections,
      startImmediately,
    }),
  downloadStreamUrl: (
    url: string,
    saveDir: string | undefined,
    filename: string | undefined,
    headers: Record<string, string> = {}
  ) =>
    invoke<string>("download_stream_url", { url, saveDir, filename, headers }),
  pauseDownload: (downloadId: string) =>
    invoke<void>("pause_download", { downloadId }),
  resumeDownload: (downloadId: string) =>
    invoke<void>("resume_download", { downloadId }),
  startAllQueued: () => invoke<number>("start_all_queued"),
  retryAllFailed: () => invoke<number>("retry_all_failed"),
  pauseAllActive: () => invoke<number>("pause_all_active"),
  checkDiskSpace: (path?: string) =>
    invoke<DiskSpaceInfo | null>("check_disk_space", { path }),
  checkDuplicateUrl: (url: string) =>
    invoke<DownloadRecord | null>("check_duplicate_url", { url }),
  hideToTray: () => invoke<void>("hide_to_tray"),
  safeQuitApp: () => invoke<void>("safe_quit_app"),
  cancelShutdown: () => invoke<EngineInfo>("cancel_shutdown_command"),
  getSystemHealth: () => invoke<SystemHealthStatus>("get_system_health"),
  openUrlInBrowser: (url: string) =>
    invoke<void>("open_url_in_browser", { url }),
  listDomainSessions: () => invoke<DomainSession[]>("list_domain_sessions"),
  saveDomainSession: (
    host: string,
    cookie: string,
    userAgent?: string,
    referer?: string
  ) =>
    invoke<DomainSession[]>("save_domain_session", {
      host,
      cookie,
      userAgent,
      referer,
    }),
  removeDomainSession: (host: string) =>
    invoke<DomainSession[]>("remove_domain_session", { host }),
  browseFolder: (initialDir?: string) =>
    invoke<string | null>("browse_folder", { initialDir }),
  prestartInterceptDownload: (payload: AddDownloadPayload) =>
    invoke<DownloadRecord>("prestart_intercept_download", { payload }),
  commitInterceptDownload: (
    downloadId: string,
    saveDir: string,
    filename: string,
    startNow: boolean
  ) =>
    invoke<DownloadRecord>("commit_intercept_download", {
      downloadId,
      saveDir,
      filename,
      startNow,
    }),
  cancelInterceptDownload: (downloadId: string) =>
    invoke<void>("cancel_intercept_download", { downloadId }),
  deleteDownloadsBulk: (downloadIds: string[], deleteFiles: boolean) =>
    invoke<number>("delete_downloads_bulk", { downloadIds, deleteFiles }),
  pauseDownloadsBulk: (downloadIds: string[]) =>
    invoke<number>("pause_downloads_bulk", { downloadIds }),
  resumeDownloadsBulk: (downloadIds: string[]) =>
    invoke<number>("resume_downloads_bulk", { downloadIds }),
  redownloadItem: (downloadId: string) =>
    invoke<DownloadRecord>("redownload_item", { downloadId }),
  refreshDownloadLink: (downloadId: string, newUrl: string) =>
    invoke<void>("refresh_download_link", { downloadId, newUrl }),
  deleteDownload: (downloadId: string, deleteFiles: boolean) =>
    invoke<void>("delete_download", { downloadId, deleteFiles }),
  setGlobalSpeedLimit: (limitBps: number | null) =>
    invoke<void>("set_global_speed_limit", { limitBps }),
  setMaxConcurrentDownloads: (maxConcurrent: number) =>
    invoke<EngineInfo>("set_max_concurrent_downloads", { maxConcurrent }),
  setAutomationFlags: (
    autoSort: boolean,
    autoExtractZip: boolean,
    shutdownOnComplete: boolean,
    proxyUrl: string | null
  ) =>
    invoke<void>("set_automation_flags", {
      autoSort,
      autoExtractZip,
      shutdownOnComplete,
      proxyUrl,
    }),
  updateEngineSettings: (payload: EngineSettingsPayload) =>
    invoke<EngineInfo>("update_engine_settings", { payload }),
  resetOptimalSettings: () => invoke<EngineInfo>("reset_optimal_settings"),
  getSidecarStatus: () => invoke<SidecarStatus>("get_sidecar_status"),
  installYtdlpSidecar: () => invoke<SidecarStatus>("install_ytdlp_sidecar"),
  installFfmpegSidecar: () => invoke<SidecarStatus>("install_ffmpeg_sidecar"),
  probeMediaYtdlp: (url: string) =>
    invoke<MediaExtractInfo>("probe_media_ytdlp", { url }),
  getRecentLogs: (limit = 300) =>
    invoke<LogEntry[]>("get_recent_logs", { limit }),
  clearLogs: () => invoke<void>("clear_logs"),
  logFrontendEvent: (
    level: string,
    component: string,
    message: string,
    details?: string
  ) => invoke<void>("log_frontend_event", { level, component, message, details }),
  getDiagnosticReport: () => invoke<string>("get_diagnostic_report"),
  openLogFolder: () => invoke<void>("open_log_folder"),
  downloadMediaYtdlp: (
    url: string,
    title: string | null,
    formatSpec: string | null,
    audioOnly: boolean,
    clipRange: string | null,
    saveDir: string | undefined
  ) =>
    invoke<string>("download_media_ytdlp", {
      url,
      title,
      formatSpec,
      audioOnly,
      clipRange,
      saveDir,
    }),
  extractZipArchive: (path: string) =>
    invoke<string>("extract_zip_archive", { path }),
  openFileInOs: (path: string) => invoke<void>("open_file_in_os", { path }),
  revealInExplorer: (path: string) =>
    invoke<void>("reveal_in_explorer", { path }),
  onEvent: (handler: (event: DownloadEvent) => void): Promise<UnlistenFn> =>
    listen<DownloadEvent>("vayulyn://event", (evt) => handler(evt.payload)),
  onMediaGrab: (handler: (url: string) => void): Promise<UnlistenFn> =>
    listen<string>("vayulyn://media-grab", (evt) => handler(evt.payload)),
  onInterceptDownload: (
    handler: (payload: InterceptPayload) => void
  ): Promise<UnlistenFn> =>
    listen<InterceptPayload>("vayulyn://intercept-download", (evt) =>
      handler(evt.payload)
    ),
  onBatchGrab: (handler: (rawText: string) => void): Promise<UnlistenFn> =>
    listen<string>("vayulyn://batch-grab", (evt) => handler(evt.payload)),
  onToast: (handler: (msg: string) => void): Promise<UnlistenFn> =>
    listen<string>("vayulyn://toast", (evt) => handler(evt.payload)),
  onLog: (handler: (entry: LogEntry) => void): Promise<UnlistenFn> =>
    listen<LogEntry>("vayulyn://log", (evt) => handler(evt.payload)),
  onCloseConfirm: (handler: (activeCount: number) => void): Promise<UnlistenFn> =>
    listen<number>("vayulyn://close-confirm", (evt) => handler(evt.payload)),
  onSystemStatus: (
    handler: (status: SystemHealthStatus) => void
  ): Promise<UnlistenFn> =>
    listen<SystemHealthStatus>("vayulyn://system-status", (evt) =>
      handler(evt.payload)
    ),
  onSessionSynced: (
    handler: (payload: { host: string; cookie_count: number }) => void
  ): Promise<UnlistenFn> =>
    listen<{ host: string; cookie_count: number }>(
      "vayulyn://session-synced",
      (evt) => handler(evt.payload)
    ),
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

export function formatDuration(seconds?: number | null): string {
  if (seconds === null || seconds === undefined || !Number.isFinite(seconds) || seconds < 0) {
    return "—";
  }
  const s = Math.floor(seconds);
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  const remS = s % 60;
  if (m < 60) return `${m}m ${remS}s`;
  const h = Math.floor(m / 60);
  return `${h}h ${m % 60}m ${remS}s`;
}

export function formatTimestamp(iso?: string | null): string {
  if (!iso) return "—";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "—";
  return d.toLocaleTimeString([], {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  }) + " · " + d.toLocaleDateString([], { month: "short", day: "2-digit" });
}
