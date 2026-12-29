import React, { useEffect, useState } from "react";
import {
  CheckCircle2,
  Clock,
  Download,
  FolderOpen,
  HardDrive,
  Loader2,
  Plus,
  Power,
  RotateCcw,
  Settings,
  Shield,
  Sliders,
  Trash2,
  X,
} from "lucide-react";
import { api, formatBytes } from "../api";
import { translations, type Locale } from "../i18n";
import type {
  DiskSpaceInfo,
  EngineInfo,
  EngineSettingsPayload,
  SidecarStatus,
} from "../types";

type SettingsTab = "general" | "storage" | "downloads" | "connection" | "resilience";

interface Props {
  locale: Locale;
  darkMode: boolean;
  engineInfo: EngineInfo | null;
  scheduledTime: string;
  onChangeLocale: (loc: Locale) => void;
  onToggleDark: (dark: boolean) => void;
  onSaveSettings: (
    payload: EngineSettingsPayload,
    scheduledTime: string
  ) => Promise<void>;
  onResetOptimal: () => Promise<EngineInfo>;
  onClose: () => void;
}

export const SettingsModal: React.FC<Props> = ({
  locale,
  darkMode,
  engineInfo,
  scheduledTime: initScheduledTime,
  onChangeLocale,
  onToggleDark,
  onSaveSettings,
  onResetOptimal,
  onClose,
}) => {
  const t = translations[locale];
  const [tab, setTab] = useState<SettingsTab>("storage");

  const [defaultDir, setDefaultDir] = useState(
    engineInfo?.default_download_dir ?? ""
  );
  const [tempDir, setTempDir] = useState(engineInfo?.temp_download_dir ?? "");
  const [finalDisk, setFinalDisk] = useState<DiskSpaceInfo | null>(null);
  const [tempDisk, setTempDisk] = useState<DiskSpaceInfo | null>(null);

  const [speedKib, setSpeedKib] = useState(
    engineInfo?.global_speed_limit_bps
      ? String(Math.round(engineInfo.global_speed_limit_bps / 1024))
      : "0"
  );
  const [maxConcurrent, setMaxConcurrent] = useState(
    engineInfo?.max_concurrent_downloads ?? 3
  );
  const [defaultConns, setDefaultConns] = useState(
    engineInfo?.default_max_connections ?? 8
  );
  const [hostLimits, setHostLimits] = useState<Array<[string, number]>>(() =>
    Object.entries(engineInfo?.host_connection_limits ?? {})
  );
  const [newRuleHost, setNewRuleHost] = useState("");
  const [newRuleConns, setNewRuleConns] = useState(4);
  const [preferHttp1, setPreferHttp1] = useState(
    engineInfo?.prefer_http1_for_segments ?? true
  );
  const [preDownloadOnDialog, setPreDownloadOnDialog] = useState(
    engineInfo?.pre_download_on_dialog ?? true
  );
  const [minSplitKib, setMinSplitKib] = useState(
    engineInfo?.min_split_kib ?? 512
  );
  const [maxRetries, setMaxRetries] = useState(
    engineInfo?.max_retries_per_segment ?? 6
  );
  const [connectTimeout, setConnectTimeout] = useState(
    engineInfo?.connect_timeout_secs ?? 20
  );
  const [readTimeout, setReadTimeout] = useState(
    engineInfo?.read_timeout_secs ?? 30
  );
  const [autoSort, setAutoSort] = useState(engineInfo?.auto_sort ?? false);
  const [autoExtractZip, setAutoExtractZip] = useState(
    engineInfo?.auto_extract_zip ?? false
  );
  const [shutdownOnComplete, setShutdownOnComplete] = useState(
    engineInfo?.shutdown_on_complete ?? false
  );
  const [proxyUrl, setProxyUrl] = useState(engineInfo?.proxy_url ?? "");
  const [closeToTray, setCloseToTray] = useState(
    engineInfo?.close_to_tray ?? true
  );
  const [confirmDelete, setConfirmDelete] = useState(
    engineInfo?.confirm_delete ?? true
  );
  const [preventSleep, setPreventSleep] = useState(
    engineInfo?.prevent_sleep ?? true
  );
  const [autoRetryOnReconnect, setAutoRetryOnReconnect] = useState(
    engineInfo?.auto_retry_on_reconnect ?? true
  );
  const [maxAutoReconnectCycles, setMaxAutoReconnectCycles] = useState(
    engineInfo?.max_auto_reconnect_cycles ?? 5
  );
  const [scheduledTime, setScheduledTime] = useState(initScheduledTime);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [sidecars, setSidecars] = useState<SidecarStatus | null>(null);
  const [installing, setInstalling] = useState(false);
  const [installingFfmpeg, setInstallingFfmpeg] = useState(false);
  const [resetting, setResetting] = useState(false);

  useEffect(() => {
    void api.getSidecarStatus().then(setSidecars).catch(() => {});
  }, []);

  useEffect(() => {
    if (!defaultDir.trim()) return;
    let active = true;
    const timer = setTimeout(() => {
      void api
        .checkDiskSpace(defaultDir.trim())
        .then((d) => {
          if (active) setFinalDisk(d);
        })
        .catch(() => {});
    }, 200);
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [defaultDir]);

  useEffect(() => {
    if (!tempDir.trim()) return;
    let active = true;
    const timer = setTimeout(() => {
      void api
        .checkDiskSpace(tempDir.trim())
        .then((d) => {
          if (active) setTempDisk(d);
        })
        .catch(() => {});
    }, 200);
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [tempDir]);

  const handleBrowse = async (target: "final" | "temp") => {
    try {
      const picked = await api.browseFolder(
        target === "final" ? defaultDir : tempDir
      );
      if (picked) {
        if (target === "final") setDefaultDir(picked);
        else setTempDir(picked);
      }
    } catch {
      // ignore cancelled
    }
  };

  const handleAddHostRule = () => {
    const clean = newRuleHost
      .trim()
      .toLowerCase()
      .replace(/^https?:\/\//, "")
      .replace(/\/.*$/, "")
      .replace(/^www\./, "");
    if (!clean) return;
    setHostLimits((prev) => [
      ...prev.filter(([h]) => h !== clean),
      [clean, Math.max(1, Math.min(32, Number(newRuleConns) || 4))],
    ]);
    setNewRuleHost("");
  };

  const handleInstallYtdlp = async () => {
    setInstalling(true);
    try {
      setSidecars(await api.installYtdlpSidecar());
    } finally {
      setInstalling(false);
    }
  };

  const handleInstallFfmpeg = async () => {
    setInstallingFfmpeg(true);
    try {
      setSidecars(await api.installFfmpegSidecar());
    } finally {
      setInstallingFfmpeg(false);
    }
  };

  const handleReset = async () => {
    setResetting(true);
    try {
      const optimal = await onResetOptimal();
      setDefaultDir(optimal.default_download_dir);
      setTempDir(optimal.temp_download_dir);
      setSpeedKib("0");
      setMaxConcurrent(optimal.max_concurrent_downloads);
      setDefaultConns(optimal.default_max_connections);
      setHostLimits(Object.entries(optimal.host_connection_limits ?? {}));
      setPreferHttp1(optimal.prefer_http1_for_segments);
      setPreDownloadOnDialog(optimal.pre_download_on_dialog);
      setMinSplitKib(optimal.min_split_kib);
      setMaxRetries(optimal.max_retries_per_segment);
      setConnectTimeout(optimal.connect_timeout_secs);
      setReadTimeout(optimal.read_timeout_secs);
      setAutoSort(optimal.auto_sort);
      setAutoExtractZip(optimal.auto_extract_zip);
      setShutdownOnComplete(optimal.shutdown_on_complete);
      setProxyUrl(optimal.proxy_url ?? "");
      setCloseToTray(optimal.close_to_tray);
      setConfirmDelete(optimal.confirm_delete);
      setPreventSleep(optimal.prevent_sleep);
      setAutoRetryOnReconnect(optimal.auto_retry_on_reconnect);
      setMaxAutoReconnectCycles(optimal.max_auto_reconnect_cycles);
      setScheduledTime("");
      setSaveError(null);
    } finally {
      setResetting(false);
    }
  };

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    setSaveError(null);
    const num = Number(speedKib);
    const bps = Number.isFinite(num) && num > 0 ? Math.round(num * 1024) : null;
    const hostMap: Record<string, number> = {};
    for (const [host, limit] of hostLimits) {
      if (host.trim()) hostMap[host.trim()] = limit;
    }

    try {
      await onSaveSettings(
        {
          default_download_dir: defaultDir.trim() || null,
          temp_download_dir: tempDir.trim() || null,
          global_speed_limit_bps: bps,
          max_concurrent_downloads: Math.max(
            1,
            Math.min(16, Number(maxConcurrent) || 3)
          ),
          default_max_connections: Math.max(
            1,
            Math.min(32, Number(defaultConns) || 8)
          ),
          host_connection_limits: hostMap,
          prefer_http1_for_segments: preferHttp1,
          pre_download_on_dialog: preDownloadOnDialog,
          min_split_kib: Math.max(64, Math.min(16384, Number(minSplitKib) || 512)),
          max_retries_per_segment: Math.max(
            0,
            Math.min(30, Number(maxRetries) || 6)
          ),
          connect_timeout_secs: Math.max(
            5,
            Math.min(120, Number(connectTimeout) || 20)
          ),
          read_timeout_secs: Math.max(
            5,
            Math.min(300, Number(readTimeout) || 30)
          ),
          auto_sort: autoSort,
          auto_extract_zip: autoExtractZip,
          shutdown_on_complete: shutdownOnComplete,
          proxy_url: proxyUrl.trim() || null,
          close_to_tray: closeToTray,
          confirm_delete: confirmDelete,
          prevent_sleep: preventSleep,
          auto_retry_on_reconnect: autoRetryOnReconnect,
          max_auto_reconnect_cycles: Math.max(
            0,
            Math.min(20, Number(maxAutoReconnectCycles) || 5)
          ),
        },
        scheduledTime
      );
      onClose();
    } catch (err) {
      setSaveError(String(err));
    }
  };

  const inputClass =
    "w-full rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5 text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)] tabular-nums";

  const tabs: Array<{ key: SettingsTab; label: string; icon: React.ReactNode }> = [
    { key: "storage", label: "Save To & Temp", icon: <HardDrive className="h-3.5 w-3.5" /> },
    { key: "connection", label: "Connection", icon: <Sliders className="h-3.5 w-3.5" /> },
    { key: "downloads", label: "Downloads & Popups", icon: <Download className="h-3.5 w-3.5" /> },
    { key: "general", label: "General & Tray", icon: <Settings className="h-3.5 w-3.5" /> },
    { key: "resilience", label: "Resilience & Tools", icon: <Shield className="h-3.5 w-3.5" /> },
  ];

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-4"
      style={{ backgroundColor: "var(--backdrop)" }}
    >
      <div className="flex max-h-[90vh] w-full max-w-3xl flex-col overflow-hidden rounded-lg border border-[var(--border)] bg-[var(--bg-surface)] shadow-xl">
        {/* Header */}
        <div className="flex items-center justify-between border-b border-[var(--border)] bg-[var(--bg-chrome)] px-5 py-3">
          <div className="flex items-center gap-2">
            <Settings className="h-4 w-4 text-[var(--text-secondary)]" />
            <h2 className="text-sm font-semibold text-[var(--text-primary)]">
              {t.modal.settingsTitle}
            </h2>
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={resetting}
              onClick={() => void handleReset()}
              className="inline-flex items-center gap-1 rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1 text-[11px] font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)] disabled:opacity-50"
            >
              <RotateCcw className="h-3 w-3" />
              {resetting ? "Resetting..." : "Optimal Defaults"}
            </button>
            <button
              type="button"
              onClick={onClose}
              className="rounded-md p-1 text-[var(--text-muted)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
            >
              <X className="h-4 w-4" />
            </button>
          </div>
        </div>

        {/* 5-Tab Bar */}
        <div className="flex overflow-x-auto border-b border-[var(--border)] bg-[var(--bg-chrome)] px-3">
          {tabs.map((item) => {
            const active = tab === item.key;
            return (
              <button
                key={item.key}
                type="button"
                onClick={() => setTab(item.key)}
                className={`inline-flex shrink-0 items-center gap-1.5 border-b-2 px-3 py-2 text-xs font-medium transition-colors ${
                  active
                    ? "border-[var(--accent)] text-[var(--text-primary)]"
                    : "border-transparent text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                }`}
              >
                {item.icon}
                {item.label}
              </button>
            );
          })}
        </div>

        <form onSubmit={handleSave} className="flex min-h-0 flex-1 flex-col">
          <div className="flex-1 space-y-4 overflow-y-auto p-5">
            {tab === "storage" && (
              <div className="space-y-4">
                <div className="rounded-md border border-[var(--border)] bg-[var(--bg-chrome)] p-4 space-y-3">
                  <div>
                    <div className="mb-1 flex items-center justify-between text-xs">
                      <label className="font-semibold text-[var(--text-primary)]">
                        Final Download Directory
                      </label>
                      {finalDisk && (
                        <span className="tabular-nums font-mono text-[10px] text-[var(--text-muted)]">
                          Free: {formatBytes(finalDisk.available_bytes)} / {formatBytes(finalDisk.total_bytes)} ({finalDisk.path})
                        </span>
                      )}
                    </div>
                    <div className="flex gap-2">
                      <input
                        type="text"
                        value={defaultDir}
                        onChange={(e) => setDefaultDir(e.target.value)}
                        placeholder="D:\Downloads"
                        className={`${inputClass} flex-1 font-mono`}
                      />
                      <button
                        type="button"
                        onClick={() => void handleBrowse("final")}
                        className="inline-flex shrink-0 items-center gap-1.5 rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3 py-1.5 text-xs font-medium text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
                      >
                        <FolderOpen className="h-3.5 w-3.5" />
                        Browse...
                      </button>
                    </div>
                    <p className="mt-1 text-[11px] text-[var(--text-muted)]">
                      Completed files are atomically moved here. Defaults to <code>D:\Downloads</code> on this device so drive <code>C:</code> stays free.
                    </p>
                  </div>

                  <div className="border-t border-[var(--border)] pt-3">
                    <div className="mb-1 flex items-center justify-between text-xs">
                      <label className="font-semibold text-[var(--text-primary)]">
                        Temporary Downloading Directory (.vayulyn.part)
                      </label>
                      {tempDisk && (
                        <span className="tabular-nums font-mono text-[10px] text-[var(--text-muted)]">
                          Free: {formatBytes(tempDisk.available_bytes)} ({tempDisk.path})
                        </span>
                      )}
                    </div>
                    <div className="flex gap-2">
                      <input
                        type="text"
                        value={tempDir}
                        onChange={(e) => setTempDir(e.target.value)}
                        placeholder="D:\Downloads\.vayulyn-temp"
                        className={`${inputClass} flex-1 font-mono`}
                      />
                      <button
                        type="button"
                        onClick={() => void handleBrowse("temp")}
                        className="inline-flex shrink-0 items-center gap-1.5 rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3 py-1.5 text-xs font-medium text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
                      >
                        <FolderOpen className="h-3.5 w-3.5" />
                        Browse...
                      </button>
                    </div>
                    <p className="mt-1 text-[11px] text-[var(--text-muted)]">
                      In-progress partial files live here. Placing temp and final on the same drive gives instant zero-copy finalization.
                    </p>
                  </div>
                </div>

                <div className="space-y-2 rounded-md border border-[var(--border)] bg-[var(--bg-chrome)] p-3.5 text-xs">
                  <div className="font-semibold text-[var(--text-primary)]">
                    Post-Download Organization
                  </div>
                  <label className="flex cursor-pointer items-center justify-between text-[var(--text-secondary)]">
                    <span>Auto-Sort completed files into Category subfolders</span>
                    <input
                      type="checkbox"
                      checked={autoSort}
                      onChange={(e) => setAutoSort(e.target.checked)}
                      className="accent-[var(--accent)]"
                    />
                  </label>
                  <label className="flex cursor-pointer items-center justify-between text-[var(--text-secondary)]">
                    <span>Auto-Extract completed .zip archives (Zip-Slip safe)</span>
                    <input
                      type="checkbox"
                      checked={autoExtractZip}
                      onChange={(e) => setAutoExtractZip(e.target.checked)}
                      className="accent-[var(--accent)]"
                    />
                  </label>
                </div>
              </div>
            )}

            {tab === "connection" && (
              <div className="space-y-4">
                <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
                  <div>
                    <label className="mb-1 block text-[11px] font-medium text-[var(--text-secondary)]">
                      Max Concurrent Files
                    </label>
                    <input
                      type="number"
                      min={1}
                      max={16}
                      value={maxConcurrent}
                      onChange={(e) => setMaxConcurrent(Number(e.target.value))}
                      className={inputClass}
                    />
                  </div>
                  <div>
                    <label className="mb-1 block text-[11px] font-medium text-[var(--text-secondary)]">
                      Default Conns / File
                    </label>
                    <input
                      type="number"
                      min={1}
                      max={32}
                      value={defaultConns}
                      onChange={(e) => setDefaultConns(Number(e.target.value))}
                      className={inputClass}
                    />
                  </div>
                  <div>
                    <label className="mb-1 block text-[11px] font-medium text-[var(--text-secondary)]">
                      Min Split Size (KiB)
                    </label>
                    <input
                      type="number"
                      min={64}
                      max={16384}
                      step={64}
                      value={minSplitKib}
                      onChange={(e) => setMinSplitKib(Number(e.target.value))}
                      className={inputClass}
                    />
                  </div>
                  <div>
                    <label className="mb-1 block text-[11px] font-medium text-[var(--text-secondary)]">
                      Max Retries / Segment
                    </label>
                    <input
                      type="number"
                      min={0}
                      max={30}
                      value={maxRetries}
                      onChange={(e) => setMaxRetries(Number(e.target.value))}
                      className={inputClass}
                    />
                  </div>
                  <div>
                    <label className="mb-1 block text-[11px] font-medium text-[var(--text-secondary)]">
                      Connect Timeout (s)
                    </label>
                    <input
                      type="number"
                      min={5}
                      max={120}
                      value={connectTimeout}
                      onChange={(e) => setConnectTimeout(Number(e.target.value))}
                      className={inputClass}
                    />
                  </div>
                  <div>
                    <label className="mb-1 block text-[11px] font-medium text-[var(--text-secondary)]">
                      Read Timeout (s)
                    </label>
                    <input
                      type="number"
                      min={5}
                      max={300}
                      value={readTimeout}
                      onChange={(e) => setReadTimeout(Number(e.target.value))}
                      className={inputClass}
                    />
                  </div>
                </div>

                <label className="flex cursor-pointer items-center justify-between rounded-md border border-[var(--border)] bg-[var(--bg-chrome)] p-3 text-xs text-[var(--text-secondary)]">
                  <div>
                    <div className="font-semibold text-[var(--text-primary)]">
                      Prefer Independent HTTP/1.1 Sockets for Parallel Segments
                    </div>
                    <div className="mt-0.5 text-[11px] text-[var(--text-muted)]">
                      Eliminates HTTP/2 single-connection Head-of-Line stalls that drop all parallel files to 0 B/s.
                    </div>
                  </div>
                  <input
                    type="checkbox"
                    checked={preferHttp1}
                    onChange={(e) => setPreferHttp1(e.target.checked)}
                    className="accent-[var(--accent)]"
                  />
                </label>

                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <div>
                    <label className="mb-1 block text-xs font-medium text-[var(--text-secondary)]">
                      {t.modal.globalSpeedLabel}
                    </label>
                    <input
                      type="number"
                      min={0}
                      value={speedKib}
                      onChange={(e) => setSpeedKib(e.target.value)}
                      className={inputClass}
                    />
                  </div>
                  <div>
                    <label className="mb-1 block text-xs font-medium text-[var(--text-secondary)]">
                      Custom Proxy URL (hot-reloaded immediately)
                    </label>
                    <input
                      type="text"
                      value={proxyUrl}
                      onChange={(e) => setProxyUrl(e.target.value)}
                      placeholder="socks5://127.0.0.1:1080"
                      className={`${inputClass} font-mono`}
                    />
                  </div>
                </div>

                {/* Per-Host Connection Exceptions (IDM-style) */}
                <div className="space-y-2 rounded-md border border-[var(--border)] bg-[var(--bg-chrome)] p-3.5 text-xs">
                  <div className="font-semibold text-[var(--text-primary)]">
                    Per-Host Connection Exceptions
                  </div>
                  <div className="flex gap-2">
                    <input
                      type="text"
                      value={newRuleHost}
                      onChange={(e) => setNewRuleHost(e.target.value)}
                      placeholder="e.g. fuckingfast.co"
                      className={`${inputClass} flex-1 font-mono`}
                    />
                    <input
                      type="number"
                      min={1}
                      max={32}
                      value={newRuleConns}
                      onChange={(e) => setNewRuleConns(Number(e.target.value))}
                      className={`${inputClass} w-20`}
                    />
                    <button
                      type="button"
                      onClick={handleAddHostRule}
                      className="inline-flex shrink-0 items-center gap-1 rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1 text-xs font-medium text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
                    >
                      <Plus className="h-3.5 w-3.5" />
                      Add
                    </button>
                  </div>
                  {hostLimits.length === 0 ? (
                    <div className="text-[11px] text-[var(--text-muted)]">
                      No per-host overrides configured. All hosts use the default connection count.
                    </div>
                  ) : (
                    <div className="divide-y divide-[var(--border)] rounded border border-[var(--border)] bg-[var(--bg-surface)]">
                      {hostLimits.map(([host, conns]) => (
                        <div
                          key={host}
                          className="flex items-center justify-between px-2.5 py-1.5"
                        >
                          <span className="font-mono text-[11px] text-[var(--text-primary)]">
                            {host}
                          </span>
                          <div className="flex items-center gap-2">
                            <span className="tabular-nums font-mono text-[11px] text-[var(--text-secondary)]">
                              max {conns} conns
                            </span>
                            <button
                              type="button"
                              onClick={() =>
                                setHostLimits((prev) =>
                                  prev.filter(([h]) => h !== host)
                                )
                              }
                              className="text-[var(--text-muted)] hover:text-[var(--danger)]"
                            >
                              <Trash2 className="h-3.5 w-3.5" />
                            </button>
                          </div>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              </div>
            )}

            {tab === "downloads" && (
              <div className="space-y-3 text-xs">
                <label className="flex cursor-pointer items-center justify-between rounded-md border border-[var(--border)] bg-[var(--bg-chrome)] p-3.5 text-[var(--text-secondary)]">
                  <div>
                    <div className="font-semibold text-[var(--text-primary)]">
                      Start Pre-Downloading Immediately While Intercept Dialog Is Open
                    </div>
                    <div className="mt-0.5 text-[11px] text-[var(--text-muted)]">
                      IDM-grade speed: begins transferring to your temp directory the instant a download popup opens, and supports stacking multiple popups simultaneously.
                    </div>
                  </div>
                  <input
                    type="checkbox"
                    checked={preDownloadOnDialog}
                    onChange={(e) => setPreDownloadOnDialog(e.target.checked)}
                    className="accent-[var(--accent)]"
                  />
                </label>

                <label className="flex cursor-pointer items-center justify-between rounded-md border border-[var(--border)] bg-[var(--bg-chrome)] p-3.5 text-[var(--warn)]">
                  <span className="inline-flex items-center gap-1.5 font-medium">
                    <Power className="h-3.5 w-3.5" />
                    Auto-Shutdown PC when entire queue finishes (auto-disarms on restart)
                  </span>
                  <input
                    type="checkbox"
                    checked={shutdownOnComplete}
                    onChange={(e) => setShutdownOnComplete(e.target.checked)}
                    className="accent-[var(--warn)]"
                  />
                </label>
              </div>
            )}

            {tab === "general" && (
              <div className="space-y-4 text-xs">
                <div className="space-y-2 rounded-md border border-[var(--border)] bg-[var(--bg-chrome)] p-3.5">
                  <div className="font-semibold text-[var(--text-primary)]">
                    Window &amp; Tray Behavior
                  </div>
                  <label className="flex cursor-pointer items-center justify-between text-[var(--text-secondary)]">
                    <span>Minimize to System Tray when clicking X (keep downloading)</span>
                    <input
                      type="checkbox"
                      checked={closeToTray}
                      onChange={(e) => setCloseToTray(e.target.checked)}
                      className="accent-[var(--accent)]"
                    />
                  </label>
                  <label className="flex cursor-pointer items-center justify-between text-[var(--text-secondary)]">
                    <span>Confirm before removing downloads</span>
                    <input
                      type="checkbox"
                      checked={confirmDelete}
                      onChange={(e) => setConfirmDelete(e.target.checked)}
                      className="accent-[var(--accent)]"
                    />
                  </label>
                </div>

                <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
                  <div>
                    <label className="mb-1 flex items-center gap-1.5 font-medium text-[var(--text-secondary)]">
                      <Clock className="h-3.5 w-3.5 text-[var(--text-muted)]" />
                      Queue Start (HH:MM)
                    </label>
                    <input
                      type="time"
                      value={scheduledTime}
                      onChange={(e) => setScheduledTime(e.target.value)}
                      className={inputClass}
                    />
                  </div>
                  <div>
                    <label className="mb-1 block font-medium text-[var(--text-secondary)]">
                      {t.modal.languageLabel}
                    </label>
                    <div className="grid grid-cols-2 gap-1.5">
                      {(["en", "id"] as const).map((loc) => (
                        <button
                          key={loc}
                          type="button"
                          onClick={() => onChangeLocale(loc)}
                          className={`rounded-md border px-2 py-1.5 text-xs font-medium ${
                            locale === loc
                              ? "border-[var(--accent)] bg-[var(--accent-soft)] text-[var(--accent)]"
                              : "border-[var(--border-strong)] bg-[var(--bg-surface)] text-[var(--text-secondary)]"
                          }`}
                        >
                          {loc.toUpperCase()}
                        </button>
                      ))}
                    </div>
                  </div>
                  <div>
                    <label className="mb-1 block font-medium text-[var(--text-secondary)]">
                      {t.modal.themeLabel}
                    </label>
                    <div className="grid grid-cols-2 gap-1.5">
                      <button
                        type="button"
                        onClick={() => onToggleDark(false)}
                        className={`rounded-md border px-2 py-1.5 text-xs font-medium ${
                          !darkMode
                            ? "border-[var(--accent)] bg-[var(--accent-soft)] text-[var(--accent)]"
                            : "border-[var(--border-strong)] bg-[var(--bg-surface)] text-[var(--text-secondary)]"
                        }`}
                      >
                        {t.modal.light}
                      </button>
                      <button
                        type="button"
                        onClick={() => onToggleDark(true)}
                        className={`rounded-md border px-2 py-1.5 text-xs font-medium ${
                          darkMode
                            ? "border-[var(--accent)] bg-[var(--accent-soft)] text-[var(--accent)]"
                            : "border-[var(--border-strong)] bg-[var(--bg-surface)] text-[var(--text-secondary)]"
                        }`}
                      >
                        {t.modal.dark}
                      </button>
                    </div>
                  </div>
                </div>
              </div>
            )}

            {tab === "resilience" && (
              <div className="space-y-4 text-xs">
                <div className="space-y-2 rounded-md border border-[var(--border)] bg-[var(--bg-chrome)] p-3.5">
                  <div className="font-semibold text-[var(--text-primary)]">
                    Unattended Resilience Watchdogs
                  </div>
                  <label className="flex cursor-pointer items-center justify-between text-[var(--text-secondary)]">
                    <span>Prevent Windows Sleep while downloads are active</span>
                    <input
                      type="checkbox"
                      checked={preventSleep}
                      onChange={(e) => setPreventSleep(e.target.checked)}
                      className="accent-[var(--accent)]"
                    />
                  </label>
                  <label className="flex cursor-pointer items-center justify-between text-[var(--text-secondary)]">
                    <span>Auto-resume failed downloads when internet reconnects</span>
                    <input
                      type="checkbox"
                      checked={autoRetryOnReconnect}
                      onChange={(e) => setAutoRetryOnReconnect(e.target.checked)}
                      className="accent-[var(--accent)]"
                    />
                  </label>
                  {autoRetryOnReconnect && (
                    <div className="flex items-center justify-between pl-4 text-[11px] text-[var(--text-muted)]">
                      <span>Max Auto-Reconnect Cycles per file (0–20)</span>
                      <input
                        type="number"
                        min={0}
                        max={20}
                        value={maxAutoReconnectCycles}
                        onChange={(e) =>
                          setMaxAutoReconnectCycles(Number(e.target.value))
                        }
                        className="tabular-nums w-16 rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 py-0.5 font-mono text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
                      />
                    </div>
                  )}
                </div>

                <div className="rounded-md border border-[var(--border)] bg-[var(--bg-chrome)] p-3.5">
                  <div className="mb-2 font-semibold text-[var(--text-primary)]">
                    Media Sidecars (Silent Background Execution)
                  </div>
                  <div className="flex items-center justify-between py-1">
                    <span className="text-[var(--text-secondary)]">
                      yt-dlp (1,000+ Video Sites)
                    </span>
                    {sidecars?.ytdlp_available ? (
                      <span className="inline-flex items-center gap-1 font-medium text-[var(--success)]">
                        <CheckCircle2 className="h-3.5 w-3.5" /> Ready
                      </span>
                    ) : (
                      <button
                        type="button"
                        disabled={installing}
                        onClick={() => void handleInstallYtdlp()}
                        className="inline-flex items-center gap-1 rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1 text-[11px] font-medium text-[var(--text-primary)] hover:bg-[var(--bg-subtle)] disabled:opacity-50"
                      >
                        {installing ? (
                          <Loader2 className="h-3 w-3 animate-spin" />
                        ) : (
                          <Download className="h-3 w-3" />
                        )}
                        {installing ? "Installing..." : "1-Click Install"}
                      </button>
                    )}
                  </div>
                  <div className="flex items-center justify-between border-t border-[var(--border)] py-1.5 pt-2">
                    <span className="text-[var(--text-secondary)]">
                      FFmpeg (Lossless 1080p/4K MP4 Muxing &amp; Clipping)
                    </span>
                    {sidecars?.ffmpeg_available ? (
                      <span className="inline-flex items-center gap-1 font-medium text-[var(--success)]">
                        <CheckCircle2 className="h-3.5 w-3.5" /> Ready
                      </span>
                    ) : (
                      <button
                        type="button"
                        disabled={installingFfmpeg}
                        onClick={() => void handleInstallFfmpeg()}
                        className="inline-flex items-center gap-1 rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1 text-[11px] font-medium text-[var(--text-primary)] hover:bg-[var(--bg-subtle)] disabled:opacity-50"
                      >
                        {installingFfmpeg ? (
                          <Loader2 className="h-3 w-3 animate-spin" />
                        ) : (
                          <Download className="h-3 w-3" />
                        )}
                        {installingFfmpeg ? "Installing..." : "1-Click Install"}
                      </button>
                    )}
                  </div>
                </div>
              </div>
            )}

            {saveError && (
              <div className="rounded-md border border-[var(--danger-border)] bg-[var(--danger-soft)] px-3 py-2 text-xs text-[var(--danger)]">
                {saveError}
              </div>
            )}
          </div>

          <div className="flex justify-end gap-2 border-t border-[var(--border)] bg-[var(--bg-chrome)] px-5 py-3">
            <button
              type="button"
              onClick={onClose}
              className="rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-4 py-1.5 text-xs font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
            >
              {t.actions.cancel}
            </button>
            <button
              type="submit"
              className="rounded-md bg-[var(--btn-primary-bg)] px-4 py-1.5 text-xs font-medium text-[var(--btn-primary-fg)] hover:bg-[var(--btn-primary-hover)]"
            >
              {t.actions.save}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
};
