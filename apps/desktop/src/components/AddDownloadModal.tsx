import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  CheckCircle2,
  Download,
  Film,
  Layers,
  ListChecks,
  Loader2,
  Music,
  Scissors,
  Search,
  ShieldCheck,
  Sparkles,
  X,
  XCircle,
  Zap,
} from "lucide-react";
import { api, formatBytes, formatDuration } from "../api";
import type {
  AddDownloadPayload,
  ChecksumAlgorithm,
  FileCategory,
  GrabbedLink,
  MediaExtractInfo,
  ProbeMetadata,
  SidecarStatus,
  VerifiedLink,
} from "../types";
import { translations, type Locale } from "../i18n";

type ModalTab = "direct" | "media" | "batch";
type BatchFilter = "downloadable" | "all" | FileCategory;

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

  // Video / 1000+ Sites (yt-dlp) state — with Partial Clip & Selective Playlist
  const [mediaUrl, setMediaUrl] = useState(
    initialTab === "media" ? initialUrl : ""
  );
  const [sidecars, setSidecars] = useState<SidecarStatus | null>(null);
  const [installingYtdlp, setInstallingYtdlp] = useState(false);
  const [installingFfmpeg, setInstallingFfmpeg] = useState(false);
  const [mediaInfo, setMediaInfo] = useState<MediaExtractInfo | null>(null);
  const [selectedFormat, setSelectedFormat] = useState("bestvideo+bestaudio/best");
  const [audioOnly, setAudioOnly] = useState(false);
  const [clipStart, setClipStart] = useState("");
  const [clipEnd, setClipEnd] = useState("");
  const [selectedPlaylistUrls, setSelectedPlaylistUrls] = useState<Set<string>>(
    new Set()
  );

  // JDownloader-Pro Batch / HTML LinkGrabber state
  const [batchText, setBatchText] = useState(initialBatchText);
  const [grabbedLinks, setGrabbedLinks] = useState<GrabbedLink[]>([]);
  const [verifiedMap, setVerifiedMap] = useState<Record<string, VerifiedLink>>({});
  const [selectedBatchUrls, setSelectedBatchUrls] = useState<Set<string>>(
    new Set()
  );
  const [batchFilter, setBatchFilter] = useState<BatchFilter>("downloadable");
  const [verifyingBatch, setVerifyingBatch] = useState(false);
  const [startBatchNow, setStartBatchNow] = useState(true);

  const [submitting, setSubmitting] = useState(false);
  const submitLockRef = useRef(false);
  const [error, setError] = useState<string | null>(null);

  const pickDefaultPlaylistSelection = (
    info: MediaExtractInfo,
    sourceUrl: string
  ): Set<string> => {
    const entries = info.playlist_entries ?? [];
    if (entries.length === 0) return new Set();
    // If the user opened a specific video inside a playlist (`/watch?v=VIDEO_ID&list=...`),
    // only pre-select that 1 video by default so we NEVER accidentally blast 25 videos at once!
    const match = sourceUrl.match(/[?&]v=([A-Za-z0-9_-]{6,})/);
    if (match) {
      const current = entries.find((e) => e.url.includes(match[1]));
      if (current) return new Set([current.url]);
    }
    return new Set([entries[0].url]);
  };

  const applyGrabbed = (links: GrabbedLink[]) => {
    setGrabbedLinks(links);
    setVerifiedMap({});
    const defaults = new Set(
      links.filter((l) => l.likely_downloadable).map((l) => l.url)
    );
    setSelectedBatchUrls(defaults);
  };

  useEffect(() => {
    void api
      .getSidecarStatus()
      .then((status) => {
        setSidecars(status);
        if (
          autoProbe &&
          initialTab === "media" &&
          initialUrl &&
          status.ytdlp_available
        ) {
          setProbing(true);
          void api
            .probeMediaYtdlp(initialUrl)
            .then((info) => {
              setMediaInfo(info);
              setSelectedPlaylistUrls(
                pickDefaultPlaylistSelection(info, initialUrl)
              );
            })
            .catch((e) => setError(String(e)))
            .finally(() => setProbing(false));
        }
      })
      .catch(() => {});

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
        .extractGrabbedLinks(initialBatchText)
        .then(applyGrabbed)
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

  const handleInstallFfmpeg = async () => {
    setError(null);
    setInstallingFfmpeg(true);
    try {
      const updated = await api.installFfmpegSidecar();
      setSidecars(updated);
      onNotify("FFmpeg installed cleanly into Vayulyn bin! 1080p/4K MP4 muxing enabled.");
    } catch (err) {
      setError(String(err));
    } finally {
      setInstallingFfmpeg(false);
    }
  };

  const handleProbeMedia = async () => {
    if (!mediaUrl.trim()) return;
    setError(null);
    setProbing(true);
    try {
      const info = await api.probeMediaYtdlp(mediaUrl.trim());
      setMediaInfo(info);
      setSelectedPlaylistUrls(
        pickDefaultPlaylistSelection(info, mediaUrl.trim())
      );
    } catch (err) {
      setError(String(err));
    } finally {
      setProbing(false);
    }
  };

  const buildClipRange = (): string | null => {
    const s = clipStart.trim();
    const e = clipEnd.trim();
    if (!s && !e) return null;
    return `${s || "00:00"}-${e || "inf"}`;
  };

  const handleDownloadMedia = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!mediaUrl.trim() || submitLockRef.current) return;
    submitLockRef.current = true;
    setError(null);
    setSubmitting(true);
    try {
      const clipRange = buildClipRange();
      const playlist = mediaInfo?.playlist_entries ?? [];
      if (playlist.length > 0 && selectedPlaylistUrls.size > 0) {
        const seen = new Set<string>();
        const chosen = playlist.filter((entry) => {
          if (!selectedPlaylistUrls.has(entry.url) || seen.has(entry.url)) {
            return false;
          }
          seen.add(entry.url);
          return true;
        });
        let started = 0;
        for (const item of chosen) {
          try {
            await api.downloadMediaYtdlp(
              item.url,
              item.title,
              audioOnly ? null : selectedFormat,
              audioOnly,
              clipRange,
              saveDir.trim() || undefined
            );
            started += 1;
          } catch {
            // Skip duplicates gracefully
          }
        }
        onNotify(
          `Queued ${started} selected video(s) (max concurrent capped automatically).`
        );
        onClose();
        return;
      }

      await api.downloadMediaYtdlp(
        mediaUrl.trim(),
        mediaInfo?.title ?? null,
        audioOnly ? null : selectedFormat,
        audioOnly,
        clipRange,
        saveDir.trim() || undefined
      );
      onNotify(
        `Started media download${clipRange ? ` (clip ${clipRange})` : ""}: ${mediaInfo?.title ?? mediaUrl.trim()}`
      );
      onClose();
    } catch (err) {
      setError(String(err));
      submitLockRef.current = false;
    } finally {
      setSubmitting(false);
    }
  };

  const handleParseBatch = async (overrideText?: string) => {
    const raw = overrideText ?? batchText;
    setError(null);
    try {
      const links = await api.extractGrabbedLinks(raw);
      applyGrabbed(links);
      if (links.length === 0) {
        setError("No valid HTTP/HTTPS URLs found in the pasted text/HTML.");
      }
    } catch (err) {
      setError(String(err));
    }
  };

  const visibleBatchLinks = useMemo(() => {
    return grabbedLinks.filter((item) => {
      const verified = verifiedMap[item.url];
      const cat = verified ? verified.category : item.category;
      if (batchFilter === "all") return true;
      if (batchFilter === "downloadable") return item.likely_downloadable;
      return cat === batchFilter;
    });
  }, [grabbedLinks, verifiedMap, batchFilter]);

  const handleVerifyAllBatch = async () => {
    const urlsToVerify = visibleBatchLinks.map((l) => l.url);
    if (urlsToVerify.length === 0) return;
    setVerifyingBatch(true);
    setError(null);
    try {
      const results = await api.verifyBatchUrls(urlsToVerify);
      const nextMap: Record<string, VerifiedLink> = { ...verifiedMap };
      for (const r of results) {
        nextMap[r.url] = r;
      }
      setVerifiedMap(nextMap);
      // Automatically uncheck any confirmed-offline links so batch never fails needlessly!
      setSelectedBatchUrls((prev) => {
        const next = new Set(prev);
        for (const r of results) {
          if (!r.online) next.delete(r.url);
        }
        return next;
      });
      const onlineCount = results.filter((r) => r.online).length;
      onNotify(
        `Verified ${results.length} link(s): ${onlineCount} Online, ${results.length - onlineCount} Offline/Error.`
      );
    } catch (err) {
      setError(String(err));
    } finally {
      setVerifyingBatch(false);
    }
  };

  const selectedBatchTotalBytes = useMemo(() => {
    let total = 0;
    for (const u of selectedBatchUrls) {
      const v = verifiedMap[u];
      if (v?.content_length) total += v.content_length;
    }
    return total;
  }, [selectedBatchUrls, verifiedMap]);

  const handleQueueBatch = async () => {
    const urls = Array.from(selectedBatchUrls);
    if (urls.length === 0) return;
    setSubmitting(true);
    setError(null);
    try {
      const added = await api.addBatchDownloads(
        urls,
        saveDir.trim() || undefined,
        connections,
        startBatchNow
      );
      onNotify(`Queued ${added.length} verified download(s) from LinkGrabber!`);
      onClose();
    } catch (err) {
      setError(String(err));
    } finally {
      setSubmitting(false);
    }
  };

  const toggleBatchUrl = (target: string) => {
    setSelectedBatchUrls((prev) => {
      const next = new Set(prev);
      if (next.has(target)) next.delete(target);
      else next.add(target);
      return next;
    });
  };

  const togglePlaylistUrl = (target: string) => {
    setSelectedPlaylistUrls((prev) => {
      const next = new Set(prev);
      if (next.has(target)) next.delete(target);
      else next.add(target);
      return next;
    });
  };

  const playlistEntries = mediaInfo?.playlist_entries ?? [];

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm">
      <div className="flex max-h-[92vh] w-full max-w-3xl flex-col overflow-hidden rounded-2xl border border-slate-800 bg-slate-900 shadow-2xl">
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
              Video / Playlist / Clip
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
              Batch LinkGrabber Pro
              {grabbedLinks.length > 0 && (
                <span className="rounded-full bg-cyan-500/25 px-1.5 text-[10px] font-bold text-cyan-200">
                  {grabbedLinks.length}
                </span>
              )}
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
                  {probe.etag && (
                    <span className="truncate font-mono text-[10px] text-slate-400">
                      • ETag {probe.etag}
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
                    max={32}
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
                    Custom Headers (optional, <code>Key: Value</code> per line)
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
                  Video / Playlist / Audio URL (YouTube, TikTok, Instagram, Twitch, 1,000+ sites)
                </label>
                <div className="flex gap-2">
                  <input
                    type="url"
                    required
                    value={mediaUrl}
                    onChange={(e) => setMediaUrl(e.target.value)}
                    placeholder="https://www.youtube.com/watch?v=... or playlist URL"
                    className="flex-1 rounded-xl border border-slate-700 bg-slate-950 px-3.5 py-2 text-sm text-slate-100 outline-none focus:border-cyan-500"
                  />
                  <button
                    type="button"
                    disabled={
                      probing || !mediaUrl.trim() || !sidecars?.ytdlp_available
                    }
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
                        ? ` • ${formatDuration(mediaInfo.duration_secs)}`
                        : ""}
                      {playlistEntries.length > 0
                        ? ` • Playlist (${playlistEntries.length} items)`
                        : ""}
                    </div>
                  </div>

                  {/* Selective Playlist Checklist */}
                  {playlistEntries.length > 0 && (
                    <div className="space-y-2 rounded-xl border border-cyan-500/30 bg-slate-900/90 p-2.5">
                      <div className="flex items-center justify-between text-xs">
                        <span className="inline-flex items-center gap-1.5 font-semibold text-cyan-300">
                          <ListChecks className="h-3.5 w-3.5" />
                          Selective Playlist ({selectedPlaylistUrls.size} /{" "}
                          {playlistEntries.length} selected)
                        </span>
                        <div className="flex gap-2 text-[11px]">
                          <button
                            type="button"
                            onClick={() =>
                              setSelectedPlaylistUrls(
                                new Set(playlistEntries.map((e) => e.url))
                              )
                            }
                            className="text-cyan-400 hover:underline"
                          >
                            All
                          </button>
                          <button
                            type="button"
                            onClick={() => setSelectedPlaylistUrls(new Set())}
                            className="text-slate-400 hover:underline"
                          >
                            None
                          </button>
                        </div>
                      </div>
                      <div className="max-h-36 space-y-1 overflow-y-auto pr-1">
                        {playlistEntries.map((entry) => (
                          <label
                            key={entry.url}
                            className="flex cursor-pointer items-center justify-between gap-2 rounded-lg bg-slate-950/70 px-2.5 py-1.5 text-xs hover:bg-slate-800/70"
                          >
                            <div className="flex min-w-0 items-center gap-2">
                              <input
                                type="checkbox"
                                checked={selectedPlaylistUrls.has(entry.url)}
                                onChange={() => togglePlaylistUrl(entry.url)}
                                className="accent-cyan-400"
                              />
                              <span className="font-mono text-[10px] text-slate-500">
                                #{entry.index}
                              </span>
                              <span className="truncate text-slate-200">
                                {entry.title}
                              </span>
                            </div>
                            {entry.duration_secs ? (
                              <span className="shrink-0 font-mono text-[10px] text-slate-400">
                                {formatDuration(entry.duration_secs)}
                              </span>
                            ) : null}
                          </label>
                        ))}
                      </div>
                    </div>
                  )}

                  <div className="flex flex-wrap items-center gap-4">
                    <label className="inline-flex items-center gap-1.5 text-xs text-slate-300">
                      <input
                        type="checkbox"
                        checked={audioOnly}
                        onChange={(e) => setAudioOnly(e.target.checked)}
                        className="accent-cyan-400"
                      />
                      <Music className="h-3.5 w-3.5 text-cyan-400" />
                      {sidecars?.ffmpeg_available
                        ? "Extract Audio Only (MP3)"
                        : "Extract Audio Only (M4A)"}
                    </label>
                    {sidecars && !sidecars.ffmpeg_available && (
                      <button
                        type="button"
                        disabled={installingFfmpeg}
                        onClick={() => void handleInstallFfmpeg()}
                        className="inline-flex items-center gap-1 rounded-lg border border-amber-500/40 bg-amber-500/15 px-2 py-0.5 text-[10px] font-semibold text-amber-200 hover:bg-amber-500/25 disabled:opacity-50"
                        title="Download official FFmpeg into Vayulyn bin for lossless 1080p/4K MP4 merging & MP3 extraction"
                      >
                        {installingFfmpeg ? (
                          <Loader2 className="h-3 w-3 animate-spin" />
                        ) : (
                          <Sparkles className="h-3 w-3" />
                        )}
                        {installingFfmpeg
                          ? "Installing FFmpeg..."
                          : "1-Click Install FFmpeg (1080p/4K MP4 Merge)"}
                      </button>
                    )}
                  </div>

                  {!audioOnly && (
                    <div>
                      <label className="mb-1 block text-xs font-medium text-slate-400">
                        Stream / Quality Selection (Video+Audio, Video-Only, or Audio-Only)
                      </label>
                      <select
                        value={selectedFormat}
                        onChange={(e) => setSelectedFormat(e.target.value)}
                        className="w-full rounded-xl border border-slate-700 bg-slate-900 px-3 py-2 text-xs text-slate-100 outline-none focus:border-cyan-500"
                      >
                        <option value="bestvideo+bestaudio/best">
                          Best Available Video + Audio (Auto)
                        </option>
                        <option value="bestvideo[height<=1080]+bestaudio/best[height<=1080]/best">
                          Up to 1080p Full HD
                        </option>
                        <option value="bestvideo[height<=720]+bestaudio/best[height<=720]/best">
                          Up to 720p HD
                        </option>
                        <option value="bestvideo">
                          Best Video-Only Stream (No Audio)
                        </option>
                        {mediaInfo.formats.slice(0, 25).map((f) => {
                          const kindTag =
                            f.has_video && f.has_audio
                              ? "V+A"
                              : f.has_video
                                ? "Video Only"
                                : "Audio Only";
                          return (
                            <option key={f.format_id} value={f.format_id}>
                              [{f.format_id}] {kindTag} • {f.resolution} ({f.ext}){" "}
                              {f.note}{" "}
                              {f.filesize ? `— ${formatBytes(f.filesize)}` : ""}
                            </option>
                          );
                        })}
                      </select>
                    </div>
                  )}

                  {/* Partial Clip Range */}
                  <div className="rounded-xl border border-slate-800 bg-slate-900/70 p-2.5">
                    <div className="mb-1.5 flex items-center gap-1.5 text-xs font-medium text-slate-300">
                      <Scissors className="h-3.5 w-3.5 text-cyan-400" />
                      Partial Clip Time Range (optional — download only a specific section)
                    </div>
                    <div className="grid grid-cols-2 gap-2">
                      <input
                        type="text"
                        value={clipStart}
                        onChange={(e) => setClipStart(e.target.value)}
                        placeholder="Start (e.g. 00:30)"
                        className="rounded-lg border border-slate-700 bg-slate-950 px-2.5 py-1.5 font-mono text-xs text-slate-100 outline-none focus:border-cyan-500"
                      />
                      <input
                        type="text"
                        value={clipEnd}
                        onChange={(e) => setClipEnd(e.target.value)}
                        placeholder="End (e.g. 02:15)"
                        className="rounded-lg border border-slate-700 bg-slate-950 px-2.5 py-1.5 font-mono text-xs text-slate-100 outline-none focus:border-cyan-500"
                      />
                    </div>
                  </div>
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
                    submitting ||
                    !mediaUrl.trim() ||
                    !sidecars?.ytdlp_available ||
                    (playlistEntries.length > 0 && selectedPlaylistUrls.size === 0)
                  }
                  className="inline-flex items-center gap-1.5 rounded-xl bg-gradient-to-r from-cyan-500 to-sky-500 px-4 py-2 text-xs font-semibold text-slate-950 hover:brightness-110 disabled:opacity-50"
                >
                  {submitting && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                  {playlistEntries.length > 0
                    ? `Download ${selectedPlaylistUrls.size} Selected Video(s)`
                    : buildClipRange()
                      ? `Download Clip (${buildClipRange()})`
                      : "Download Video / Audio"}
                </button>
              </div>
            </form>
          )}

          {tab === "batch" && (
            <div className="space-y-3.5">
              <div>
                <label className="mb-1 block text-xs font-medium text-slate-300">
                  Paste raw HTML (<code>&lt;a href="..."&gt;</code>), JSON, Markdown, clipboard text, or IDM patterns (<code>part_[01..10].zip</code>)
                </label>
                <textarea
                  rows={4}
                  value={batchText}
                  onChange={(e) => setBatchText(e.target.value)}
                  onPaste={(e) => {
                    const pasted = e.clipboardData.getData("text");
                    if (pasted && pasted.includes("http")) {
                      setTimeout(() => void handleParseBatch(pasted), 60);
                    }
                  }}
                  placeholder='<a href="https://cdn.example.com/archive_[01..05].zip">Part</a>&#10;https://cdn.example.com/manual.pdf'
                  className="w-full rounded-xl border border-slate-700 bg-slate-950 p-3 font-mono text-[11px] text-slate-100 outline-none focus:border-cyan-500"
                />
              </div>

              <div className="flex flex-wrap items-center justify-between gap-2">
                <label className="inline-flex items-center gap-2 text-xs text-slate-300">
                  <input
                    type="checkbox"
                    checked={startBatchNow}
                    onChange={(e) => setStartBatchNow(e.target.checked)}
                    className="accent-cyan-400"
                  />
                  Start immediately (uncheck to queue for Scheduler)
                </label>
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => void handleParseBatch()}
                    disabled={!batchText.trim()}
                    className="rounded-xl border border-slate-700 bg-slate-800 px-3 py-1.5 text-xs font-medium text-slate-200 hover:bg-slate-700 disabled:opacity-50"
                  >
                    Deep Parse HTML / Links
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleVerifyAllBatch()}
                    disabled={verifyingBatch || visibleBatchLinks.length === 0}
                    className="inline-flex items-center gap-1.5 rounded-xl border border-emerald-500/40 bg-emerald-500/15 px-3 py-1.5 text-xs font-semibold text-emerald-300 hover:bg-emerald-500/25 disabled:opacity-50"
                  >
                    {verifyingBatch ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <ShieldCheck className="h-3.5 w-3.5" />
                    )}
                    {verifyingBatch
                      ? "Verifying Live..."
                      : `Verify & Validate (${visibleBatchLinks.length})`}
                  </button>
                </div>
              </div>

              {grabbedLinks.length > 0 && (
                <div className="space-y-2 rounded-xl border border-slate-800 bg-slate-950 p-3">
                  {/* Category Filter Pills & Selection Controls */}
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex flex-wrap gap-1">
                      {(
                        [
                          "downloadable",
                          "all",
                          "Videos",
                          "Archives",
                          "Programs",
                          "Documents",
                          "Audio",
                          "Images",
                        ] as BatchFilter[]
                      ).map((flt) => (
                        <button
                          key={flt}
                          type="button"
                          onClick={() => setBatchFilter(flt)}
                          className={`rounded-lg px-2 py-0.5 text-[10px] font-semibold transition ${
                            batchFilter === flt
                              ? "bg-cyan-500/25 text-cyan-300"
                              : "bg-slate-900 text-slate-400 hover:text-slate-200"
                          }`}
                        >
                          {flt === "downloadable"
                            ? "Downloadable"
                            : flt === "all"
                              ? `All (${grabbedLinks.length})`
                              : flt}
                        </button>
                      ))}
                    </div>

                    <div className="flex items-center gap-2 text-[11px]">
                      <button
                        type="button"
                        onClick={() =>
                          setSelectedBatchUrls(
                            new Set(visibleBatchLinks.map((l) => l.url))
                          )
                        }
                        className="text-cyan-400 hover:underline"
                      >
                        Select Visible
                      </button>
                      <button
                        type="button"
                        onClick={() =>
                          setSelectedBatchUrls(
                            new Set(
                              visibleBatchLinks
                                .filter((l) => verifiedMap[l.url]?.online)
                                .map((l) => l.url)
                            )
                          )
                        }
                        className="text-emerald-400 hover:underline"
                      >
                        Online Only
                      </button>
                      <button
                        type="button"
                        onClick={() => setSelectedBatchUrls(new Set())}
                        className="text-slate-400 hover:underline"
                      >
                        Clear
                      </button>
                    </div>
                  </div>

                  {/* LinkGrabber Verification Table */}
                  <div className="max-h-56 overflow-y-auto rounded-lg border border-slate-800/80">
                    <table className="w-full text-left text-[11px]">
                      <thead className="sticky top-0 bg-slate-900 text-[10px] text-slate-400">
                        <tr>
                          <th className="w-7 px-2 py-1.5"></th>
                          <th className="px-2 py-1.5">Filename / URL</th>
                          <th className="px-2 py-1.5">Category</th>
                          <th className="px-2 py-1.5">Size</th>
                          <th className="px-2 py-1.5">Status</th>
                        </tr>
                      </thead>
                      <tbody className="divide-y divide-slate-800/60">
                        {visibleBatchLinks.map((item) => {
                          const v = verifiedMap[item.url];
                          const checked = selectedBatchUrls.has(item.url);
                          const displayName = v?.filename || item.guessed_filename;
                          const displayCat = v?.category || item.category;
                          return (
                            <tr
                              key={item.url}
                              onClick={() => toggleBatchUrl(item.url)}
                              className={`cursor-pointer transition ${
                                checked
                                  ? "bg-cyan-950/25 hover:bg-cyan-950/40"
                                  : "hover:bg-slate-900/80"
                              }`}
                            >
                              <td
                                className="px-2 py-1.5"
                                onClick={(e) => e.stopPropagation()}
                              >
                                <input
                                  type="checkbox"
                                  checked={checked}
                                  onChange={() => toggleBatchUrl(item.url)}
                                  className="accent-cyan-400"
                                />
                              </td>
                              <td className="max-w-[260px] px-2 py-1.5">
                                <div className="truncate font-medium text-slate-200">
                                  {displayName}
                                </div>
                                <div className="truncate font-mono text-[10px] text-slate-500">
                                  {item.url}
                                </div>
                              </td>
                              <td className="px-2 py-1.5 text-slate-400">
                                <span className="rounded bg-slate-800 px-1.5 py-0.5 text-[10px]">
                                  {displayCat}
                                </span>
                              </td>
                              <td className="px-2 py-1.5 font-mono text-slate-300">
                                {v ? formatBytes(v.content_length) : "—"}
                              </td>
                              <td className="px-2 py-1.5">
                                {v ? (
                                  v.online ? (
                                    <span className="inline-flex items-center gap-1 rounded-full bg-emerald-500/15 px-2 py-0.5 text-[10px] font-semibold text-emerald-300">
                                      <CheckCircle2 className="h-3 w-3" />
                                      Online
                                      {v.supports_range && (
                                        <Zap className="h-2.5 w-2.5 text-cyan-300" />
                                      )}
                                    </span>
                                  ) : (
                                    <span
                                      className="inline-flex items-center gap-1 rounded-full bg-rose-500/15 px-2 py-0.5 text-[10px] font-semibold text-rose-300"
                                      title={v.error ?? "Unreachable"}
                                    >
                                      <XCircle className="h-3 w-3" />
                                      Offline
                                    </span>
                                  )
                                ) : item.likely_downloadable ? (
                                  <span className="text-[10px] text-slate-400">
                                    Unchecked
                                  </span>
                                ) : (
                                  <span className="text-[10px] text-amber-400/80">
                                    Web Asset
                                  </span>
                                )}
                              </td>
                            </tr>
                          );
                        })}
                      </tbody>
                    </table>
                  </div>

                  <div className="flex items-center justify-between text-[11px] text-slate-400">
                    <span>
                      Selected:{" "}
                      <strong className="text-cyan-300">
                        {selectedBatchUrls.size}
                      </strong>{" "}
                      / {grabbedLinks.length} links
                    </span>
                    {selectedBatchTotalBytes > 0 && (
                      <span className="font-mono text-emerald-300">
                        Verified Total: {formatBytes(selectedBatchTotalBytes)}
                      </span>
                    )}
                  </div>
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
                  disabled={submitting || selectedBatchUrls.size === 0}
                  className="inline-flex items-center gap-1.5 rounded-xl bg-gradient-to-r from-cyan-500 to-sky-500 px-4 py-2 text-xs font-semibold text-slate-950 hover:brightness-110 disabled:opacity-50"
                >
                  {submitting && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                  Queue {selectedBatchUrls.size} Selected Download(s)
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
