import React, { useState } from "react";
import { Download, Loader2, Search, ShieldCheck, X } from "lucide-react";
import { api, formatBytes } from "../api";
import type {
  AddDownloadPayload,
  ChecksumAlgorithm,
  ProbeMetadata,
} from "../types";
import { translations, type Locale } from "../i18n";

interface Props {
  locale: Locale;
  defaultDir: string;
  defaultConnections: number;
  onClose: () => void;
  onSubmit: (payload: AddDownloadPayload) => Promise<void>;
}

export const AddDownloadModal: React.FC<Props> = ({
  locale,
  defaultDir,
  defaultConnections,
  onClose,
  onSubmit,
}) => {
  const t = translations[locale];
  const [url, setUrl] = useState("");
  const [filename, setFilename] = useState("");
  const [saveDir, setSaveDir] = useState(defaultDir);
  const [connections, setConnections] = useState(defaultConnections);
  const [speedLimitKib, setSpeedLimitKib] = useState("");
  const [referrer, setReferrer] = useState("");
  const [checksumAlgo, setChecksumAlgo] = useState<ChecksumAlgorithm>("sha256");
  const [checksumHex, setChecksumHex] = useState("");
  const [probe, setProbe] = useState<ProbeMetadata | null>(null);
  const [probing, setProbing] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const handleProbe = async () => {
    if (!url.trim()) return;
    setError(null);
    setProbing(true);
    try {
      const meta = await api.probeUrl(url.trim());
      setProbe(meta);
      if (!filename.trim()) {
        setFilename(meta.filename);
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setProbing(false);
    }
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!url.trim()) return;
    setError(null);
    setSubmitting(true);
    try {
      const limitNum = Number(speedLimitKib);
      const payload: AddDownloadPayload = {
        url: url.trim(),
        save_dir: saveDir.trim() || undefined,
        filename: filename.trim() || undefined,
        referrer_page_url: referrer.trim() || undefined,
        headers: {},
        max_connections: connections,
        speed_limit_bps:
          Number.isFinite(limitNum) && limitNum > 0
            ? Math.round(limitNum * 1024)
            : undefined,
        expected_checksum: checksumHex.trim()
          ? { algorithm: checksumAlgo, hex_digest: checksumHex.trim() }
          : undefined,
      };
      await onSubmit(payload);
      onClose();
    } catch (err) {
      setError(String(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm">
      <div className="w-full max-w-xl overflow-hidden rounded-2xl border border-slate-800 bg-slate-900 shadow-2xl">
        <div className="flex items-center justify-between border-b border-slate-800 px-5 py-4">
          <div className="flex items-center gap-2.5">
            <div className="flex h-8 w-8 items-center justify-center rounded-lg bg-cyan-500/15 text-cyan-400">
              <Download className="h-4 w-4" />
            </div>
            <h2 className="text-base font-semibold text-slate-100">
              {t.modal.addTitle}
            </h2>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg p-1.5 text-slate-400 hover:bg-slate-800 hover:text-slate-200"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <form onSubmit={handleSubmit} className="space-y-4 p-5">
          <div>
            <label className="mb-1.5 block text-xs font-medium text-slate-300">
              {t.modal.urlLabel}
            </label>
            <div className="flex gap-2">
              <input
                type="url"
                required
                autoFocus
                value={url}
                onChange={(e) => setUrl(e.target.value)}
                placeholder={t.modal.urlPlaceholder}
                className="flex-1 rounded-xl border border-slate-700 bg-slate-950 px-3.5 py-2 text-sm text-slate-100 outline-none focus:border-cyan-500"
              />
              <button
                type="button"
                disabled={probing || !url.trim()}
                onClick={handleProbe}
                className="inline-flex items-center gap-1.5 rounded-xl border border-slate-700 bg-slate-800 px-3.5 py-2 text-xs font-medium text-slate-200 hover:bg-slate-700 disabled:opacity-50"
              >
                {probing ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <Search className="h-3.5 w-3.5" />
                )}
                {probing ? t.actions.probing : t.actions.probeUrl}
              </button>
            </div>
          </div>

          {probe && (
            <div className="flex flex-wrap items-center gap-2 rounded-xl border border-cyan-500/30 bg-cyan-950/30 px-3.5 py-2.5 text-xs text-cyan-100">
              <span className="font-semibold">
                {formatBytes(probe.content_length)}
              </span>
              <span className="text-slate-500">•</span>
              <span
                className={`rounded-full px-2 py-0.5 text-[11px] font-medium ${
                  probe.supports_range
                    ? "bg-emerald-500/20 text-emerald-300"
                    : "bg-amber-500/20 text-amber-300"
                }`}
              >
                {probe.supports_range
                  ? t.inspector.multiSegment
                  : t.inspector.singleStream}
              </span>
              {probe.content_type && (
                <>
                  <span className="text-slate-500">•</span>
                  <span className="truncate text-slate-300">
                    {probe.content_type}
                  </span>
                </>
              )}
            </div>
          )}

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div>
              <label className="mb-1 block text-xs font-medium text-slate-300">
                {t.modal.filenameLabel}
              </label>
              <input
                type="text"
                value={filename}
                onChange={(e) => setFilename(e.target.value)}
                placeholder="auto"
                className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-cyan-500"
              />
            </div>
            <div>
              <label className="mb-1 block text-xs font-medium text-slate-300">
                {t.modal.saveDirLabel}
              </label>
              <input
                type="text"
                value={saveDir}
                onChange={(e) => setSaveDir(e.target.value)}
                className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-cyan-500"
              />
            </div>
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div>
              <label className="mb-1 block text-xs font-medium text-slate-300">
                {t.modal.connectionsLabel}:{" "}
                <span className="font-mono text-cyan-400">{connections}</span>
              </label>
              <input
                type="range"
                min={1}
                max={16}
                value={connections}
                onChange={(e) => setConnections(Number(e.target.value))}
                className="mt-1.5 w-full accent-cyan-400"
              />
            </div>
            <div>
              <label className="mb-1 block text-xs font-medium text-slate-300">
                {t.modal.speedLimitLabel}
              </label>
              <input
                type="number"
                min={0}
                value={speedLimitKib}
                onChange={(e) => setSpeedLimitKib(e.target.value)}
                placeholder="0 = unlimited"
                className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-cyan-500"
              />
            </div>
          </div>

          <div>
            <label className="mb-1 flex items-center gap-1.5 text-xs font-medium text-slate-300">
              <ShieldCheck className="h-3.5 w-3.5 text-emerald-400" />
              {t.modal.checksumLabel}
            </label>
            <div className="flex gap-2">
              <select
                value={checksumAlgo}
                onChange={(e) =>
                  setChecksumAlgo(e.target.value as ChecksumAlgorithm)
                }
                className="rounded-xl border border-slate-700 bg-slate-950 px-2.5 py-2 text-xs text-slate-200 outline-none focus:border-cyan-500"
              >
                <option value="sha256">SHA-256</option>
                <option value="blake3">BLAKE3</option>
              </select>
              <input
                type="text"
                value={checksumHex}
                onChange={(e) => setChecksumHex(e.target.value)}
                placeholder={t.modal.checksumPlaceholder}
                className="flex-1 rounded-xl border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-xs text-slate-100 outline-none focus:border-cyan-500"
              />
            </div>
          </div>

          <div>
            <label className="mb-1 block text-xs font-medium text-slate-300">
              {t.modal.referrerLabel}
            </label>
            <input
              type="url"
              value={referrer}
              onChange={(e) => setReferrer(e.target.value)}
              placeholder="https://example.com/downloads-page"
              className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3 py-2 text-xs text-slate-100 outline-none focus:border-cyan-500"
            />
          </div>

          {error && (
            <div className="rounded-xl border border-rose-500/40 bg-rose-950/50 px-3 py-2 text-xs text-rose-200">
              {error}
            </div>
          )}

          <div className="flex justify-end gap-2 pt-2">
            <button
              type="button"
              onClick={onClose}
              className="rounded-xl border border-slate-700 px-4 py-2 text-xs font-medium text-slate-300 hover:bg-slate-800"
            >
              {t.actions.cancel}
            </button>
            <button
              type="submit"
              disabled={submitting || !url.trim()}
              className="inline-flex items-center gap-1.5 rounded-xl bg-gradient-to-r from-cyan-500 to-sky-500 px-4 py-2 text-xs font-semibold text-slate-950 shadow-lg shadow-cyan-500/20 hover:brightness-110 disabled:opacity-50"
            >
              {submitting && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              {t.actions.startDownload}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
};
