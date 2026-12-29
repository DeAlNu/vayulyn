import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  CheckCircle2,
  Cookie,
  Download,
  ExternalLink,
  Film,
  Layers,
  ListChecks,
  Loader2,
  Music,
  RefreshCw,
  Scissors,
  Search,
  ShieldCheck,
  X,
  XCircle,
  Zap,
} from "lucide-react";
import { api, formatBytes, formatDuration } from "../api";
import type {
  AddDownloadPayload,
  ChecksumAlgorithm,
  DiskSpaceInfo,
  DomainSession,
  DownloadRecord,
  DuplicatePolicy,
  FileCategory,
  GrabbedBatch,
  GrabbedLink,
  MediaExtractInfo,
  ProbeMetadata,
  SidecarStatus,
  VerifiedLink,
} from "../types";

function normalizeAndValidateUrl(raw: string): { url: string | null; error: string | null } {
  const cleaned = raw.trim().replace(/^["'<>]+|["'<>]+$/g, "");
  if (!cleaned) {
    return { url: null, error: "Please enter a valid HTTP or HTTPS URL." };
  }
  try {
    const parsed = new URL(cleaned);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      return {
        url: null,
        error: `Unsupported URL scheme "${parsed.protocol}" (expected http:// or https://).`,
      };
    }
    return { url: parsed.toString(), error: null };
  } catch {
    return {
      url: null,
      error: "Invalid URL format. Make sure it starts with http:// or https://.",
    };
  }
}
import { translations, type Locale } from "../i18n";

type ModalTab = "direct" | "media" | "batch";
type BatchFilter = "core" | "optional" | "downloadable" | "all" | FileCategory;

interface Props {
  locale: Locale;
  defaultDir: string;
  defaultConnections: number;
  defaultMaxConcurrent: number;
  initialTab?: ModalTab;
  initialUrl?: string;
  initialFilename?: string;
  initialReferrer?: string;
  initialHeaders?: Record<string, string>;
  initialBatchText?: string;
  autoProbe?: boolean;
  onClose: () => void;
  onSubmit: (payload: AddDownloadPayload) => Promise<void>;
  onMaxConcurrentUpdated?: (maxConcurrent: number) => void;
  onNotify: (msg: string) => void;
}

export const AddDownloadModal: React.FC<Props> = ({
  locale,
  defaultDir,
  defaultConnections,
  defaultMaxConcurrent,
  initialTab = "direct",
  initialUrl = "",
  initialFilename = "",
  initialReferrer = "",
  initialHeaders,
  initialBatchText = "",
  autoProbe = false,
  onClose,
  onSubmit,
  onMaxConcurrentUpdated,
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
  const [diskSpace, setDiskSpace] = useState<DiskSpaceInfo | null>(null);
  const [duplicateMatch, setDuplicateMatch] = useState<DownloadRecord | null>(null);
  const [allowDuplicate, setAllowDuplicate] = useState(false);

  // Video / 1000+ Sites (yt-dlp) state
  const [mediaUrl, setMediaUrl] = useState(
    initialTab === "media" ? initialUrl : ""
  );
  const [sidecars, setSidecars] = useState<SidecarStatus | null>(null);
  const [installingYtdlp, setInstallingYtdlp] = useState(false);
  const [installingFfmpeg, setInstallingFfmpeg] = useState(false);
  const [mediaInfo, setMediaInfo] = useState<MediaExtractInfo | null>(null);
  const [selectedFormat, setSelectedFormat] = useState(
    "bestvideo+bestaudio/best"
  );
  const [audioOnly, setAudioOnly] = useState(false);
  const [clipStart, setClipStart] = useState("");
  const [clipEnd, setClipEnd] = useState("");
  const [selectedPlaylistUrls, setSelectedPlaylistUrls] = useState<Set<string>>(
    new Set()
  );

  // Batch / HTML LinkGrabber Pro state
  const [batchText, setBatchText] = useState(initialBatchText);
  const [grabbedLinks, setGrabbedLinks] = useState<GrabbedLink[]>([]);
  const [coreCount, setCoreCount] = useState(0);
  const [optionalCount, setOptionalCount] = useState(0);
  const [packageSubfolder, setPackageSubfolder] = useState("");
  const [batchMaxConcurrent, setBatchMaxConcurrent] =
    useState(defaultMaxConcurrent);
  const [batchConnsPerFile, setBatchConnsPerFile] = useState(
    Math.min(defaultConnections, 8)
  );
  const [batchSpeedCapKib, setBatchSpeedCapKib] = useState("");
  const [batchDuplicatePolicy, setBatchDuplicatePolicy] =
    useState<DuplicatePolicy>("skip");
  const [batchResolveHosters, setBatchResolveHosters] = useState(true);
  const [batchSearch, setBatchSearch] = useState("");
  const [partRangeFrom, setPartRangeFrom] = useState("");
  const [partRangeTo, setPartRangeTo] = useState("");
  const [verifiedMap, setVerifiedMap] = useState<Record<string, VerifiedLink>>(
    {}
  );
  const [selectedBatchUrls, setSelectedBatchUrls] = useState<Set<string>>(
    new Set()
  );
  const [batchFilter, setBatchFilter] = useState<BatchFilter>("downloadable");
  const [verifyingBatch, setVerifyingBatch] = useState(false);
  const [startBatchNow, setStartBatchNow] = useState(true);
  const [domainSessions, setDomainSessions] = useState<DomainSession[]>([]);
  const [showSessionPanel, setShowSessionPanel] = useState(false);
  const [manualCookie, setManualCookie] = useState("");
  const [manualUserAgent, setManualUserAgent] = useState("");
  const [savingSession, setSavingSession] = useState(false);

  const [submitting, setSubmitting] = useState(false);
  const submitLockRef = useRef(false);
  const [error, setError] = useState<string | null>(null);

  const pickDefaultPlaylistSelection = (
    info: MediaExtractInfo,
    sourceUrl: string
  ): Set<string> => {
    const entries = info.playlist_entries ?? [];
    if (entries.length === 0) return new Set();
    const match = sourceUrl.match(/[?&]v=([A-Za-z0-9_-]{6,})/);
    if (match) {
      const current = entries.find((e) => e.url.includes(match[1]));
      if (current) return new Set([current.url]);
    }
    return new Set([entries[0].url]);
  };

  const applyGrabbedBatch = (batch: GrabbedBatch) => {
    setGrabbedLinks(batch.links);
    setCoreCount(batch.core_count);
    setOptionalCount(batch.optional_count);
    setPackageSubfolder(batch.suggested_package ?? "");
    setVerifiedMap({});
    // For multi-part packs with optional language/bonus files, pre-select Core Parts by default
    // so users don't accidentally download 8 unused language packs unless they want them!
    const defaults = new Set(
      batch.links
        .filter((l) =>
          batch.core_count > 0 && batch.optional_count > 0
            ? l.likely_downloadable && !l.is_optional
            : l.likely_downloadable
        )
        .map((l) => l.url)
    );
    setSelectedBatchUrls(defaults);
    setBatchFilter(
      batch.core_count > 0 && batch.optional_count > 0 ? "downloadable" : "downloadable"
    );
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
        .extractGrabbedBatch(initialBatchText)
        .then(applyGrabbedBatch)
        .catch(() => {});
    }

    void api
      .listDomainSessions()
      .then(setDomainSessions)
      .catch(() => {});

    let unlistenSession: (() => void) | undefined;
    void api
      .onSessionSynced(() => {
        void api
          .listDomainSessions()
          .then(setDomainSessions)
          .catch(() => {});
      })
      .then((fn) => {
        unlistenSession = fn;
      });
    return () => {
      if (unlistenSession) unlistenSession();
    };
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

  useEffect(() => {
    const targetDir = saveDir.trim() || defaultDir;
    if (!targetDir) return;
    let active = true;
    const timer = setTimeout(() => {
      void api
        .checkDiskSpace(targetDir)
        .then((info) => {
          if (active) setDiskSpace(info);
        })
        .catch(() => {
          if (active) setDiskSpace(null);
        });
    }, 250);
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [saveDir, defaultDir]);

  const handleProbeDirect = async () => {
    const check = normalizeAndValidateUrl(url);
    if (!check.url) {
      setError(check.error);
      return;
    }
    setUrl(check.url);
    setError(null);
    setProbing(true);
    try {
      const [meta, dup] = await Promise.all([
        api.probeUrl(check.url, parseHeadersText()),
        api.checkDuplicateUrl(check.url).catch(() => null),
      ]);
      setProbe(meta);
      setDuplicateMatch(dup);
      setAllowDuplicate(false);
      if (!filename.trim()) setFilename(meta.filename);
    } catch (e) {
      setError(String(e));
    } finally {
      setProbing(false);
    }
  };

  const handleDirectSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (submitLockRef.current) return;
    const check = normalizeAndValidateUrl(url);
    if (!check.url) {
      setError(check.error);
      return;
    }
    const target = check.url;
    setUrl(target);
    setError(null);
    submitLockRef.current = true;
    setSubmitting(true);
    try {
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

      if (!allowDuplicate) {
        const dup = await api.checkDuplicateUrl(target).catch(() => null);
        if (dup) {
          setDuplicateMatch(dup);
          setError(
            `This URL already exists in your list as "${dup.filename}" (${dup.status}). Click "Download Anyway" to add another copy.`
          );
          submitLockRef.current = false;
          setSubmitting(false);
          return;
        }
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
      submitLockRef.current = false;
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
      onNotify("yt-dlp installed into Vayulyn bin.");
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
      onNotify("FFmpeg installed into Vayulyn bin. 1080p/4K MP4 muxing ready.");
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
            // Skip duplicate gracefully
          }
        }
        onNotify(`Queued ${started} selected video(s).`);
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
        `Started media download${clipRange ? ` (${clipRange})` : ""}: ${mediaInfo?.title ?? mediaUrl.trim()}`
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
      const batch = await api.extractGrabbedBatch(raw);
      applyGrabbedBatch(batch);
      if (batch.links.length === 0) {
        setError("No valid HTTP/HTTPS URLs found in the pasted text/HTML.");
      }
    } catch (err) {
      setError(String(err));
    }
  };

  const visibleBatchLinks = useMemo(() => {
    const q = batchSearch.trim().toLowerCase();
    return grabbedLinks.filter((item) => {
      const verified = verifiedMap[item.url];
      const cat = (verified ? verified.category : item.category).toLowerCase();
      if (q) {
        const name = (verified?.filename || item.guessed_filename).toLowerCase();
        if (!name.includes(q) && !item.url.toLowerCase().includes(q)) {
          return false;
        }
      }
      if (batchFilter === "all") return true;
      if (batchFilter === "downloadable") return item.likely_downloadable;
      if (batchFilter === "core")
        return item.likely_downloadable && !item.is_optional;
      if (batchFilter === "optional")
        return item.likely_downloadable && Boolean(item.is_optional);
      return cat === batchFilter;
    });
  }, [grabbedLinks, verifiedMap, batchFilter, batchSearch]);

  const handleSelectPartRange = () => {
    const fromNum = Number(partRangeFrom);
    const toNum = Number(partRangeTo);
    if (!Number.isFinite(fromNum) || !Number.isFinite(toNum) || fromNum <= 0 || toNum < fromNum) {
      return;
    }
    const matching = grabbedLinks
      .filter(
        (l) =>
          l.part_number !== null &&
          l.part_number !== undefined &&
          l.part_number >= fromNum &&
          l.part_number <= toNum
      )
      .map((l) => l.url);
    setSelectedBatchUrls(new Set(matching));
  };

  const buildManualSessionHeaders = (): Record<string, string> => {
    const out: Record<string, string> = {};
    if (manualCookie.trim()) out["Cookie"] = manualCookie.trim();
    if (manualUserAgent.trim()) out["User-Agent"] = manualUserAgent.trim();
    return out;
  };

  const captchaLinks = useMemo(
    () =>
      grabbedLinks.filter((l) => Boolean(verifiedMap[l.url]?.needs_browser)),
    [grabbedLinks, verifiedMap]
  );

  const primaryBatchHost = useMemo(() => {
    const sample = captchaLinks[0]?.url ?? grabbedLinks[0]?.url ?? "";
    try {
      return new URL(sample).hostname.replace(/^www\./i, "");
    } catch {
      return "";
    }
  }, [captchaLinks, grabbedLinks]);

  const handleSaveManualSession = async () => {
    if (!primaryBatchHost) {
      setError("Parse links first so Vayulyn knows which host to attach the session to.");
      return;
    }
    if (!manualCookie.trim() && !manualUserAgent.trim()) {
      setError("Paste a Cookie header (or User-Agent) from your verified browser tab.");
      return;
    }
    setSavingSession(true);
    setError(null);
    try {
      const updated = await api.saveDomainSession(
        primaryBatchHost,
        manualCookie.trim(),
        manualUserAgent.trim() || undefined
      );
      setDomainSessions(updated);
      onNotify(`Saved browser session for ${primaryBatchHost}. Click Re-Verify!`);
    } catch (err) {
      setError(String(err));
    } finally {
      setSavingSession(false);
    }
  };

  const runBatchVerify = async (urlsToVerify: string[]) => {
    if (urlsToVerify.length === 0) return;
    setVerifyingBatch(true);
    setError(null);
    try {
      const results = await api.verifyBatchUrls(
        urlsToVerify,
        buildManualSessionHeaders(),
        batchResolveHosters
      );
      const nextMap: Record<string, VerifiedLink> = { ...verifiedMap };
      for (const r of results) {
        nextMap[r.url] = r;
      }
      setVerifiedMap(nextMap);
      setSelectedBatchUrls((prev) => {
        const next = new Set(prev);
        for (const r of results) {
          if (r.online) next.add(r.url);
          else next.delete(r.url);
        }
        return next;
      });
      const onlineCount = results.filter((r) => r.online).length;
      const resolvedCount = results.filter((r) => r.was_resolved).length;
      const captchaCount = results.filter((r) => r.needs_browser).length;
      if (captchaCount > 0) setShowSessionPanel(true);
      onNotify(
        `Verified ${results.length} link(s): ${onlineCount} Online${resolvedCount > 0 ? ` (${resolvedCount} resolved)` : ""}${captchaCount > 0 ? `, ${captchaCount} CAPTCHA (verify in browser + sync session)` : ""}, ${results.length - onlineCount - captchaCount} Offline.`
      );
    } catch (err) {
      setError(String(err));
    } finally {
      setVerifyingBatch(false);
    }
  };

  const handleVerifyAllBatch = async () => {
    await runBatchVerify(visibleBatchLinks.map((l) => l.url));
  };

  const handleReverifyCaptcha = async () => {
    await runBatchVerify(captchaLinks.map((l) => l.url));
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
    if (submitLockRef.current) return;
    const selectedItems = grabbedLinks
      .filter((l) => selectedBatchUrls.has(l.url))
      .map((l) => {
        const v = verifiedMap[l.url];
        return {
          // Keep original landing URL so engine resolves a FRESH direct token Just-In-Time
          // when this item's concurrency slot arrives (prevents mid-queue token expiration!).
          url: l.url,
          filename: v?.filename || l.guessed_filename,
          content_length: v?.content_length ?? null,
          supports_range: v?.supports_range ?? true,
          referrer_page_url: l.url,
        };
      });
    if (selectedItems.length === 0) return;
    submitLockRef.current = true;
    setSubmitting(true);
    setError(null);
    try {
      const capNum = Number(batchSpeedCapKib);
      const added = await api.addBatchDownloadsPro({
        items: selectedItems,
        save_dir: saveDir.trim() || undefined,
        package_subfolder: packageSubfolder.trim() || undefined,
        max_concurrent_downloads: batchMaxConcurrent,
        max_connections_per_file: batchConnsPerFile,
        speed_limit_bps_per_file:
          Number.isFinite(capNum) && capNum > 0
            ? Math.round(capNum * 1024)
            : undefined,
        duplicate_policy: batchDuplicatePolicy,
        headers: buildManualSessionHeaders(),
        start_immediately: startBatchNow,
      });
      onMaxConcurrentUpdated?.(batchMaxConcurrent);
      const skipped = added.filter((r) => r.status === "completed").length;
      onNotify(
        `Queued ${added.length} item(s) (max ${batchMaxConcurrent} concurrent${skipped > 0 ? `, ${skipped} already on disk skipped` : ""}).`
      );
      onClose();
    } catch (err) {
      setError(String(err));
      submitLockRef.current = false;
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
  const inputClass =
    "w-full rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3 py-1.5 text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)]";
  const secondaryBtnClass =
    "inline-flex items-center gap-1.5 rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3 py-1.5 text-xs font-medium text-[var(--text-primary)] hover:bg-[var(--bg-subtle)] disabled:opacity-50";
  const primaryBtnClass =
    "inline-flex items-center gap-1.5 rounded-md bg-[var(--btn-primary-bg)] px-4 py-1.5 text-xs font-medium text-[var(--btn-primary-fg)] hover:bg-[var(--btn-primary-hover)] disabled:opacity-50";

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-4"
      style={{ backgroundColor: "var(--backdrop)" }}
    >
      <div className="flex max-h-[92vh] w-full max-w-3xl flex-col overflow-hidden rounded-lg border border-[var(--border)] bg-[var(--bg-surface)] shadow-xl">
        {/* Header + Tabs */}
        <div className="border-b border-[var(--border)] bg-[var(--bg-chrome)] px-5 pt-3.5 pb-3">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2">
              <Download className="h-4 w-4 text-[var(--text-secondary)]" />
              <h2 className="text-sm font-semibold text-[var(--text-primary)]">
                {t.modal.addTitle}
              </h2>
            </div>
            <button
              type="button"
              onClick={onClose}
              className="rounded-md p-1 text-[var(--text-muted)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
            >
              <X className="h-4 w-4" />
            </button>
          </div>

          <div className="mt-3 grid grid-cols-3 gap-1 rounded-md border border-[var(--border)] bg-[var(--bg-subtle)] p-0.5">
            <button
              type="button"
              onClick={() => {
                setTab("direct");
                setError(null);
              }}
              className={`inline-flex items-center justify-center gap-1.5 rounded py-1.5 text-xs font-medium transition-colors ${
                tab === "direct"
                  ? "bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-sm"
                  : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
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
              className={`inline-flex items-center justify-center gap-1.5 rounded py-1.5 text-xs font-medium transition-colors ${
                tab === "media"
                  ? "bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-sm"
                  : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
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
              className={`inline-flex items-center justify-center gap-1.5 rounded py-1.5 text-xs font-medium transition-colors ${
                tab === "batch"
                  ? "bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-sm"
                  : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              }`}
            >
              <Layers className="h-3.5 w-3.5" />
              Batch LinkGrabber
              {grabbedLinks.length > 0 && (
                <span className="tabular-nums rounded bg-[var(--accent-soft)] px-1.5 text-[10px] font-semibold text-[var(--accent)]">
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
                <label className="mb-1 block text-xs font-medium text-[var(--text-secondary)]">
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
                    className={`${inputClass} flex-1 font-mono`}
                  />
                  <button
                    type="button"
                    disabled={probing || !url.trim()}
                    onClick={handleProbeDirect}
                    className={secondaryBtnClass}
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
                <div className="flex flex-wrap items-center gap-2 rounded-md border border-[var(--border)] bg-[var(--bg-chrome)] px-3 py-2 text-xs text-[var(--text-primary)]">
                  <span className="tabular-nums font-mono font-semibold">
                    {formatBytes(probe.content_length)}
                  </span>
                  <span className="text-[var(--text-muted)]">·</span>
                  <span
                    className="rounded px-1.5 py-0.5 text-[10px] font-semibold"
                    style={{
                      backgroundColor: probe.supports_range
                        ? "var(--success-soft)"
                        : "var(--warn-soft)",
                      color: probe.supports_range
                        ? "var(--success)"
                        : "var(--warn)",
                    }}
                  >
                    {probe.supports_range
                      ? t.inspector.multiSegment
                      : t.inspector.singleStream}
                  </span>
                  {probe.content_type && (
                    <span className="truncate text-[var(--text-secondary)]">
                      · {probe.content_type}
                    </span>
                  )}
                  {probe.etag && (
                    <span className="truncate font-mono text-[10px] text-[var(--text-muted)]">
                      · ETag {probe.etag}
                    </span>
                  )}
                </div>
              )}

              {duplicateMatch && !allowDuplicate && (
                <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-[var(--warn-border)] bg-[var(--warn-soft)] px-3 py-2 text-xs text-[var(--warn)]">
                  <span>
                    Duplicate detected: <strong>{duplicateMatch.filename}</strong> ({duplicateMatch.status}).
                  </span>
                  <button
                    type="button"
                    onClick={() => {
                      setAllowDuplicate(true);
                      setError(null);
                    }}
                    className="rounded border border-[var(--warn-border)] bg-[var(--bg-surface)] px-2 py-0.5 text-[11px] font-medium text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
                  >
                    Download Anyway
                  </button>
                </div>
              )}

              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <div>
                  <label className="mb-1 block text-xs font-medium text-[var(--text-secondary)]">
                    {t.modal.filenameLabel}
                  </label>
                  <input
                    type="text"
                    value={filename}
                    onChange={(e) => setFilename(e.target.value)}
                    placeholder="auto"
                    className={inputClass}
                  />
                </div>
                <div>
                  <label className="mb-1 flex items-center justify-between text-xs font-medium text-[var(--text-secondary)]">
                    <span>{t.modal.saveDirLabel}</span>
                    {diskSpace && (
                      <span
                        className="tabular-nums font-mono text-[10px]"
                        style={{
                          color:
                            probe?.content_length &&
                            diskSpace.available_bytes <
                              probe.content_length + 100 * 1024 * 1024
                              ? "var(--danger)"
                              : "var(--text-muted)",
                        }}
                      >
                        Free: {formatBytes(diskSpace.available_bytes)} ({diskSpace.path})
                      </span>
                    )}
                  </label>
                  <input
                    type="text"
                    value={saveDir}
                    onChange={(e) => setSaveDir(e.target.value)}
                    className={`${inputClass} font-mono`}
                  />
                </div>
              </div>

              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <div>
                  <label className="mb-1 block text-xs font-medium text-[var(--text-secondary)]">
                    {t.modal.connectionsLabel}:{" "}
                    <span className="tabular-nums font-mono font-semibold text-[var(--text-primary)]">
                      {connections}
                    </span>
                  </label>
                  <input
                    type="range"
                    min={1}
                    max={32}
                    value={connections}
                    onChange={(e) => setConnections(Number(e.target.value))}
                    className="mt-1.5 w-full accent-[var(--accent)]"
                  />
                </div>
                <div>
                  <label className="mb-1 block text-xs font-medium text-[var(--text-secondary)]">
                    {t.modal.speedLimitLabel}
                  </label>
                  <input
                    type="number"
                    min={0}
                    value={speedLimitKib}
                    onChange={(e) => setSpeedLimitKib(e.target.value)}
                    placeholder="0 = unlimited"
                    className={`${inputClass} tabular-nums`}
                  />
                </div>
              </div>

              <div>
                <label className="mb-1 flex items-center gap-1.5 text-xs font-medium text-[var(--text-secondary)]">
                  <ShieldCheck className="h-3.5 w-3.5 text-[var(--success)]" />
                  {t.modal.checksumLabel}
                </label>
                <div className="flex gap-2">
                  <select
                    value={checksumAlgo}
                    onChange={(e) =>
                      setChecksumAlgo(e.target.value as ChecksumAlgorithm)
                    }
                    className="rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5 text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
                  >
                    <option value="sha256">SHA-256</option>
                    <option value="blake3">BLAKE3</option>
                  </select>
                  <input
                    type="text"
                    value={checksumHex}
                    onChange={(e) => setChecksumHex(e.target.value)}
                    placeholder={t.modal.checksumPlaceholder}
                    className={`${inputClass} flex-1 font-mono`}
                  />
                </div>
              </div>

              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <div>
                  <label className="mb-1 block text-xs font-medium text-[var(--text-secondary)]">
                    {t.modal.referrerLabel}
                  </label>
                  <input
                    type="url"
                    value={referrer}
                    onChange={(e) => setReferrer(e.target.value)}
                    placeholder="https://example.com/page"
                    className={`${inputClass} font-mono`}
                  />
                </div>
                <div>
                  <label className="mb-1 block text-xs font-medium text-[var(--text-secondary)]">
                    Custom Headers (<code>Key: Value</code> per line)
                  </label>
                  <textarea
                    rows={2}
                    value={customHeadersText}
                    onChange={(e) => setCustomHeadersText(e.target.value)}
                    placeholder="Cookie: session=abc&#10;Referer: https://example.com"
                    className={`${inputClass} font-mono text-[11px]`}
                  />
                </div>
              </div>

              {error && <ErrorBox msg={error} />}

              <div className="flex justify-end gap-2 border-t border-[var(--border)] pt-3">
                <button
                  type="button"
                  onClick={onClose}
                  className={secondaryBtnClass}
                >
                  {t.actions.cancel}
                </button>
                <button
                  type="submit"
                  disabled={submitting || !url.trim()}
                  className={primaryBtnClass}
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
                <div className="flex items-center justify-between gap-3 rounded-md border border-[var(--warn-border)] bg-[var(--warn-soft)] p-3 text-xs text-[var(--warn)]">
                  <div>
                    <div className="font-semibold">
                      Enable 1,000+ Video Sites (YouTube, TikTok, IG, X, Vimeo)
                    </div>
                    <div className="mt-0.5 text-[11px] opacity-85">
                      Download official <code>yt-dlp.exe</code> into Vayulyn's private bin folder in 1 click.
                    </div>
                  </div>
                  <button
                    type="button"
                    disabled={installingYtdlp}
                    onClick={handleInstallYtdlp}
                    className={primaryBtnClass}
                  >
                    {installingYtdlp ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Download className="h-3.5 w-3.5" />
                    )}
                    {installingYtdlp ? "Installing..." : "Install yt-dlp"}
                  </button>
                </div>
              )}

              <div>
                <label className="mb-1 block text-xs font-medium text-[var(--text-secondary)]">
                  Video / Playlist / Audio Page URL (1,000+ sites)
                </label>
                <div className="flex gap-2">
                  <input
                    type="url"
                    required
                    value={mediaUrl}
                    onChange={(e) => setMediaUrl(e.target.value)}
                    placeholder="https://www.youtube.com/watch?v=... or playlist URL"
                    className={`${inputClass} flex-1 font-mono`}
                  />
                  <button
                    type="button"
                    disabled={
                      probing || !mediaUrl.trim() || !sidecars?.ytdlp_available
                    }
                    onClick={handleProbeMedia}
                    className={secondaryBtnClass}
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
                <div className="space-y-3 rounded-md border border-[var(--border)] bg-[var(--bg-chrome)] p-3.5">
                  <div>
                    <div className="text-sm font-semibold text-[var(--text-primary)]">
                      {mediaInfo.title}
                    </div>
                    <div className="tabular-nums mt-0.5 text-xs text-[var(--text-muted)]">
                      {mediaInfo.uploader ?? "Unknown channel"}
                      {mediaInfo.duration_secs
                        ? ` · ${formatDuration(mediaInfo.duration_secs)}`
                        : ""}
                      {playlistEntries.length > 0
                        ? ` · Playlist (${playlistEntries.length} items)`
                        : ""}
                    </div>
                  </div>

                  {/* Selective Playlist Checklist */}
                  {playlistEntries.length > 0 && (
                    <div className="space-y-2 rounded-md border border-[var(--border)] bg-[var(--bg-surface)] p-2.5">
                      <div className="flex items-center justify-between text-xs">
                        <span className="inline-flex items-center gap-1.5 font-semibold text-[var(--text-primary)]">
                          <ListChecks className="h-3.5 w-3.5 text-[var(--accent)]" />
                          Playlist Items ({selectedPlaylistUrls.size} /{" "}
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
                            className="font-medium text-[var(--accent)] hover:underline"
                          >
                            Select All
                          </button>
                          <button
                            type="button"
                            onClick={() => setSelectedPlaylistUrls(new Set())}
                            className="text-[var(--text-muted)] hover:underline"
                          >
                            None
                          </button>
                        </div>
                      </div>
                      <div className="max-h-36 divide-y divide-[var(--border)] overflow-y-auto rounded border border-[var(--border)]">
                        {playlistEntries.map((entry) => (
                          <label
                            key={entry.url}
                            className="flex cursor-pointer items-center justify-between gap-2 px-2.5 py-1.5 text-xs hover:bg-[var(--bg-hover)]"
                          >
                            <div className="flex min-w-0 items-center gap-2">
                              <input
                                type="checkbox"
                                checked={selectedPlaylistUrls.has(entry.url)}
                                onChange={() => togglePlaylistUrl(entry.url)}
                                className="accent-[var(--accent)]"
                              />
                              <span className="tabular-nums font-mono text-[10px] text-[var(--text-muted)]">
                                #{entry.index}
                              </span>
                              <span className="truncate text-[var(--text-primary)]">
                                {entry.title}
                              </span>
                            </div>
                            {entry.duration_secs ? (
                              <span className="tabular-nums shrink-0 font-mono text-[10px] text-[var(--text-muted)]">
                                {formatDuration(entry.duration_secs)}
                              </span>
                            ) : null}
                          </label>
                        ))}
                      </div>
                    </div>
                  )}

                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <label className="inline-flex cursor-pointer items-center gap-1.5 text-xs font-medium text-[var(--text-primary)]">
                      <input
                        type="checkbox"
                        checked={audioOnly}
                        onChange={(e) => setAudioOnly(e.target.checked)}
                        className="accent-[var(--accent)]"
                      />
                      <Music className="h-3.5 w-3.5 text-[var(--text-secondary)]" />
                      {sidecars?.ffmpeg_available
                        ? "Extract Audio Only (MP3)"
                        : "Extract Audio Only (M4A)"}
                    </label>
                    {sidecars && !sidecars.ffmpeg_available && (
                      <button
                        type="button"
                        disabled={installingFfmpeg}
                        onClick={() => void handleInstallFfmpeg()}
                        className="inline-flex items-center gap-1 rounded-md border border-[var(--warn-border)] bg-[var(--warn-soft)] px-2.5 py-1 text-[11px] font-medium text-[var(--warn)] hover:brightness-95 disabled:opacity-50"
                      >
                        {installingFfmpeg ? (
                          <Loader2 className="h-3 w-3 animate-spin" />
                        ) : (
                          <Download className="h-3 w-3" />
                        )}
                        {installingFfmpeg
                          ? "Installing FFmpeg..."
                          : "1-Click Install FFmpeg (1080p/4K MP4 Merge)"}
                      </button>
                    )}
                  </div>

                  {!audioOnly && (
                    <div>
                      <label className="mb-1 block text-xs font-medium text-[var(--text-secondary)]">
                        Quality / Stream Selection
                      </label>
                      <select
                        value={selectedFormat}
                        onChange={(e) => setSelectedFormat(e.target.value)}
                        className={inputClass}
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
                              [{f.format_id}] {kindTag} · {f.resolution} ({f.ext}){" "}
                              {f.note}{" "}
                              {f.filesize ? `— ${formatBytes(f.filesize)}` : ""}
                            </option>
                          );
                        })}
                      </select>
                    </div>
                  )}

                  {/* Partial Clip Range */}
                  <div className="rounded-md border border-[var(--border)] bg-[var(--bg-surface)] p-2.5">
                    <div className="mb-1.5 flex items-center gap-1.5 text-xs font-medium text-[var(--text-secondary)]">
                      <Scissors className="h-3.5 w-3.5 text-[var(--text-muted)]" />
                      Partial Clip Time Range (optional)
                    </div>
                    <div className="grid grid-cols-2 gap-2">
                      <input
                        type="text"
                        value={clipStart}
                        onChange={(e) => setClipStart(e.target.value)}
                        placeholder="Start (e.g. 00:30)"
                        className={`${inputClass} font-mono`}
                      />
                      <input
                        type="text"
                        value={clipEnd}
                        onChange={(e) => setClipEnd(e.target.value)}
                        placeholder="End (e.g. 02:15)"
                        className={`${inputClass} font-mono`}
                      />
                    </div>
                  </div>
                </div>
              )}

              <div>
                <label className="mb-1 block text-xs font-medium text-[var(--text-secondary)]">
                  {t.modal.saveDirLabel}
                </label>
                <input
                  type="text"
                  value={saveDir}
                  onChange={(e) => setSaveDir(e.target.value)}
                  className={`${inputClass} font-mono`}
                />
              </div>

              {error && <ErrorBox msg={error} />}

              <div className="flex justify-end gap-2 border-t border-[var(--border)] pt-3">
                <button
                  type="button"
                  onClick={onClose}
                  className={secondaryBtnClass}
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
                  className={primaryBtnClass}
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
            <div className="space-y-3">
              <div>
                <label className="mb-1 block text-xs font-medium text-[var(--text-secondary)]">
                  Paste raw HTML (<code>&lt;div&gt;&lt;a href="...#part01.rar"&gt;</code>), JSON, Markdown, clipboard text, or IDM patterns (<code>part_[01..10].zip</code>)
                </label>
                <textarea
                  rows={3}
                  value={batchText}
                  onChange={(e) => setBatchText(e.target.value)}
                  onPaste={(e) => {
                    const pasted = e.clipboardData.getData("text");
                    if (pasted && pasted.includes("http")) {
                      setTimeout(() => void handleParseBatch(pasted), 60);
                    }
                  }}
                  placeholder='<a href="https://host.example/id#Archive.part01.rar">Archive.part01.rar</a>'
                  className={`${inputClass} font-mono text-[11px]`}
                />
              </div>

              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex flex-wrap items-center gap-3">
                  <label className="inline-flex cursor-pointer items-center gap-1.5 text-xs text-[var(--text-secondary)]">
                    <input
                      type="checkbox"
                      checked={batchResolveHosters}
                      onChange={(e) => setBatchResolveHosters(e.target.checked)}
                      className="accent-[var(--accent)]"
                    />
                    Auto-Resolve File Hoster Pages
                  </label>
                  <label className="inline-flex cursor-pointer items-center gap-1.5 text-xs text-[var(--text-secondary)]">
                    <input
                      type="checkbox"
                      checked={startBatchNow}
                      onChange={(e) => setStartBatchNow(e.target.checked)}
                      className="accent-[var(--accent)]"
                    />
                    Start Queue Immediately
                  </label>
                </div>
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => void handleParseBatch()}
                    disabled={!batchText.trim()}
                    className={secondaryBtnClass}
                  >
                    Deep Parse HTML / Links
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleVerifyAllBatch()}
                    disabled={verifyingBatch || visibleBatchLinks.length === 0}
                    className="inline-flex items-center gap-1.5 rounded-md border border-[var(--success-border)] bg-[var(--success-soft)] px-3 py-1.5 text-xs font-medium text-[var(--success)] hover:brightness-95 disabled:opacity-50"
                  >
                    {verifyingBatch ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <ShieldCheck className="h-3.5 w-3.5" />
                    )}
                    {verifyingBatch
                      ? "Resolving & Verifying..."
                      : `Verify & Validate (${visibleBatchLinks.length})`}
                  </button>
                </div>
              </div>

              {/* Complete Batch Queue & Concurrency Settings Panel */}
              <div className="grid grid-cols-2 gap-2.5 rounded-md border border-[var(--border)] bg-[var(--bg-chrome)] p-3 sm:grid-cols-3 lg:grid-cols-6">
                <div className="col-span-2">
                  <label className="mb-1 block text-[10px] font-semibold uppercase tracking-wide text-[var(--text-muted)]">
                    Package Subfolder (auto-grouped)
                  </label>
                  <input
                    type="text"
                    value={packageSubfolder}
                    onChange={(e) => setPackageSubfolder(e.target.value)}
                    placeholder="(optional, e.g. Game_Pack)"
                    className={`${inputClass} font-mono text-[11px]`}
                  />
                </div>
                <div>
                  <label className="mb-1 block text-[10px] font-semibold uppercase tracking-wide text-[var(--text-muted)]">
                    Max Concurrent
                  </label>
                  <input
                    type="number"
                    min={1}
                    max={16}
                    value={batchMaxConcurrent}
                    onChange={(e) =>
                      setBatchMaxConcurrent(
                        Math.max(1, Math.min(16, Number(e.target.value) || 1))
                      )
                    }
                    className={`${inputClass} tabular-nums font-mono`}
                    title="Maximum simultaneous active file downloads (applied live)"
                  />
                </div>
                <div>
                  <label className="mb-1 block text-[10px] font-semibold uppercase tracking-wide text-[var(--text-muted)]">
                    Conns / File
                  </label>
                  <input
                    type="number"
                    min={1}
                    max={32}
                    value={batchConnsPerFile}
                    onChange={(e) =>
                      setBatchConnsPerFile(
                        Math.max(1, Math.min(32, Number(e.target.value) || 1))
                      )
                    }
                    className={`${inputClass} tabular-nums font-mono`}
                  />
                </div>
                <div>
                  <label className="mb-1 block text-[10px] font-semibold uppercase tracking-wide text-[var(--text-muted)]">
                    Cap / File (KiB/s)
                  </label>
                  <input
                    type="number"
                    min={0}
                    value={batchSpeedCapKib}
                    onChange={(e) => setBatchSpeedCapKib(e.target.value)}
                    placeholder="0 = max"
                    className={`${inputClass} tabular-nums font-mono`}
                  />
                </div>
                <div>
                  <label className="mb-1 block text-[10px] font-semibold uppercase tracking-wide text-[var(--text-muted)]">
                    If File Exists
                  </label>
                  <select
                    value={batchDuplicatePolicy}
                    onChange={(e) =>
                      setBatchDuplicatePolicy(e.target.value as DuplicatePolicy)
                    }
                    className={inputClass}
                  >
                    <option value="skip">Skip Existing</option>
                    <option value="rename">Auto-Rename</option>
                    <option value="overwrite">Overwrite</option>
                  </select>
                </div>
              </div>

              {grabbedLinks.length > 0 && (
                <div className="space-y-2 rounded-md border border-[var(--border)] bg-[var(--bg-chrome)] p-3">
                  {/* CAPTCHA / Browser Verification Assistant Banner */}
                  {captchaLinks.length > 0 && (
                    <div className="rounded-md border border-[var(--warn-border)] bg-[var(--warn-soft)] p-2.5 text-[11px] text-[var(--warn)]">
                      <div className="flex flex-wrap items-start justify-between gap-2">
                        <div className="min-w-0 flex-1">
                          <div className="font-semibold">
                            {captchaLinks.length} link(s) require browser verification (CAPTCHA / Cloudflare)
                          </div>
                          <div className="mt-0.5 leading-relaxed opacity-90">
                            1. Open 1 link in your browser &amp; pass verification. 2. Click{" "}
                            <strong>Sync Site Session</strong> in the Vayulyn Extension (or paste Cookie below). 3. Click{" "}
                            <strong>Re-Verify CAPTCHA Links</strong>.
                          </div>
                        </div>
                        <div className="flex shrink-0 items-center gap-1.5">
                          <button
                            type="button"
                            onClick={() =>
                              void api
                                .openUrlInBrowser(captchaLinks[0].url)
                                .catch((e) => setError(String(e)))
                            }
                            className="inline-flex items-center gap-1 rounded border border-[var(--warn-border)] bg-[var(--bg-surface)] px-2 py-1 text-[10px] font-semibold text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
                          >
                            <ExternalLink className="h-3 w-3" />
                            Open in Browser
                          </button>
                          <button
                            type="button"
                            disabled={verifyingBatch}
                            onClick={() => void handleReverifyCaptcha()}
                            className="inline-flex items-center gap-1 rounded bg-[var(--btn-primary-bg)] px-2 py-1 text-[10px] font-semibold text-[var(--btn-primary-fg)] hover:bg-[var(--btn-primary-hover)] disabled:opacity-50"
                          >
                            <RefreshCw
                              className={`h-3 w-3 ${verifyingBatch ? "animate-spin" : ""}`}
                            />
                            Re-Verify ({captchaLinks.length})
                          </button>
                        </div>
                      </div>
                    </div>
                  )}

                  {/* Collapsible Browser Session / Cookie Sync Panel */}
                  <div className="rounded border border-[var(--border)] bg-[var(--bg-surface)]">
                    <button
                      type="button"
                      onClick={() => setShowSessionPanel((s) => !s)}
                      className="flex w-full items-center justify-between px-2.5 py-1.5 text-[10px] font-semibold text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
                    >
                      <span className="inline-flex items-center gap-1.5">
                        <Cookie className="h-3 w-3 text-[var(--text-muted)]" />
                        Browser Session / Cookies
                        {domainSessions.length > 0 && (
                          <span className="rounded bg-[var(--success-soft)] px-1.5 py-0.5 text-[9px] font-semibold text-[var(--success)]">
                            {domainSessions.length} synced
                          </span>
                        )}
                      </span>
                      <span className="text-[10px] text-[var(--text-muted)]">
                        {showSessionPanel ? "Hide" : "Configure"}
                      </span>
                    </button>
                    {showSessionPanel && (
                      <div className="space-y-2 border-t border-[var(--border)] p-2.5 text-[11px]">
                        {domainSessions.length > 0 && (
                          <div className="flex flex-wrap gap-1">
                            {domainSessions.map((sess) => (
                              <span
                                key={sess.host}
                                className="inline-flex items-center gap-1 rounded border border-[var(--success-border)] bg-[var(--success-soft)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--success)]"
                              >
                                <CheckCircle2 className="h-2.5 w-2.5" />
                                {sess.host}
                                <button
                                  type="button"
                                  onClick={() =>
                                    void api
                                      .removeDomainSession(sess.host)
                                      .then(setDomainSessions)
                                  }
                                  className="ml-0.5 opacity-70 hover:opacity-100"
                                  title={`Clear session for ${sess.host}`}
                                >
                                  <X className="h-2.5 w-2.5" />
                                </button>
                              </span>
                            ))}
                          </div>
                        )}
                        <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                          <input
                            type="text"
                            value={manualCookie}
                            onChange={(e) => setManualCookie(e.target.value)}
                            placeholder="Cookie: cf_clearance=...; session=..."
                            className={`${inputClass} font-mono text-[10px]`}
                          />
                          <div className="flex gap-1.5">
                            <input
                              type="text"
                              value={manualUserAgent}
                              onChange={(e) => setManualUserAgent(e.target.value)}
                              placeholder="User-Agent (optional, match browser)"
                              className={`${inputClass} flex-1 font-mono text-[10px]`}
                            />
                            <button
                              type="button"
                              disabled={savingSession || !primaryBatchHost}
                              onClick={() => void handleSaveManualSession()}
                              className="shrink-0 rounded-md border border-[var(--border-strong)] bg-[var(--bg-chrome)] px-2.5 py-1 text-[10px] font-semibold text-[var(--text-primary)] hover:bg-[var(--bg-subtle)] disabled:opacity-50"
                            >
                              {savingSession ? "Saving..." : "Apply"}
                            </button>
                          </div>
                        </div>
                      </div>
                    )}
                  </div>

                  {/* Category / Core vs Optional Filter Pills + Search + Part Range */}
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex flex-wrap gap-1">
                      {(
                        [
                          ["downloadable", `Downloadable (${coreCount + optionalCount})`],
                          ...(coreCount > 0 ? [["core", `Core Parts (${coreCount})`]] : []),
                          ...(optionalCount > 0
                            ? [["optional", `Optional (${optionalCount})`]]
                            : []),
                          ["all", `All (${grabbedLinks.length})`],
                          ["archives", "Archives"],
                          ["videos", "Videos"],
                          ["programs", "Programs"],
                          ["documents", "Documents"],
                        ] as [BatchFilter, string][]
                      ).map(([flt, label]) => (
                        <button
                          key={flt}
                          type="button"
                          onClick={() => setBatchFilter(flt)}
                          className={`rounded px-2 py-0.5 text-[10px] font-semibold transition-colors ${
                            batchFilter === flt
                              ? "bg-[var(--btn-primary-bg)] text-[var(--btn-primary-fg)]"
                              : "bg-[var(--bg-surface)] text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
                          }`}
                        >
                          {label}
                        </button>
                      ))}
                    </div>

                    <input
                      type="text"
                      value={batchSearch}
                      onChange={(e) => setBatchSearch(e.target.value)}
                      placeholder="Filter filename (e.g. part, japanese)..."
                      className="w-48 rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 py-0.5 text-[11px] text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
                    />
                  </div>

                  {/* Quick Select Bar + Part Range Selector */}
                  <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
                    <div className="flex flex-wrap items-center gap-2">
                      {coreCount > 0 && optionalCount > 0 && (
                        <>
                          <button
                            type="button"
                            onClick={() =>
                              setSelectedBatchUrls(
                                new Set(
                                  grabbedLinks
                                    .filter((l) => l.likely_downloadable && !l.is_optional)
                                    .map((l) => l.url)
                                )
                              )
                            }
                            className="font-semibold text-[var(--accent)] hover:underline"
                          >
                            Core Only ({coreCount})
                          </button>
                          <button
                            type="button"
                            onClick={() =>
                              setSelectedBatchUrls(
                                new Set(
                                  grabbedLinks
                                    .filter((l) => l.likely_downloadable)
                                    .map((l) => l.url)
                                )
                              )
                            }
                            className="font-medium text-[var(--text-secondary)] hover:underline"
                          >
                            Core + Optional ({coreCount + optionalCount})
                          </button>
                        </>
                      )}
                      <button
                        type="button"
                        onClick={() =>
                          setSelectedBatchUrls(
                            new Set(visibleBatchLinks.map((l) => l.url))
                          )
                        }
                        className="font-medium text-[var(--accent)] hover:underline"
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
                        className="font-medium text-[var(--success)] hover:underline"
                      >
                        Online Only
                      </button>
                      <button
                        type="button"
                        onClick={() => setSelectedBatchUrls(new Set())}
                        className="text-[var(--text-muted)] hover:underline"
                      >
                        Clear
                      </button>
                    </div>

                    {grabbedLinks.some((l) => l.part_number !== null && l.part_number !== undefined) && (
                      <div className="flex items-center gap-1">
                        <span className="text-[10px] text-[var(--text-muted)]">
                          Parts:
                        </span>
                        <input
                          type="number"
                          min={1}
                          value={partRangeFrom}
                          onChange={(e) => setPartRangeFrom(e.target.value)}
                          placeholder="1"
                          className="tabular-nums w-12 rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
                        />
                        <span className="text-[10px] text-[var(--text-muted)]">–</span>
                        <input
                          type="number"
                          min={1}
                          value={partRangeTo}
                          onChange={(e) => setPartRangeTo(e.target.value)}
                          placeholder="20"
                          className="tabular-nums w-12 rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
                        />
                        <button
                          type="button"
                          onClick={handleSelectPartRange}
                          className="rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-1.5 py-0.5 text-[10px] font-medium text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
                        >
                          Pick
                        </button>
                      </div>
                    )}
                  </div>

                  <div className="max-h-52 overflow-y-auto rounded border border-[var(--border)] bg-[var(--bg-surface)]">
                    <table className="w-full text-left text-[11px]">
                      <thead className="sticky top-0 border-b border-[var(--border)] bg-[var(--bg-chrome)] text-[10px] font-semibold uppercase tracking-wide text-[var(--text-muted)]">
                        <tr>
                          <th className="w-7 px-2 py-1.5"></th>
                          <th className="px-2 py-1.5">Filename / URL</th>
                          <th className="px-2 py-1.5">Tag</th>
                          <th className="px-2 py-1.5">Size</th>
                          <th className="px-2 py-1.5">Status</th>
                        </tr>
                      </thead>
                      <tbody className="divide-y divide-[var(--border)]">
                        {visibleBatchLinks.map((item) => {
                          const v = verifiedMap[item.url];
                          const checked = selectedBatchUrls.has(item.url);
                          const displayName = v?.filename || item.guessed_filename;
                          const displayCat = v?.category || item.category;
                          return (
                            <tr
                              key={item.url}
                              onClick={() => toggleBatchUrl(item.url)}
                              className={`cursor-pointer transition-colors ${
                                checked
                                  ? "bg-[var(--bg-selected)]"
                                  : "hover:bg-[var(--bg-hover)]"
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
                                  className="accent-[var(--accent)]"
                                />
                              </td>
                              <td className="max-w-[280px] px-2 py-1.5">
                                <div className="truncate font-medium text-[var(--text-primary)]">
                                  {displayName}
                                </div>
                                <div className="truncate font-mono text-[10px] text-[var(--text-muted)]">
                                  {item.url}
                                </div>
                              </td>
                              <td className="px-2 py-1.5">
                                <div className="flex flex-wrap items-center gap-1">
                                  {item.part_number ? (
                                    <span className="tabular-nums rounded border border-[var(--accent-border)] bg-[var(--accent-soft)] px-1.5 py-0.5 font-mono text-[10px] font-semibold text-[var(--accent)]">
                                      P{String(item.part_number).padStart(2, "0")}
                                    </span>
                                  ) : item.is_optional ? (
                                    <span className="rounded border border-[var(--warn-border)] bg-[var(--warn-soft)] px-1.5 py-0.5 text-[10px] font-semibold text-[var(--warn)]">
                                      Optional
                                    </span>
                                  ) : (
                                    <span className="rounded border border-[var(--border)] bg-[var(--bg-chrome)] px-1.5 py-0.5 text-[10px] capitalize text-[var(--text-secondary)]">
                                      {displayCat}
                                    </span>
                                  )}
                                </div>
                              </td>
                              <td className="tabular-nums px-2 py-1.5 font-mono text-[var(--text-secondary)]">
                                {v ? formatBytes(v.content_length) : "—"}
                              </td>
                              <td className="px-2 py-1.5">
                                {v ? (
                                  v.online ? (
                                    <span className="inline-flex items-center gap-1 rounded border border-[var(--success-border)] bg-[var(--success-soft)] px-1.5 py-0.5 text-[10px] font-semibold text-[var(--success)]">
                                      <CheckCircle2 className="h-3 w-3" />
                                      {v.was_resolved ? "Resolved" : "Online"}
                                      {v.supports_range && (
                                        <Zap className="h-2.5 w-2.5 text-[var(--accent)]" />
                                      )}
                                    </span>
                                  ) : v.needs_browser ? (
                                    <button
                                      type="button"
                                      onClick={(e) => {
                                        e.stopPropagation();
                                        void api
                                          .openUrlInBrowser(item.url)
                                          .catch((err) => setError(String(err)));
                                      }}
                                      className="inline-flex items-center gap-1 rounded border border-[var(--warn-border)] bg-[var(--warn-soft)] px-1.5 py-0.5 text-[10px] font-semibold text-[var(--warn)] hover:opacity-85"
                                      title="Click to open in browser and complete verification"
                                    >
                                      CAPTCHA
                                      <ExternalLink className="h-2.5 w-2.5" />
                                    </button>
                                  ) : (
                                    <span
                                      className="inline-flex items-center gap-1 rounded border border-[var(--danger-border)] bg-[var(--danger-soft)] px-1.5 py-0.5 text-[10px] font-semibold text-[var(--danger)]"
                                      title={v.error ?? "Unreachable"}
                                    >
                                      <XCircle className="h-3 w-3" />
                                      Offline
                                    </span>
                                  )
                                ) : item.likely_downloadable ? (
                                  <span className="text-[10px] text-[var(--text-muted)]">
                                    Ready
                                  </span>
                                ) : (
                                  <span className="text-[10px] text-[var(--warn)]">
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

                  <div className="tabular-nums flex flex-wrap items-center justify-between gap-2 text-[11px] text-[var(--text-secondary)]">
                    <span>
                      Selected:{" "}
                      <strong className="text-[var(--text-primary)]">
                        {selectedBatchUrls.size}
                      </strong>{" "}
                      / {grabbedLinks.length} links · Dest:{" "}
                      <code className="text-[10px]">
                        {packageSubfolder.trim()
                          ? `${saveDir}\\${packageSubfolder.trim()}`
                          : saveDir}
                      </code>
                    </span>
                    {selectedBatchTotalBytes > 0 && (
                      <span
                        className="font-mono font-semibold"
                        style={{
                          color:
                            diskSpace &&
                            diskSpace.available_bytes <
                              selectedBatchTotalBytes + 100 * 1024 * 1024
                              ? "var(--danger)"
                              : "var(--success)",
                        }}
                      >
                        Verified Total: {formatBytes(selectedBatchTotalBytes)}
                        {diskSpace
                          ? ` / ${formatBytes(diskSpace.available_bytes)} free`
                          : ""}
                      </span>
                    )}
                    {selectedBatchTotalBytes === 0 && diskSpace && (
                      <span className="font-mono text-[10px] text-[var(--text-muted)]">
                        Disk free: {formatBytes(diskSpace.available_bytes)} ({diskSpace.path})
                      </span>
                    )}
                  </div>
                </div>
              )}

              {error && <ErrorBox msg={error} />}

              <div className="flex justify-end gap-2 border-t border-[var(--border)] pt-3">
                <button
                  type="button"
                  onClick={onClose}
                  className={secondaryBtnClass}
                >
                  {t.actions.cancel}
                </button>
                <button
                  type="button"
                  onClick={handleQueueBatch}
                  disabled={submitting || selectedBatchUrls.size === 0}
                  className={primaryBtnClass}
                >
                  {submitting && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                  Queue {selectedBatchUrls.size} Download(s) (Max {batchMaxConcurrent} Parallel)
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
  <div className="rounded-md border border-[var(--danger-border)] bg-[var(--danger-soft)] px-3 py-2 text-xs text-[var(--danger)]">
    {msg}
  </div>
);
