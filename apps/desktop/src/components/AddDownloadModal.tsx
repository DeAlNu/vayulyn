import React, { useEffect, useState } from "react";
import {
  Download,
  Film,
  Layers,
  Loader2,
  Music,
  Search,
  ShieldCheck,
  Sparkles,
  X,
} from "lucide-react";
import { api, formatBytes } from "../api";
import type {
  AddDownloadPayload,
  ChecksumAlgorithm,
  MediaExtractInfo,
  ProbeMetadata,
  SidecarStatus,
} from "../types";
import { translations, type Locale } from "../i18n";

type ModalTab = "direct" | "media" | "batch";

interface Props {
  locale: Locale;
  defaultDir: string;
  defaultConnections: number;
  initialTab?: ModalTab;
  initialUrl?: string;
  initialFilename?: string;
  initialReferrer?: string;
  initialHeaders?: Record<string, string>;
  initialBatchText?: string;
  autoProbe?: boolean;
  onClose: () => void;
  onSubmit: (payload: AddDownloadPayload) => Promise<void>;
  onNotify: (msg: string) => void;
}

export const AddDownloadModal: React.FC<Props> = ({
  locale,
  defaultDir,
  defaultConnections,
  initialTab = "direct",
  initialUrl = "",
  initialFilename = "",
  initialReferrer = "",
  initialHeaders,
  initialBatchText = "",
  autoProbe = false,
  onClose,
  onSubmit,
  onNotify,
}) => {
  const t = translations[locale];
  const [tab, setTab] = useState<ModalTab>(initialTab);

  // Direct / HLS / DASH state
  const [url, setUrl] = useState(initialUrl);
  const [filename, setFilename] = useState(initialFilename);
  const [saveDir, setSaveDir] = useState(defaultDir);
  const [connections, setConnections] = useState(defaultConnections);
  const [speedLimitKib, setSpeedLimitKib] = useState("");
  const [referrer, setReferrer] = useState(initialReferrer);
  const [customHeadersText, setCustomHeadersText] = useState(() =>
    initialHeaders
      ? Object.entries(initialHeaders)
          .map(([k, v]) => `${k}: ${v}`)
          .join("\n")
      : ""
  );
  const [checksumAlgo, setChecksumAlgo] = useState<ChecksumAlgorithm>("sha256");
  const [checksumHex, setChecksumHex] = useState("");
  const [probe, setProbe] = useState<ProbeMetadata | null>(null);
  const [probing, setProbing] = useState(false);

  // Video / 1000+ Sites (yt-dlp) state
  const [mediaUrl, setMediaUrl] = useState(
    initialTab === "media" ? initialUrl : ""
  );
  const [sidecars, setSidecars] = useState<SidecarStatus | null>(null);
  const [installingYtdlp, setInstallingYtdlp] = useState(false);
  const [mediaInfo, setMediaInfo] = useState<MediaExtractInfo | null>(null);
  const [selectedFormat, setSelectedFormat] = useState("bestvideo+bestaudio/best");
  const [audioOnly, setAudioOnly] = useState(false);

  // Batch / LinkGrabber state
  const [batchText, setBatchText] = useState(initialBatchText);
  const [expandedUrls, setExpandedUrls] = useState<string[]>([]);
  const [startBatchNow, setStartBatchNow] = useState(true);

  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    void api.getSidecarStatus().then((status) => {
      setSidecars(status);
      if (autoProbe && initialTab === "media" && initialUrl && status.ytdlp_available) {
        setProbing(true);
        void api
          .probeMediaYtdlp(initialUrl)
          .then(setMediaInfo)
          .catch((e) => setError(String(e)))
          .finally(() => setProbing(false));
      }
    }).catch(() => {});

    if (autoProbe && initialTab === "direct" && initialUrl) {
      const lower = initialUrl.toLowerCase();
      if (!lower.includes(".m3u8") && !lower.includes(".mpd")) {
        setProbing(true);
        void api
          .probeUrl(initialUrl, initialHeaders ?? {})
          .then((meta) => {
            setProbe(meta);
            setFilename((prev) => prev.trim() || meta.filename);
          })
          .catch(() => {})
          .finally(() => setProbing(false));
      }
    }

    if (autoProbe && initialTab === "batch" && initialBatchText) {
      void api
        .expandBatchUrls(initialBatchText)
        .then(setExpandedUrls)
        .catch(() => {});
    }
  }, []);

  const parseHeadersText = (): Record<string, string> => {
    const out: Record<string, string> = {};
    for (const line of customHeadersText.split("\n")) {
      const idx = line.indexOf(":");
      if (idx > 0) {
        out[line.slice(0, idx).trim()] = line.slice(idx + 1).trim();
      }
    }
    return out;
  };

  const handleProbeDirect = async () => {
    if (!url.trim()) return;
    setError(null);
    setProbing(true);
    try {
      const meta = await api.probeUrl(url.trim(), parseHeadersText());
      setProbe(meta);
      if (!filename.trim()) setFilename(meta.filename);
    } catch (e) {
      setError(String(e));
    } finally {
      setProbing(false);
    }
  };

  const handleDirectSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!url.trim()) return;
    setError(null);
    setSubmitting(true);
    try {
      const target = url.trim();
      const lower = target.toLowerCase();
      if (lower.includes(".m3u8") || lower.includes(".mpd")) {
        const savedPath = await api.downloadStreamUrl(
          target,
          saveDir.trim() || undefined,
          filename.trim() || undefined,
          parseHeadersText()
        );
        onNotify(`Stream downloaded: ${savedPath}`);
        onClose();
        return;
      }

      const limitNum = Number(speedLimitKib);
      const payload: AddDownloadPayload = {
        url: target,
        save_dir: saveDir.trim() || undefined,
        filename: filename.trim() || undefined,
        referrer_page_url: referrer.trim() || undefined,
        headers: parseHeadersText(),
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

  const handleInstallYtdlp = async () => {
    setError(null);
    setInstallingYtdlp(true);
    try {
      const updated = await api.installYtdlpSidecar();
      setSidecars(updated);
      onNotify("yt-dlp installed cleanly into Vayulyn bin!");
    } catch (err) {
      setError(String(err));
    } finally {
      setInstallingYtdlp(false);
    }
  };

  const handleProbeMedia = async () => {
    if (!mediaUrl.trim()) return;
    setError(null);
    setProbing(true);
    try {
      const info = await api.probeMediaYtdlp(mediaUrl.trim());
      setMediaInfo(info);
    } catch (err) {
      setError(String(err));
    } finally {
      setProbing(false);
    }
  };

  const handleDownloadMedia = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!mediaUrl.trim()) return;
    setError(null);
    setSubmitting(true);
    try {
      await api.downloadMediaYtdlp(
        mediaUrl.trim(),
        mediaInfo?.title ?? null,
        audioOnly ? null : selectedFormat,
        audioOnly,
        saveDir.trim() || undefined
      );
      onNotify(
        `Started media download: ${mediaInfo?.title ?? mediaUrl.trim()}`
      );
      onClose();
    } catch (err) {
      setError(String(err));
    } finally {
      setSubmitting(false);
    }
  };

  const handleExpandBatch = async () => {
    setError(null);
    try {
      const urls = await api.expandBatchUrls(batchText);
      setExpandedUrls(urls);
      if (urls.length === 0) {
        setError("No valid http(s) URLs found in the text.");
      }
    } catch (err) {
      setError(String(err));
    }
  };

  const handleQueueBatch = async () => {
    if (expandedUrls.length === 0) return;
    setSubmitting(true);
    setError(null);
    try {
      const added = await api.addBatchDownloads(
        expandedUrls,
        saveDir.trim() || undefined,
        connections,
        startBatchNow
      );
      onNotify(`Queued ${added.length} downloads from Batch LinkGrabber!`);
      onClose();
    } catch (err) {
      setError(String(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm">
      <div className="flex max-h-[90vh] w-full max-w-2xl flex-col overflow-hidden rounded-2xl border border-slate-800 bg-slate-900 shadow-2xl">
        {/* Header + Tabs */}
        <div className="border-b border-slate-800 px-5 pt-4 pb-3">
          <div className="flex items-center justify-between">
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

          <div className="mt-3 grid grid-cols-3 gap-1.5 rounded-xl bg-slate-950 p-1">
            <button
              type="button"
              onClick={() => {
                setTab("direct");
                setError(null);
              }}
              className={`inline-flex items-center justify-center gap-1.5 rounded-lg py-1.5 text-xs font-medium transition ${
                tab === "direct"
                  ? "bg-cyan-500/20 text-cyan-300"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              <Download className="h-3.5 w-3.5" />
              Direct / HLS / DASH
            </button>
            <button
              type="button"
              onClick={() => {
                setTab("media");
                setError(null);
              }}
              className={`inline-flex items-center justify-center gap-1.5 rounded-lg py-1.5 text-xs font-medium transition ${
                tab === "media"
                  ? "bg-cyan-500/20 text-cyan-300"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              <Film className="h-3.5 w-3.5" />
              Video (1,000+ Sites)
            </button>
            <button
              type="button"
              onClick={() => {
                setTab("batch");
                setError(null);
              }}
              className={`inline-flex items-center justify-center gap-1.5 rounded-lg py-1.5 text-xs font-medium transition ${
                tab === "batch"
                  ? "bg-cyan-500/20 text-cyan-300"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              <Layers className="h-3.5 w-3.5" />
              Batch / LinkGrabber
            </button>
          </div>
        </div>

        <div className="overflow-y-auto p-5">
          {tab === "direct" && (
            <form onSubmit={handleDirectSubmit} className="space-y-3.5">
              <div>
                <label className="mb-1.5 block text-xs font-medium text-slate-300">
                  {t.modal.urlLabel} (HTTP/HTTPS, `.m3u8` HLS AES-128, `.mpd` DASH)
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
                    onClick={handleProbeDirect}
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
                <div className="flex flex-wrap items-center gap-2 rounded-xl border border-cyan-500/30 bg-cyan-950/30 px-3.5 py-2 text-xs text-cyan-100">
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
                    <span className="truncate text-slate-300">
                      • {probe.content_type}
                    </span>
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

              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <div>
                  <label className="mb-1 block text-xs font-medium text-slate-300">
                    {t.modal.referrerLabel}
                  </label>
                  <input
                    type="url"
                    value={referrer}
                    onChange={(e) => setReferrer(e.target.value)}
                    placeholder="https://example.com/page"
                    className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3 py-2 text-xs text-slate-100 outline-none focus:border-cyan-500"
                  />
                </div>
                <div>
                  <label className="mb-1 block text-xs font-medium text-slate-300">
                    Custom Headers (optional, `Key: Value` per line)
                  </label>
                  <textarea
                    rows={2}
                    value={customHeadersText}
                    onChange={(e) => setCustomHeadersText(e.target.value)}
                    placeholder="Cookie: session=abc&#10;Referer: https://example.com"
                    className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3 py-1.5 font-mono text-[11px] text-slate-100 outline-none focus:border-cyan-500"
                  />
                </div>
              </div>

              {error && <ErrorBox msg={error} />}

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
          )}

          {tab === "media" && (
            <form onSubmit={handleDownloadMedia} className="space-y-4">
              {sidecars && !sidecars.ytdlp_available && (
                <div className="flex items-center justify-between gap-3 rounded-xl border border-amber-500/30 bg-amber-950/30 p-3 text-xs text-amber-200">
                  <div>
                    <div className="font-semibold">
                      Enable 1,000+ Video Sites (YouTube, TikTok, IG, X, Vimeo)
                    </div>
                    <div className="mt-0.5 text-[11px] text-amber-300/80">
                      Vayulyn can download official <code>yt-dlp.exe</code> into
                      its private bin folder in 1 click.
                    </div>
                  </div>
                  <button
                    type="button"
                    disabled={installingYtdlp}
                    onClick={handleInstallYtdlp}
                    className="inline-flex shrink-0 items-center gap-1.5 rounded-xl bg-amber-400 px-3 py-2 text-xs font-semibold text-slate-950 hover:bg-amber-300 disabled:opacity-50"
                  >
                    {installingYtdlp ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Sparkles className="h-3.5 w-3.5" />
                    )}
                    {installingYtdlp ? "Installing..." : "Auto-Install yt-dlp"}
                  </button>
                </div>
              )}

              <div>
                <label className="mb-1.5 block text-xs font-medium text-slate-300">
                  Video / Audio Page URL (YouTube, TikTok, Instagram, Twitch, 1,000+ sites)
                </label>
                <div className="flex gap-2">
                  <input
                    type="url"
                    required
                    value={mediaUrl}
                    onChange={(e) => setMediaUrl(e.target.value)}
                    placeholder="https://www.youtube.com/watch?v=..."
                    className="flex-1 rounded-xl border border-slate-700 bg-slate-950 px-3.5 py-2 text-sm text-slate-100 outline-none focus:border-cyan-500"
                  />
                  <button
                    type="button"
                    disabled={probing || !mediaUrl.trim() || !sidecars?.ytdlp_available}
                    onClick={handleProbeMedia}
                    className="inline-flex items-center gap-1.5 rounded-xl border border-slate-700 bg-slate-800 px-3.5 py-2 text-xs font-medium text-slate-200 hover:bg-slate-700 disabled:opacity-50"
                  >
                    {probing ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Search className="h-3.5 w-3.5" />
                    )}
                    Fetch Qualities
                  </button>
                </div>
              </div>

              {mediaInfo && (
                <div className="space-y-3 rounded-xl border border-slate-800 bg-slate-950 p-3.5">
                  <div>
                    <div className="text-sm font-semibold text-slate-100">
                      {mediaInfo.title}
                    </div>
                    <div className="mt-0.5 text-xs text-slate-400">
                      {mediaInfo.uploader ?? "Unknown channel"}
                      {mediaInfo.duration_secs
                        ? ` • ${Math.floor(mediaInfo.duration_secs / 60)}m ${mediaInfo.duration_secs % 60}s`
                        : ""}
                    </div>
                  </div>

                  <div className="flex items-center gap-3">
                    <label className="inline-flex items-center gap-1.5 text-xs text-slate-300">
                      <input
                        type="checkbox"
                        checked={audioOnly}
                        onChange={(e) => setAudioOnly(e.target.checked)}
                        className="accent-cyan-400"
                      />
                      <Music className="h-3.5 w-3.5 text-cyan-400" />
                      Extract Audio Only (MP3)
                    </label>
                  </div>

                  {!audioOnly && (
                    <div>
                      <label className="mb-1 block text-xs font-medium text-slate-400">
                        Quality / Format
                      </label>
                      <select
                        value={selectedFormat}
                        onChange={(e) => setSelectedFormat(e.target.value)}
                        className="w-full rounded-xl border border-slate-700 bg-slate-900 px-3 py-2 text-xs text-slate-100 outline-none focus:border-cyan-500"
                      >
                        <option value="bestvideo+bestaudio/best">
                          Best Available Video + Audio (Auto)
                        </option>
                        <option value="best[height<=1080]">
                          Up to 1080p Full HD
                        </option>
                        <option value="best[height<=720]">Up to 720p HD</option>
                        {mediaInfo.formats.slice(0, 20).map((f) => (
                          <option key={f.format_id} value={f.format_id}>
                            [{f.format_id}] {f.resolution} ({f.ext}) {f.note}{" "}
                            {f.filesize ? `— ${formatBytes(f.filesize)}` : ""}
                          </option>
                        ))}
                      </select>
                    </div>
                  )}
                </div>
              )}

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

              {error && <ErrorBox msg={error} />}

              <div className="flex justify-end gap-2 pt-2">
                <button
                  type="button"
                  onClick={onClose}
                  className="rounded-xl border border-slate-700 px-4 py-2 text-xs text-slate-300 hover:bg-slate-800"
                >
                  {t.actions.cancel}
                </button>
                <button
                  type="submit"
                  disabled={
                    submitting || !mediaUrl.trim() || !sidecars?.ytdlp_available
                  }
                  className="inline-flex items-center gap-1.5 rounded-xl bg-gradient-to-r from-cyan-500 to-sky-500 px-4 py-2 text-xs font-semibold text-slate-950 hover:brightness-110 disabled:opacity-50"
                >
                  {submitting && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                  {submitting ? "Downloading Media..." : "Download Video / Audio"}
                </button>
              </div>
            </form>
          )}

          {tab === "batch" && (
            <div className="space-y-3.5">
              <div>
                <label className="mb-1 block text-xs font-medium text-slate-300">
                  Paste URLs, clipboard text, or IDM batch patterns (e.g.{" "}
                  <code>https://site.com/part_[01..10].zip</code>)
                </label>
                <textarea
                  rows={5}
                  value={batchText}
                  onChange={(e) => setBatchText(e.target.value)}
                  placeholder="https://cdn.example.com/archive_[01..05].zip&#10;https://cdn.example.com/readme.pdf"
                  className="w-full rounded-xl border border-slate-700 bg-slate-950 p-3 font-mono text-xs text-slate-100 outline-none focus:border-cyan-500"
                />
              </div>

              <div className="flex items-center justify-between gap-2">
                <label className="inline-flex items-center gap-2 text-xs text-slate-300">
                  <input
                    type="checkbox"
                    checked={startBatchNow}
                    onChange={(e) => setStartBatchNow(e.target.checked)}
                    className="accent-cyan-400"
                  />
                  Start downloading immediately (uncheck to wait for Scheduler)
                </label>
                <button
                  type="button"
                  onClick={handleExpandBatch}
                  disabled={!batchText.trim()}
                  className="rounded-xl border border-cyan-500/40 bg-cyan-500/15 px-3.5 py-1.5 text-xs font-semibold text-cyan-300 hover:bg-cyan-500/25 disabled:opacity-50"
                >
                  Parse & Expand Links
                </button>
              </div>

              {expandedUrls.length > 0 && (
                <div className="max-h-40 space-y-1 overflow-y-auto rounded-xl border border-slate-800 bg-slate-950 p-2.5 font-mono text-[11px] text-slate-300">
                  <div className="mb-1 font-sans text-xs font-semibold text-emerald-400">
                    Found {expandedUrls.length} URL(s):
                  </div>
                  {expandedUrls.map((u) => (
                    <div key={u} className="truncate">
                      • {u}
                    </div>
                  ))}
                </div>
              )}

              {error && <ErrorBox msg={error} />}

              <div className="flex justify-end gap-2 pt-2">
                <button
                  type="button"
                  onClick={onClose}
                  className="rounded-xl border border-slate-700 px-4 py-2 text-xs text-slate-300 hover:bg-slate-800"
                >
                  {t.actions.cancel}
                </button>
                <button
                  type="button"
                  onClick={handleQueueBatch}
                  disabled={submitting || expandedUrls.length === 0}
                  className="inline-flex items-center gap-1.5 rounded-xl bg-gradient-to-r from-cyan-500 to-sky-500 px-4 py-2 text-xs font-semibold text-slate-950 hover:brightness-110 disabled:opacity-50"
                >
                  {submitting && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                  Queue {expandedUrls.length} Download(s)
                </button>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
};

const ErrorBox: React.FC<{ msg: string }> = ({ msg }) => (
  <div className="rounded-xl border border-rose-500/40 bg-rose-950/50 px-3 py-2 text-xs text-rose-200">
    {msg}
  </div>
);
