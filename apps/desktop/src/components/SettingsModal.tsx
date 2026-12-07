import React, { useEffect, useState } from "react";
import {
  CheckCircle2,
  Clock,
  Loader2,
  Power,
  RotateCcw,
  Settings,
  Sliders,
  Sparkles,
  X,
} from "lucide-react";
import { api } from "../api";
import { translations, type Locale } from "../i18n";
import type { EngineInfo, EngineSettingsPayload, SidecarStatus } from "../types";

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
  const [scheduledTime, setScheduledTime] = useState(initScheduledTime);
  const [sidecars, setSidecars] = useState<SidecarStatus | null>(null);
  const [installing, setInstalling] = useState(false);
  const [installingFfmpeg, setInstallingFfmpeg] = useState(false);
  const [resetting, setResetting] = useState(false);

  useEffect(() => {
    void api.getSidecarStatus().then(setSidecars).catch(() => {});
  }, []);

  const handleInstallYtdlp = async () => {
    setInstalling(true);
    try {
      const updated = await api.installYtdlpSidecar();
      setSidecars(updated);
    } finally {
      setInstalling(false);
    }
  };

  const handleInstallFfmpeg = async () => {
    setInstallingFfmpeg(true);
    try {
      const updated = await api.installFfmpegSidecar();
      setSidecars(updated);
    } finally {
      setInstallingFfmpeg(false);
    }
  };

  const handleReset = async () => {
    setResetting(true);
    try {
      const optimal = await onResetOptimal();
      setSpeedKib("0");
      setMaxConcurrent(optimal.max_concurrent_downloads);
      setDefaultConns(optimal.default_max_connections);
      setMinSplitKib(optimal.min_split_kib);
      setMaxRetries(optimal.max_retries_per_segment);
      setConnectTimeout(optimal.connect_timeout_secs);
      setReadTimeout(optimal.read_timeout_secs);
      setAutoSort(optimal.auto_sort);
      setAutoExtractZip(optimal.auto_extract_zip);
      setShutdownOnComplete(optimal.shutdown_on_complete);
      setProxyUrl(optimal.proxy_url ?? "");
      setScheduledTime("");
    } finally {
      setResetting(false);
    }
  };

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    const num = Number(speedKib);
    const bps = Number.isFinite(num) && num > 0 ? Math.round(num * 1024) : null;
    await onSaveSettings(
      {
        global_speed_limit_bps: bps,
        max_concurrent_downloads: Math.max(1, Math.min(16, Number(maxConcurrent) || 3)),
        default_max_connections: Math.max(1, Math.min(32, Number(defaultConns) || 8)),
        min_split_kib: Math.max(64, Math.min(16384, Number(minSplitKib) || 512)),
        max_retries_per_segment: Math.max(0, Math.min(30, Number(maxRetries) || 6)),
        connect_timeout_secs: Math.max(5, Math.min(120, Number(connectTimeout) || 20)),
        read_timeout_secs: Math.max(5, Math.min(300, Number(readTimeout) || 30)),
        auto_sort: autoSort,
        auto_extract_zip: autoExtractZip,
        shutdown_on_complete: shutdownOnComplete,
        proxy_url: proxyUrl.trim() || null,
      },
      scheduledTime
    );
    onClose();
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm">
      <div className="flex max-h-[90vh] w-full max-w-2xl flex-col overflow-hidden rounded-2xl border border-slate-800 bg-slate-900 shadow-2xl">
        <div className="flex items-center justify-between border-b border-slate-800 px-5 py-4">
          <div className="flex items-center gap-2">
            <Settings className="h-4 w-4 text-cyan-400" />
            <h2 className="text-sm font-semibold text-slate-100">
              {t.modal.settingsTitle}
            </h2>
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={resetting}
              onClick={() => void handleReset()}
              className="inline-flex items-center gap-1 rounded-lg border border-cyan-500/30 bg-cyan-500/10 px-2.5 py-1 text-[11px] font-medium text-cyan-300 hover:bg-cyan-500/20 disabled:opacity-50"
              title="Restore Vayulyn benchmarked optimal defaults"
            >
              <RotateCcw className="h-3 w-3" />
              {resetting ? "Resetting..." : "Optimal Defaults"}
            </button>
            <button
              type="button"
              onClick={onClose}
              className="rounded-lg p-1 text-slate-400 hover:bg-slate-800"
            >
              <X className="h-4 w-4" />
            </button>
          </div>
        </div>

        <form onSubmit={handleSave} className="space-y-4 overflow-y-auto p-5">
          {/* Core Engine Tuning */}
          <div className="space-y-3 rounded-xl border border-slate-800 bg-slate-950/70 p-3.5">
            <div className="flex items-center justify-between">
              <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-cyan-300">
                <Sliders className="h-3.5 w-3.5" />
                Engine Performance &amp; Reliability Tuning
              </span>
              <span className="text-[10px] text-slate-500">
                Default optimal: 3 queue · 8 conns · 512 KiB split · 6 retries
              </span>
            </div>

            <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
              <div>
                <label className="mb-1 block text-[11px] font-medium text-slate-300">
                  Max Concurrent Files
                </label>
                <input
                  type="number"
                  min={1}
                  max={16}
                  value={maxConcurrent}
                  onChange={(e) => setMaxConcurrent(Number(e.target.value))}
                  className="w-full rounded-xl border border-slate-700 bg-slate-900 px-3 py-1.5 text-xs text-slate-100 outline-none focus:border-cyan-500"
                />
              </div>

              <div>
                <label className="mb-1 block text-[11px] font-medium text-slate-300">
                  Default Connections / File
                </label>
                <input
                  type="number"
                  min={1}
                  max={32}
                  value={defaultConns}
                  onChange={(e) => setDefaultConns(Number(e.target.value))}
                  className="w-full rounded-xl border border-slate-700 bg-slate-900 px-3 py-1.5 text-xs text-slate-100 outline-none focus:border-cyan-500"
                />
              </div>

              <div>
                <label className="mb-1 block text-[11px] font-medium text-slate-300">
                  Min Split Size (KiB)
                </label>
                <input
                  type="number"
                  min={64}
                  max={16384}
                  step={64}
                  value={minSplitKib}
                  onChange={(e) => setMinSplitKib(Number(e.target.value))}
                  className="w-full rounded-xl border border-slate-700 bg-slate-900 px-3 py-1.5 text-xs text-slate-100 outline-none focus:border-cyan-500"
                />
              </div>

              <div>
                <label className="mb-1 block text-[11px] font-medium text-slate-300">
                  Max Retries / Segment
                </label>
                <input
                  type="number"
                  min={0}
                  max={30}
                  value={maxRetries}
                  onChange={(e) => setMaxRetries(Number(e.target.value))}
                  className="w-full rounded-xl border border-slate-700 bg-slate-900 px-3 py-1.5 text-xs text-slate-100 outline-none focus:border-cyan-500"
                />
              </div>

              <div>
                <label className="mb-1 block text-[11px] font-medium text-slate-300">
                  Connect Timeout (sec)
                </label>
                <input
                  type="number"
                  min={5}
                  max={120}
                  value={connectTimeout}
                  onChange={(e) => setConnectTimeout(Number(e.target.value))}
                  className="w-full rounded-xl border border-slate-700 bg-slate-900 px-3 py-1.5 text-xs text-slate-100 outline-none focus:border-cyan-500"
                />
              </div>

              <div>
                <label className="mb-1 block text-[11px] font-medium text-slate-300">
                  Read Timeout (sec)
                </label>
                <input
                  type="number"
                  min={5}
                  max={300}
                  value={readTimeout}
                  onChange={(e) => setReadTimeout(Number(e.target.value))}
                  className="w-full rounded-xl border border-slate-700 bg-slate-900 px-3 py-1.5 text-xs text-slate-100 outline-none focus:border-cyan-500"
                />
              </div>
            </div>
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div>
              <label className="mb-1 block text-xs font-medium text-slate-300">
                {t.modal.globalSpeedLabel}
              </label>
              <input
                type="number"
                min={0}
                value={speedKib}
                onChange={(e) => setSpeedKib(e.target.value)}
                className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-cyan-500"
              />
            </div>

            <div>
              <label className="mb-1 flex items-center gap-1.5 text-xs font-medium text-slate-300">
                <Clock className="h-3.5 w-3.5 text-cyan-400" />
                Queue Scheduler (Start at HH:MM)
              </label>
              <input
                type="time"
                value={scheduledTime}
                onChange={(e) => setScheduledTime(e.target.value)}
                className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-cyan-500"
              />
            </div>
          </div>

          <div>
            <label className="mb-1 block text-xs font-medium text-slate-300">
              Custom Proxy URL (optional: <code>http://</code> or <code>socks5://</code>, applied on restart)
            </label>
            <input
              type="text"
              value={proxyUrl}
              onChange={(e) => setProxyUrl(e.target.value)}
              placeholder="socks5://127.0.0.1:1080"
              className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-xs text-slate-100 outline-none focus:border-cyan-500"
            />
          </div>

          <div className="space-y-2 rounded-xl border border-slate-800 bg-slate-950/70 p-3 text-xs">
            <div className="font-semibold text-slate-300">
              Post-Download Automation (Beyond IDM)
            </div>
            <label className="flex items-center justify-between text-slate-300">
              <span>Auto-Sort completed files into Category folders</span>
              <input
                type="checkbox"
                checked={autoSort}
                onChange={(e) => setAutoSort(e.target.checked)}
                className="accent-cyan-400"
              />
            </label>
            <label className="flex items-center justify-between text-slate-300">
              <span>Auto-Extract completed .zip archives (Zip-Slip safe)</span>
              <input
                type="checkbox"
                checked={autoExtractZip}
                onChange={(e) => setAutoExtractZip(e.target.checked)}
                className="accent-cyan-400"
              />
            </label>
            <label className="flex items-center justify-between text-amber-300">
              <span className="inline-flex items-center gap-1.5">
                <Power className="h-3.5 w-3.5" />
                Auto-Shutdown PC when entire queue finishes
              </span>
              <input
                type="checkbox"
                checked={shutdownOnComplete}
                onChange={(e) => setShutdownOnComplete(e.target.checked)}
                className="accent-amber-400"
              />
            </label>
          </div>

          <div className="rounded-xl border border-slate-800 bg-slate-950/70 p-3 text-xs">
            <div className="mb-2 font-semibold text-slate-300">
              Media Power-Tools Status (Silent Background Execution — Zero CMD Popup)
            </div>
            <div className="flex items-center justify-between py-1">
              <span className="text-slate-400">yt-dlp (1,000+ Video Sites)</span>
              {sidecars?.ytdlp_available ? (
                <span className="inline-flex items-center gap-1 text-emerald-400">
                  <CheckCircle2 className="h-3.5 w-3.5" /> Ready
                </span>
              ) : (
                <button
                  type="button"
                  disabled={installing}
                  onClick={handleInstallYtdlp}
                  className="inline-flex items-center gap-1 rounded-lg bg-cyan-500/20 px-2.5 py-1 font-medium text-cyan-300 hover:bg-cyan-500/30"
                >
                  {installing ? (
                    <Loader2 className="h-3 w-3 animate-spin" />
                  ) : (
                    <Sparkles className="h-3 w-3" />
                  )}
                  {installing ? "Installing..." : "1-Click Install"}
                </button>
              )}
            </div>
            <div className="flex items-center justify-between py-1">
              <span className="text-slate-400">FFmpeg (Lossless MP4 Muxing &amp; Clipping)</span>
              {sidecars?.ffmpeg_available ? (
                <span className="inline-flex items-center gap-1 text-emerald-400">
                  <CheckCircle2 className="h-3.5 w-3.5" /> Ready
                </span>
              ) : (
                <button
                  type="button"
                  disabled={installingFfmpeg}
                  onClick={() => void handleInstallFfmpeg()}
                  className="inline-flex items-center gap-1 rounded-lg bg-cyan-500/20 px-2.5 py-1 font-medium text-cyan-300 hover:bg-cyan-500/30 disabled:opacity-50"
                >
                  {installingFfmpeg ? (
                    <Loader2 className="h-3 w-3 animate-spin" />
                  ) : (
                    <Sparkles className="h-3 w-3" />
                  )}
                  {installingFfmpeg ? "Installing FFmpeg..." : "1-Click Install"}
                </button>
              )}
            </div>
          </div>

          <div className="grid grid-cols-2 gap-3">
            <div>
              <label className="mb-1.5 block text-xs font-medium text-slate-300">
                {t.modal.languageLabel}
              </label>
              <div className="grid grid-cols-2 gap-1.5">
                <button
                  type="button"
                  onClick={() => onChangeLocale("en")}
                  className={`rounded-xl border px-2 py-1.5 text-xs font-medium ${
                    locale === "en"
                      ? "border-cyan-500 bg-cyan-500/15 text-cyan-300"
                      : "border-slate-700 bg-slate-950 text-slate-400"
                  }`}
                >
                  EN
                </button>
                <button
                  type="button"
                  onClick={() => onChangeLocale("id")}
                  className={`rounded-xl border px-2 py-1.5 text-xs font-medium ${
                    locale === "id"
                      ? "border-cyan-500 bg-cyan-500/15 text-cyan-300"
                      : "border-slate-700 bg-slate-950 text-slate-400"
                  }`}
                >
                  ID
                </button>
              </div>
            </div>

            <div>
              <label className="mb-1.5 block text-xs font-medium text-slate-300">
                {t.modal.themeLabel}
              </label>
              <div className="grid grid-cols-2 gap-1.5">
                <button
                  type="button"
                  onClick={() => onToggleDark(true)}
                  className={`rounded-xl border px-2 py-1.5 text-xs font-medium ${
                    darkMode
                      ? "border-cyan-500 bg-cyan-500/15 text-cyan-300"
                      : "border-slate-700 bg-slate-950 text-slate-400"
                  }`}
                >
                  {t.modal.dark}
                </button>
                <button
                  type="button"
                  onClick={() => onToggleDark(false)}
                  className={`rounded-xl border px-2 py-1.5 text-xs font-medium ${
                    !darkMode
                      ? "border-cyan-500 bg-cyan-500/15 text-cyan-300"
                      : "border-slate-700 bg-slate-950 text-slate-400"
                  }`}
                >
                  {t.modal.light}
                </button>
              </div>
            </div>
          </div>

          <div className="flex justify-end gap-2 pt-1">
            <button
              type="button"
              onClick={onClose}
              className="rounded-xl border border-slate-700 px-4 py-2 text-xs text-slate-300 hover:bg-slate-800"
            >
              {t.actions.cancel}
            </button>
            <button
              type="submit"
              className="rounded-xl bg-cyan-500 px-4 py-2 text-xs font-semibold text-slate-950 hover:bg-cyan-400"
            >
              {t.actions.save}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
};
