import React, { useEffect, useState } from "react";
import { CheckCircle2, Clock, Loader2, Power, Settings, Sparkles, X } from "lucide-react";
import { api } from "../api";
import { translations, type Locale } from "../i18n";
import type { SidecarStatus } from "../types";

interface Props {
  locale: Locale;
  darkMode: boolean;
  globalSpeedLimitBps?: number | null;
  autoSort: boolean;
  autoExtractZip: boolean;
  shutdownOnComplete: boolean;
  proxyUrl: string;
  scheduledTime: string;
  onChangeLocale: (loc: Locale) => void;
  onToggleDark: (dark: boolean) => void;
  onSaveSettings: (opts: {
    limitBps: number | null;
    autoSort: boolean;
    autoExtractZip: boolean;
    shutdownOnComplete: boolean;
    proxyUrl: string | null;
    scheduledTime: string;
  }) => Promise<void>;
  onClose: () => void;
}

export const SettingsModal: React.FC<Props> = ({
  locale,
  darkMode,
  globalSpeedLimitBps,
  autoSort: initAutoSort,
  autoExtractZip: initAutoExtract,
  shutdownOnComplete: initShutdown,
  proxyUrl: initProxyUrl,
  scheduledTime: initScheduledTime,
  onChangeLocale,
  onToggleDark,
  onSaveSettings,
  onClose,
}) => {
  const t = translations[locale];
  const [speedKib, setSpeedKib] = useState(
    globalSpeedLimitBps ? String(Math.round(globalSpeedLimitBps / 1024)) : "0"
  );
  const [autoSort, setAutoSort] = useState(initAutoSort);
  const [autoExtractZip, setAutoExtractZip] = useState(initAutoExtract);
  const [shutdownOnComplete, setShutdownOnComplete] = useState(initShutdown);
  const [proxyUrl, setProxyUrl] = useState(initProxyUrl);
  const [scheduledTime, setScheduledTime] = useState(initScheduledTime);
  const [sidecars, setSidecars] = useState<SidecarStatus | null>(null);
  const [installing, setInstalling] = useState(false);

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

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    const num = Number(speedKib);
    const bps = Number.isFinite(num) && num > 0 ? Math.round(num * 1024) : null;
    await onSaveSettings({
      limitBps: bps,
      autoSort,
      autoExtractZip,
      shutdownOnComplete,
      proxyUrl: proxyUrl.trim() || null,
      scheduledTime,
    });
    onClose();
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm">
      <div className="w-full max-w-lg rounded-2xl border border-slate-800 bg-slate-900 shadow-2xl">
        <div className="flex items-center justify-between border-b border-slate-800 px-5 py-4">
          <div className="flex items-center gap-2">
            <Settings className="h-4 w-4 text-cyan-400" />
            <h2 className="text-sm font-semibold text-slate-100">
              {t.modal.settingsTitle}
            </h2>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg p-1 text-slate-400 hover:bg-slate-800"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <form onSubmit={handleSave} className="space-y-4 p-5">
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
              Custom Proxy URL (optional: `http://` or `socks5://`, applied on next launch)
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
              Media Power-Tools Status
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
              <span className="text-slate-400">FFmpeg (Lossless MP4 Muxing)</span>
              {sidecars?.ffmpeg_available ? (
                <span className="inline-flex items-center gap-1 text-emerald-400">
                  <CheckCircle2 className="h-3.5 w-3.5" /> Ready
                </span>
              ) : (
                <span className="text-[11px] text-slate-500">
                  Optional (<code>winget install Gyan.FFmpeg</code>)
                </span>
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
