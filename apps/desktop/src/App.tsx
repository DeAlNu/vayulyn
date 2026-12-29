import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  Activity,
  AlertTriangle,
  Archive,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  ClipboardCopy,
  ClipboardPaste,
  Clock,
  Copy,
  Cpu,
  Download,
  ExternalLink,
  File,
  FileArchive,
  FileText,
  Film,
  FolderOpen,
  Globe,
  Moon,
  Pause,
  Play,
  Plus,
  Power,
  RefreshCw,
  Search,
  Settings,
  ShieldCheck,
  Sun,
  Terminal,
  Trash2,
  Waves,
  WifiOff,
} from "lucide-react";
import {
  api,
  formatBytes,
  formatDuration,
  formatEta,
  formatTimestamp,
} from "./api";
import { AddDownloadModal } from "./components/AddDownloadModal";
import { InterceptQueueModal } from "./components/InterceptQueueModal";
import { RefreshLinkModal } from "./components/RefreshLinkModal";
import { SegmentBar } from "./components/SegmentBar";
import { SettingsModal } from "./components/SettingsModal";
import { SpeedSparkline } from "./components/SpeedSparkline";
import { translateError } from "./errorDiagnostics";
import { translations, type Locale } from "./i18n";
import type {
  AddDownloadPayload,
  DownloadEvent,
  DownloadProgress,
  DownloadRecord,
  EngineInfo,
  EngineSettingsPayload,
  InterceptItem,
  LogEntry,
  LogLevel,
  Segment,
  SystemHealthStatus,
} from "./types";

type CategoryKey =
  | "all"
  | "active"
  | "completed"
  | "paused"
  | "video"
  | "archive"
  | "program"
  | "document";

type SortKey = "newest" | "name" | "size" | "progress";

function classifyExt(filename: string): CategoryKey | null {
  const ext = filename.split(".").pop()?.toLowerCase() ?? "";
  if (["mp4", "mkv", "webm", "mov", "avi", "m3u8", "ts"].includes(ext))
    return "video";
  if (["zip", "rar", "7z", "tar", "gz", "xz", "zst"].includes(ext))
    return "archive";
  if (
    ["exe", "msi", "apk", "appimage", "deb", "rpm", "iso", "dmg"].includes(ext)
  )
    return "program";
  if (
    [
      "pdf",
      "doc",
      "docx",
      "xls",
      "xlsx",
      "ppt",
      "pptx",
      "epub",
      "txt",
      "md",
    ].includes(ext)
  )
    return "document";
  return null;
}

function FileTypeIcon({ filename }: { filename: string }) {
  const cat = classifyExt(filename);
  const cls = "h-4 w-4 text-[var(--text-secondary)]";
  if (cat === "video") return <Film className={cls} />;
  if (cat === "archive") return <Archive className={cls} />;
  if (cat === "program") return <Cpu className={cls} />;
  if (cat === "document") return <FileText className={cls} />;
  return <File className={cls} />;
}

export default function App() {
  const [locale, setLocale] = useState<Locale>("en");
  // Default to calm, paper-white Light Mode (persisted in localStorage)
  const [darkMode, setDarkMode] = useState<boolean>(() => {
    try {
      return localStorage.getItem("vayulyn-theme") === "dark";
    } catch {
      return false;
    }
  });
  const [engineInfo, setEngineInfo] = useState<EngineInfo | null>(null);
  const [downloads, setDownloads] = useState<DownloadRecord[]>([]);
  const [liveProgress, setLiveProgress] = useState<
    Record<string, DownloadProgress>
  >({});
  const [speedHistory, setSpeedHistory] = useState<Record<string, number[]>>(
    {}
  );
  const [rawSpeedHistory, setRawSpeedHistory] = useState<
    Record<string, number[]>
  >({});
  const [globalSpeedHistory, setGlobalSpeedHistory] = useState<number[]>([]);
  const [savedSegments, setSavedSegments] = useState<Record<string, Segment[]>>(
    {}
  );
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const lastClickedIdxRef = useRef<number | null>(null);
  const [interceptQueue, setInterceptQueue] = useState<InterceptItem[]>([]);
  const [contextMenu, setContextMenu] = useState<{
    x: number;
    y: number;
    record: DownloadRecord;
  } | null>(null);
  const [bulkDeleteOpen, setBulkDeleteOpen] = useState(false);
  const [bulkDeleteWithFiles, setBulkDeleteWithFiles] = useState(false);
  const [chartMode, setChartMode] = useState<"auto" | "global" | "selected">(
    "auto"
  );
  const engineInfoRef = useRef<EngineInfo | null>(null);
  const liveSpeedRef = useRef(0);
  const [category, setCategory] = useState<CategoryKey>("all");
  const [sortBy, setSortBy] = useState<SortKey>("newest");
  const [search, setSearch] = useState("");
  const searchRef = useRef<HTMLInputElement>(null);

  const [showAdd, setShowAdd] = useState(false);
  const [addInitialTab, setAddInitialTab] = useState<
    "direct" | "media" | "batch"
  >("direct");
  const [addInitialUrl, setAddInitialUrl] = useState("");
  const [addInitialFilename, setAddInitialFilename] = useState("");
  const [addInitialReferrer, setAddInitialReferrer] = useState("");
  const [addInitialHeaders, setAddInitialHeaders] = useState<
    Record<string, string> | undefined
  >(undefined);
  const [addInitialBatchText, setAddInitialBatchText] = useState("");
  const [addAutoProbe, setAddAutoProbe] = useState(false);
  const [addModalKey, setAddModalKey] = useState(0);
  const [showSettings, setShowSettings] = useState(false);
  const [refreshTarget, setRefreshTarget] = useState<DownloadRecord | null>(
    null
  );
  const [scheduledTime, setScheduledTime] = useState("");
  const [inspectorOpen, setInspectorOpen] = useState(true);
  const [inspectorTab, setInspectorTab] = useState<
    "telemetry" | "segments" | "graph" | "logs"
  >("telemetry");
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [logLevelFilter, setLogLevelFilter] = useState<"ALL" | LogLevel>("ALL");
  const [logSearch, setLogSearch] = useState("");
  const [toast, setToast] = useState<string | null>(null);
  const [systemHealth, setSystemHealth] = useState<SystemHealthStatus>({
    online: true,
    wake_lock_active: false,
    pending_auto_retries: 0,
  });
  const [deleteTarget, setDeleteTarget] = useState<DownloadRecord | null>(null);
  const [deleteWithFile, setDeleteWithFile] = useState(false);
  const [closeConfirmCount, setCloseConfirmCount] = useState<number | null>(
    null
  );

  const t = translations[locale];

  const notify = (msg: string) => {
    setToast(msg);
    setTimeout(() => setToast((cur) => (cur === msg ? null : cur)), 4200);
  };

  useEffect(() => {
    document.documentElement.classList.toggle("dark", darkMode);
    try {
      localStorage.setItem("vayulyn-theme", darkMode ? "dark" : "light");
    } catch {
      // ignore storage errors
    }
  }, [darkMode]);

  useEffect(() => {
    engineInfoRef.current = engineInfo;
  }, [engineInfo]);

  // Continuous 500ms global throughput sampler so the Speed Graph is ALWAYS alive from second 0.
  useEffect(() => {
    const timer = setInterval(() => {
      const spd = liveSpeedRef.current;
      setGlobalSpeedHistory((prev) => {
        if (spd === 0 && prev.length === 0) return prev;
        return [...prev.slice(-119), spd];
      });
    }, 500);
    return () => clearInterval(timer);
  }, []);

  // Dismiss row context menu on outside click
  useEffect(() => {
    if (!contextMenu) return;
    const dismiss = () => setContextMenu(null);
    window.addEventListener("click", dismiss);
    return () => window.removeEventListener("click", dismiss);
  }, [contextMenu]);

  // Queue Scheduler ticker
  useEffect(() => {
    if (!scheduledTime) return;
    const timer = setInterval(() => {
      const now = new Date();
      const hh = String(now.getHours()).padStart(2, "0");
      const mm = String(now.getMinutes()).padStart(2, "0");
      if (`${hh}:${mm}` === scheduledTime) {
        setScheduledTime("");
        void api
          .startAllQueued()
          .then((count) => {
            notify(`Scheduler triggered: started ${count} queued download(s).`);
          })
          .catch((err) => notify(`Scheduler resume failed: ${String(err)}`));
      }
    }, 15_000);
    return () => clearInterval(timer);
  }, [scheduledTime]);

  // Global keyboard shortcuts (Ctrl+N, Ctrl+K, Esc)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const tag = (e.target as HTMLElement | null)?.tagName;
      const inEditable =
        tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT";

      if (e.key === "Escape") {
        setShowAdd(false);
        setShowSettings(false);
        setRefreshTarget(null);
        setDeleteTarget(null);
        setCloseConfirmCount(null);
        setContextMenu(null);
        setBulkDeleteOpen(false);
        setSelectedIds(new Set());
        return;
      }
      if (!inEditable && (e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a") {
        e.preventDefault();
        setSelectedIds(new Set(downloads.map((d) => d.id)));
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "n") {
        e.preventDefault();
        setAddInitialTab("direct");
        setAddInitialUrl("");
        setAddInitialFilename("");
        setAddInitialReferrer("");
        setAddInitialHeaders(undefined);
        setAddInitialBatchText("");
        setAddAutoProbe(false);
        setAddModalKey((k) => k + 1);
        setShowAdd(true);
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        searchRef.current?.focus();
        return;
      }
      if (
        !inEditable &&
        !showAdd &&
        !showSettings &&
        !refreshTarget &&
        (e.ctrlKey || e.metaKey) &&
        e.key.toLowerCase() === "v"
      ) {
        e.preventDefault();
        void handlePasteClipboard();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [showAdd, showSettings, refreshTarget]);

  useEffect(() => {
    let mounted = true;
    const bootstrap = async () => {
      try {
        const [info, list, recentLogs, health] = await Promise.all([
          api.getEngineInfo(),
          api.listDownloads(),
          api.getRecentLogs(300),
          api.getSystemHealth().catch(() => ({
            online: true,
            wake_lock_active: false,
            pending_auto_retries: 0,
          })),
        ]);
        if (!mounted) return;
        setEngineInfo(info);
        setDownloads(list);
        setLogs(recentLogs);
        setSystemHealth(health);
        if (list.length > 0) setSelectedId(list[0].id);
      } catch (err) {
        console.error("Failed to bootstrap Vayulyn:", err);
      }
    };
    void bootstrap();

    const onWindowError = (evt: ErrorEvent) => {
      void api.logFrontendEvent(
        "ERROR",
        "ui",
        evt.message || "Unhandled UI error",
        evt.error?.stack
      );
    };
    const onUnhandledRejection = (evt: PromiseRejectionEvent) => {
      void api.logFrontendEvent(
        "ERROR",
        "ui",
        "Unhandled promise rejection",
        String(evt.reason)
      );
    };
    window.addEventListener("error", onWindowError);
    window.addEventListener("unhandledrejection", onUnhandledRejection);

    let unlistenEvents: (() => void) | undefined;
    let unlistenMedia: (() => void) | undefined;
    let unlistenIntercept: (() => void) | undefined;
    let unlistenBatch: (() => void) | undefined;
    let unlistenToast: (() => void) | undefined;
    let unlistenLog: (() => void) | undefined;
    let unlistenCloseConfirm: (() => void) | undefined;
    let unlistenSystemStatus: (() => void) | undefined;
    let unlistenSessionSynced: (() => void) | undefined;

    void api
      .onEvent((evt: DownloadEvent) => {
        if (!mounted) return;
        switch (evt.type) {
          case "added":
            setDownloads((prev) => [
              evt.record,
              ...prev.filter((d) => d.id !== evt.record.id),
            ]);
            setSelectedId(evt.record.id);
            break;
          case "state_changed":
            setDownloads((prev) =>
              prev.map((d) =>
                d.id === evt.download_id
                  ? {
                      ...d,
                      status: evt.status,
                      error_message: evt.error_message,
                      updated_at: new Date().toISOString(),
                    }
                  : d
              )
            );
            break;
          case "progress":
            setLiveProgress((prev) => ({ ...prev, [evt.download_id]: evt }));
            setSpeedHistory((prev) => {
              const next = [...(prev[evt.download_id] ?? []), evt.speed_bps];
              return { ...prev, [evt.download_id]: next.slice(-120) };
            });
            setRawSpeedHistory((prev) => {
              const rawVal = evt.raw_speed_bps ?? evt.speed_bps;
              const next = [...(prev[evt.download_id] ?? []), rawVal];
              return { ...prev, [evt.download_id]: next.slice(-120) };
            });
            setDownloads((prev) =>
              prev.map((d) =>
                d.id === evt.download_id
                  ? {
                      ...d,
                      downloaded_bytes: evt.downloaded_bytes,
                      total_size: evt.total_size ?? d.total_size,
                    }
                  : d
              )
            );
            break;
          case "completed":
            setDownloads((prev) =>
              prev.map((d) =>
                d.id === evt.download_id
                  ? {
                      ...d,
                      status: "completed",
                      final_path: evt.final_path,
                      verified_checksum: evt.verified_checksum,
                      downloaded_bytes: d.total_size ?? d.downloaded_bytes,
                      updated_at: new Date().toISOString(),
                    }
                  : d
              )
            );
            break;
          case "removed":
            setDownloads((prev) => prev.filter((d) => d.id !== evt.download_id));
            break;
        }
      })
      .then((fn) => {
        unlistenEvents = fn;
      });

    void api
      .onMediaGrab((mediaUrl: string) => {
        if (!mounted) return;
        setAddInitialTab("media");
        setAddInitialUrl(mediaUrl);
        setAddInitialFilename("");
        setAddInitialReferrer("");
        setAddInitialHeaders(undefined);
        setAddInitialBatchText("");
        setAddAutoProbe(true);
        setAddModalKey((k) => k + 1);
        setShowAdd(true);
      })
      .then((fn) => {
        unlistenMedia = fn;
      });

    void api
      .onInterceptDownload((payload) => {
        if (!mounted) return;
        const interceptId =
          payload.intercept_id ??
          `int-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
        const info = engineInfoRef.current;
        const defaultSaveDir = info?.default_download_dir ?? "";
        const preDl = info?.pre_download_on_dialog ?? true;
        const guessedName =
          payload.filename?.trim() ||
          (() => {
            try {
              const u = new URL(payload.url);
              return (
                decodeURIComponent(u.pathname.split("/").pop() || "") ||
                "download.bin"
              );
            } catch {
              return "download.bin";
            }
          })();

        const entry: InterceptItem = {
          interceptId,
          url: payload.url,
          filename: guessedName,
          saveDir: defaultSaveDir,
          referrerPageUrl: payload.referrer_page_url ?? undefined,
          headers: payload.headers ?? {},
          prestarting: preDl,
        };

        // Append cleanly to Multi-Popup Stack (NEVER overwrites previous popups like single modal did!)
        setInterceptQueue((prev) => [...prev, entry]);

        if (preDl) {
          void api
            .prestartInterceptDownload({
              url: payload.url,
              save_dir: defaultSaveDir || undefined,
              filename: payload.filename ?? undefined,
              referrer_page_url: payload.referrer_page_url ?? undefined,
              headers: payload.headers ?? {},
            })
            .then((rec) => {
              if (!mounted) return;
              setInterceptQueue((prev) =>
                prev.map((it) =>
                  it.interceptId === interceptId
                    ? {
                        ...it,
                        downloadId: rec.id,
                        filename: rec.filename,
                        saveDir: rec.save_dir,
                        prestarting: false,
                      }
                    : it
                )
              );
            })
            .catch((err) => {
              if (!mounted) return;
              setInterceptQueue((prev) =>
                prev.map((it) =>
                  it.interceptId === interceptId
                    ? { ...it, prestarting: false, error: String(err) }
                    : it
                )
              );
            });
        }
      })
      .then((fn) => {
        unlistenIntercept = fn;
      });

    void api
      .onBatchGrab((rawText: string) => {
        if (!mounted) return;
        setAddInitialTab("batch");
        setAddInitialUrl("");
        setAddInitialFilename("");
        setAddInitialReferrer("");
        setAddInitialHeaders(undefined);
        setAddInitialBatchText(rawText);
        setAddAutoProbe(true);
        setAddModalKey((k) => k + 1);
        setShowAdd(true);
      })
      .then((fn) => {
        unlistenBatch = fn;
      });

    void api
      .onToast((msg: string) => {
        if (!mounted) return;
        notify(msg);
      })
      .then((fn) => {
        unlistenToast = fn;
      });

    void api
      .onLog((entry: LogEntry) => {
        if (!mounted) return;
        setLogs((prev) => [...prev.slice(-499), entry]);
      })
      .then((fn) => {
        unlistenLog = fn;
      });

    void api
      .onCloseConfirm((activeCount: number) => {
        if (!mounted) return;
        setCloseConfirmCount(activeCount);
      })
      .then((fn) => {
        unlistenCloseConfirm = fn;
      });

    void api
      .onSystemStatus((status: SystemHealthStatus) => {
        if (!mounted) return;
        setSystemHealth(status);
      })
      .then((fn) => {
        unlistenSystemStatus = fn;
      });

    void api
      .onSessionSynced(({ host, cookie_count }) => {
        if (!mounted) return;
        notify(
          `Browser session synced for ${host} (${cookie_count} cookies). You can now Resume or Re-Verify.`
        );
      })
      .then((fn) => {
        unlistenSessionSynced = fn;
      });

    return () => {
      mounted = false;
      window.removeEventListener("error", onWindowError);
      window.removeEventListener("unhandledrejection", onUnhandledRejection);
      if (unlistenEvents) unlistenEvents();
      if (unlistenMedia) unlistenMedia();
      if (unlistenIntercept) unlistenIntercept();
      if (unlistenBatch) unlistenBatch();
      if (unlistenToast) unlistenToast();
      if (unlistenLog) unlistenLog();
      if (unlistenCloseConfirm) unlistenCloseConfirm();
      if (unlistenSystemStatus) unlistenSystemStatus();
      if (unlistenSessionSynced) unlistenSessionSynced();
    };
  }, []);

  useEffect(() => {
    if (!selectedId) return;
    void api
      .getSegments(selectedId)
      .then((segs) =>
        setSavedSegments((prev) => ({ ...prev, [selectedId]: segs }))
      )
      .catch(() => {});
  }, [selectedId]);

  const handlePasteClipboard = async () => {
    try {
      const text = await navigator.clipboard.readText();
      const grabbed = await api.extractGrabbedLinks(text);
      if (grabbed.length === 0) {
        notify("No HTTP/HTTPS URL found in clipboard.");
        return;
      }
      const downloadable = grabbed.filter((g) => g.likely_downloadable);
      const isHtmlOrMulti =
        grabbed.length > 1 ||
        /<[a-z][\s\S]*>/i.test(text) ||
        text.includes("href=");

      if (isHtmlOrMulti && (grabbed.length > 1 || downloadable.length !== 1)) {
        setAddInitialTab("batch");
        setAddInitialUrl("");
        setAddInitialFilename("");
        setAddInitialReferrer("");
        setAddInitialHeaders(undefined);
        setAddInitialBatchText(text);
        setAddAutoProbe(true);
        setAddModalKey((k) => k + 1);
        setShowAdd(true);
        return;
      }
      const single = (downloadable[0] ?? grabbed[0]).url;
      const isVideoSite =
        /(youtube\.com|youtu\.be|tiktok\.com|instagram\.com|vimeo\.com|twitch\.tv|x\.com)/i.test(
          single
        );
      setAddInitialTab(isVideoSite ? "media" : "direct");
      setAddInitialUrl(single);
      setAddInitialFilename("");
      setAddInitialReferrer("");
      setAddInitialHeaders(undefined);
      setAddInitialBatchText("");
      setAddAutoProbe(true);
      setAddModalKey((k) => k + 1);
      setShowAdd(true);
    } catch {
      setAddInitialTab("direct");
      setAddInitialUrl("");
      setShowAdd(true);
    }
  };

  const categoryCounts = useMemo(() => {
    const counts: Record<CategoryKey, number> = {
      all: downloads.length,
      active: 0,
      completed: 0,
      paused: 0,
      video: 0,
      archive: 0,
      program: 0,
      document: 0,
    };
    for (const d of downloads) {
      if (["queued", "probing", "downloading", "verifying"].includes(d.status))
        counts.active += 1;
      if (d.status === "completed") counts.completed += 1;
      if (["paused", "failed", "link_expired"].includes(d.status))
        counts.paused += 1;
      const extCat = classifyExt(d.filename);
      if (extCat) counts[extCat] += 1;
    }
    return counts;
  }, [downloads]);

  const filteredDownloads = useMemo(() => {
    const q = search.trim().toLowerCase();
    const filtered = downloads.filter((d) => {
      if (
        q &&
        !d.filename.toLowerCase().includes(q) &&
        !d.url.toLowerCase().includes(q)
      ) {
        return false;
      }
      switch (category) {
        case "all":
          return true;
        case "active":
          return ["queued", "probing", "downloading", "verifying"].includes(
            d.status
          );
        case "completed":
          return d.status === "completed";
        case "paused":
          return ["paused", "failed", "link_expired"].includes(d.status);
        default:
          return classifyExt(d.filename) === category;
      }
    });

    return [...filtered].sort((a, b) => {
      if (sortBy === "name") return a.filename.localeCompare(b.filename);
      if (sortBy === "size") return (b.total_size ?? 0) - (a.total_size ?? 0);
      if (sortBy === "progress") {
        const pa =
          a.status === "completed"
            ? 1
            : a.total_size
              ? a.downloaded_bytes / a.total_size
              : 0;
        const pb =
          b.status === "completed"
            ? 1
            : b.total_size
              ? b.downloaded_bytes / b.total_size
              : 0;
        return pb - pa;
      }
      return (
        new Date(b.created_at).getTime() - new Date(a.created_at).getTime()
      );
    });
  }, [downloads, category, search, sortBy]);

  const selected = useMemo(
    () => downloads.find((d) => d.id === selectedId) ?? null,
    [downloads, selectedId]
  );

  const totalLiveSpeed = useMemo(
    () =>
      downloads.reduce((acc, d) => {
        if (d.status === "downloading") {
          return acc + (liveProgress[d.id]?.speed_bps ?? 0);
        }
        return acc;
      }, 0),
    [downloads, liveProgress]
  );

  useEffect(() => {
    liveSpeedRef.current = totalLiveSpeed;
  }, [totalLiveSpeed]);

  const recordsById = useMemo(() => {
    const map: Record<string, DownloadRecord> = {};
    for (const d of downloads) map[d.id] = d;
    return map;
  }, [downloads]);

  const handleUpdateInterceptItem = (
    interceptId: string,
    patch: Partial<InterceptItem>
  ) => {
    setInterceptQueue((prev) =>
      prev.map((it) =>
        it.interceptId === interceptId ? { ...it, ...patch } : it
      )
    );
  };

  const handleCommitInterceptOne = async (
    item: InterceptItem,
    startNow: boolean
  ) => {
    try {
      if (item.downloadId) {
        await api.commitInterceptDownload(
          item.downloadId,
          item.saveDir,
          item.filename,
          startNow
        );
      } else if (startNow) {
        await api.addAndStartDownload({
          url: item.url,
          save_dir: item.saveDir || undefined,
          filename: item.filename || undefined,
          referrer_page_url: item.referrerPageUrl,
          headers: item.headers,
        });
      }
      setInterceptQueue((prev) =>
        prev.filter((it) => it.interceptId !== item.interceptId)
      );
      notify(
        startNow
          ? `Confirmed download: ${item.filename}`
          : `Queued for later: ${item.filename}`
      );
    } catch (err) {
      handleUpdateInterceptItem(item.interceptId, { error: String(err) });
    }
  };

  const handleCancelInterceptOne = async (item: InterceptItem) => {
    try {
      if (item.downloadId) {
        await api.cancelInterceptDownload(item.downloadId);
      }
    } catch {
      // ignore if already removed
    }
    setInterceptQueue((prev) =>
      prev.filter((it) => it.interceptId !== item.interceptId)
    );
  };

  const handleCommitInterceptAll = async (startNow: boolean) => {
    const snapshot = [...interceptQueue];
    for (const it of snapshot) {
      await handleCommitInterceptOne(it, startNow);
    }
  };

  const handleCancelInterceptAll = async () => {
    const snapshot = [...interceptQueue];
    for (const it of snapshot) {
      await handleCancelInterceptOne(it);
    }
  };

  const toggleRowCheck = (id: string, idx: number, shiftKey: boolean) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (shiftKey && lastClickedIdxRef.current !== null) {
        const lo = Math.min(lastClickedIdxRef.current, idx);
        const hi = Math.max(lastClickedIdxRef.current, idx);
        for (let i = lo; i <= hi; i++) {
          const item = filteredDownloads[i];
          if (item) next.add(item.id);
        }
      } else if (next.has(id)) {
        next.delete(id);
      } else {
        next.add(id);
      }
      return next;
    });
    lastClickedIdxRef.current = idx;
  };

  const handleQuickSelect = (
    mode: "all" | "active" | "completed" | "failed" | "invert" | "none"
  ) => {
    if (mode === "none") {
      setSelectedIds(new Set());
      return;
    }
    if (mode === "all") {
      setSelectedIds(new Set(filteredDownloads.map((d) => d.id)));
      return;
    }
    if (mode === "active") {
      setSelectedIds(
        new Set(
          filteredDownloads
            .filter((d) =>
              ["queued", "probing", "downloading", "verifying"].includes(
                d.status
              )
            )
            .map((d) => d.id)
        )
      );
      return;
    }
    if (mode === "completed") {
      setSelectedIds(
        new Set(
          filteredDownloads
            .filter((d) => d.status === "completed")
            .map((d) => d.id)
        )
      );
      return;
    }
    if (mode === "failed") {
      setSelectedIds(
        new Set(
          filteredDownloads
            .filter((d) =>
              ["failed", "paused", "link_expired"].includes(d.status)
            )
            .map((d) => d.id)
        )
      );
      return;
    }
    if (mode === "invert") {
      setSelectedIds((prev) => {
        const next = new Set<string>();
        for (const d of filteredDownloads) {
          if (!prev.has(d.id)) next.add(d.id);
        }
        return next;
      });
    }
  };

  const handleConfirmBulkDelete = async () => {
    const ids = Array.from(selectedIds);
    setBulkDeleteOpen(false);
    try {
      const removed = await api.deleteDownloadsBulk(ids, bulkDeleteWithFiles);
      setSelectedIds(new Set());
      notify(
        bulkDeleteWithFiles
          ? `Deleted ${removed} item(s) and their files from disk.`
          : `Removed ${removed} item(s) from history (files kept on disk).`
      );
    } catch (err) {
      notify(`Bulk delete failed: ${String(err)}`);
    }
  };

  const handleCopySelectedUrls = async () => {
    const urls = downloads
      .filter((d) => selectedIds.has(d.id))
      .map((d) => d.url)
      .join("\n");
    if (!urls) return;
    try {
      await navigator.clipboard.writeText(urls);
      notify(`Copied ${selectedIds.size} URL(s) to clipboard.`);
    } catch {
      // ignore
    }
  };

  const handleRedownload = async (dl: DownloadRecord) => {
    try {
      await api.redownloadItem(dl.id);
      notify(`Redownloading from scratch: ${dl.filename}`);
    } catch (err) {
      notify(`Redownload failed: ${String(err)}`);
    }
  };

  const handleAdd = async (payload: AddDownloadPayload) => {
    const rec = await api.addAndStartDownload(payload);
    setSelectedId(rec.id);
  };

  const handleRefreshLink = async (downloadId: string, newUrl: string) => {
    await api.refreshDownloadLink(downloadId, newUrl);
    await api.resumeDownload(downloadId);
  };

  const handleSaveSettings = async (
    payload: EngineSettingsPayload,
    nextScheduledTime: string
  ) => {
    const updated = await api.updateEngineSettings(payload);
    setEngineInfo(updated);
    setScheduledTime(nextScheduledTime);
    notify("Engine configuration saved.");
  };

  const handleResetOptimal = async (): Promise<EngineInfo> => {
    const optimal = await api.resetOptimalSettings();
    setEngineInfo(optimal);
    setScheduledTime("");
    notify("Restored optimal defaults.");
    return optimal;
  };

  const handleChangeLiveMaxConcurrent = async (next: number) => {
    const updated = await api.setMaxConcurrentDownloads(next);
    setEngineInfo(updated);
    notify(`Live Max Concurrent Downloads set to ${updated.max_concurrent_downloads}.`);
  };

  const failedCount = useMemo(
    () => downloads.filter((d) => d.status === "failed").length,
    [downloads]
  );

  const handlePauseAll = async () => {
    try {
      const n = await api.pauseAllActive();
      if (n > 0) notify(`Paused ${n} active download(s).`);
    } catch (err) {
      notify(`Pause all failed: ${String(err)}`);
    }
  };

  const handleStartAll = async () => {
    try {
      const started = await api.startAllQueued();
      if (started > 0) {
        notify(`Resumed ${started} download(s).`);
      } else {
        notify("No queued or paused downloads to resume.");
      }
    } catch (err) {
      notify(`Resume all failed: ${String(err)}`);
    }
  };

  const handleRetryAllFailed = async () => {
    try {
      const retried = await api.retryAllFailed();
      if (retried > 0) notify(`Retrying ${retried} failed download(s).`);
    } catch (err) {
      notify(`Retry failed: ${String(err)}`);
    }
  };

  const handleRequestDelete = (dl: DownloadRecord) => {
    const isActive = ["downloading", "queued", "probing", "verifying"].includes(
      dl.status
    );
    if ((engineInfo?.confirm_delete ?? true) || isActive) {
      setDeleteWithFile(false);
      setDeleteTarget(dl);
    } else {
      void api
        .deleteDownload(dl.id, false)
        .catch((err) => notify(`Delete failed: ${String(err)}`));
    }
  };

  const handleConfirmDelete = async () => {
    if (!deleteTarget) return;
    const target = deleteTarget;
    const removeFile = deleteWithFile;
    setDeleteTarget(null);
    try {
      await api.deleteDownload(target.id, removeFile);
      notify(
        removeFile
          ? `Deleted "${target.filename}" and its file from disk.`
          : `Removed "${target.filename}" from list.`
      );
    } catch (err) {
      notify(`Delete failed: ${String(err)}`);
    }
  };

  const handleCancelShutdown = async () => {
    try {
      const updated = await api.cancelShutdown();
      setEngineInfo(updated);
      notify("Auto-shutdown disarmed.");
    } catch (err) {
      notify(`Failed to cancel shutdown: ${String(err)}`);
    }
  };

  const handleClearCompleted = async () => {
    const done = downloads.filter((d) => d.status === "completed");
    for (const d of done) {
      await api.deleteDownload(d.id, false).catch(() => {});
    }
    if (done.length > 0)
      notify(`Cleared ${done.length} completed item(s) from list.`);
  };

  const handleCopyDiagnosticReport = async () => {
    try {
      const report = await api.getDiagnosticReport();
      await navigator.clipboard.writeText(report);
      notify("Diagnostic report copied to clipboard.");
    } catch (err) {
      notify(`Failed to copy report: ${String(err)}`);
    }
  };

  const handleCopyUrl = async (url: string) => {
    try {
      await navigator.clipboard.writeText(url);
      notify("URL copied to clipboard.");
    } catch {
      // ignore
    }
  };

  const errorLogCount = useMemo(
    () => logs.filter((l) => l.level === "ERROR").length,
    [logs]
  );

  const filteredLogs = useMemo(() => {
    const q = logSearch.trim().toLowerCase();
    return logs.filter((l) => {
      if (logLevelFilter !== "ALL" && l.level !== logLevelFilter) return false;
      if (!q) return true;
      return (
        l.message.toLowerCase().includes(q) ||
        l.component.toLowerCase().includes(q) ||
        (l.details?.toLowerCase().includes(q) ?? false)
      );
    });
  }, [logs, logLevelFilter, logSearch]);

  const handleExtractZip = async (path: string) => {
    try {
      const outDir = await api.extractZipArchive(path);
      notify(`Extracted safely to: ${outDir}`);
    } catch (err) {
      notify(`Extract failed: ${String(err)}`);
    }
  };

  const transferNav: { key: CategoryKey; icon: React.ReactNode; label: string }[] = [
    { key: "all", icon: <Download className="h-3.5 w-3.5" />, label: t.categories.all },
    { key: "active", icon: <Activity className="h-3.5 w-3.5" />, label: t.categories.active },
    { key: "completed", icon: <CheckCircle2 className="h-3.5 w-3.5" />, label: t.categories.completed },
    { key: "paused", icon: <Pause className="h-3.5 w-3.5" />, label: t.categories.paused },
  ];

  const categoryNav: { key: CategoryKey; icon: React.ReactNode; label: string }[] = [
    { key: "video", icon: <Film className="h-3.5 w-3.5" />, label: t.categories.video },
    { key: "archive", icon: <Archive className="h-3.5 w-3.5" />, label: t.categories.archive },
    { key: "program", icon: <Cpu className="h-3.5 w-3.5" />, label: t.categories.program },
    { key: "document", icon: <FileText className="h-3.5 w-3.5" />, label: t.categories.document },
  ];

  const openNewModal = (tab: "direct" | "media" | "batch" = "direct") => {
    setAddInitialTab(tab);
    setAddInitialUrl("");
    setAddInitialFilename("");
    setAddInitialReferrer("");
    setAddInitialHeaders(undefined);
    setAddInitialBatchText("");
    setAddAutoProbe(false);
    setAddModalKey((k) => k + 1);
    setShowAdd(true);
  };

  return (
    <div className="flex h-screen w-screen overflow-hidden bg-[var(--bg-canvas)] text-[var(--text-primary)]">
      {/* Left Navigation Sidebar */}
      <aside className="flex w-56 shrink-0 flex-col border-r border-[var(--border)] bg-[var(--bg-chrome)]">
        {/* Brand Header */}
        <div className="flex h-12 items-center justify-between border-b border-[var(--border)] px-3.5">
          <div className="flex items-center gap-2">
            <div className="flex h-6 w-6 items-center justify-center rounded-md bg-[var(--btn-primary-bg)] text-[var(--btn-primary-fg)]">
              <Waves className="h-3.5 w-3.5" />
            </div>
            <span className="text-sm font-semibold tracking-tight text-[var(--text-primary)]">
              Vayulyn
            </span>
          </div>
          <span className="tabular-nums font-mono text-[10px] text-[var(--text-muted)]">
            v{engineInfo?.version ?? "0.11.0"}
          </span>
        </div>

        {/* Nav Groups */}
        <div className="flex-1 overflow-y-auto px-2.5 py-3">
          <div className="mb-1.5 px-2 text-[10px] font-semibold uppercase tracking-wider text-[var(--text-muted)]">
            Transfers
          </div>
          <nav className="space-y-0.5">
            {transferNav.map((item) => {
              const active = category === item.key;
              const count = categoryCounts[item.key];
              return (
                <button
                  key={item.key}
                  type="button"
                  onClick={() => setCategory(item.key)}
                  className={`flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-xs transition-colors ${
                    active
                      ? "bg-[var(--bg-surface)] font-semibold text-[var(--text-primary)] shadow-sm ring-1 ring-[var(--border)]"
                      : "font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  <span className="flex items-center gap-2 truncate">
                    <span
                      className={
                        active
                          ? "text-[var(--accent)]"
                          : "text-[var(--text-muted)]"
                      }
                    >
                      {item.icon}
                    </span>
                    <span className="truncate">{item.label}</span>
                  </span>
                  {count > 0 && (
                    <span className="tabular-nums font-mono text-[10px] text-[var(--text-muted)]">
                      {count}
                    </span>
                  )}
                </button>
              );
            })}
          </nav>

          <div className="mt-5 mb-1.5 px-2 text-[10px] font-semibold uppercase tracking-wider text-[var(--text-muted)]">
            Categories
          </div>
          <nav className="space-y-0.5">
            {categoryNav.map((item) => {
              const active = category === item.key;
              const count = categoryCounts[item.key];
              return (
                <button
                  key={item.key}
                  type="button"
                  onClick={() => setCategory(item.key)}
                  className={`flex w-full items-center justify-between rounded-md px-2.5 py-1.5 text-xs transition-colors ${
                    active
                      ? "bg-[var(--bg-surface)] font-semibold text-[var(--text-primary)] shadow-sm ring-1 ring-[var(--border)]"
                      : "font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  <span className="flex items-center gap-2 truncate">
                    <span
                      className={
                        active
                          ? "text-[var(--accent)]"
                          : "text-[var(--text-muted)]"
                      }
                    >
                      {item.icon}
                    </span>
                    <span className="truncate">{item.label}</span>
                  </span>
                  {count > 0 && (
                    <span className="tabular-nums font-mono text-[10px] text-[var(--text-muted)]">
                      {count}
                    </span>
                  )}
                </button>
              );
            })}
          </nav>
        </div>

        {/* Sidebar Status Footer */}
        <div className="border-t border-[var(--border)] px-3 py-2.5 text-[11px]">
          <div className="flex items-center justify-between">
            <span className="text-[var(--text-muted)]">Throughput</span>
            <span className="tabular-nums font-mono font-semibold text-[var(--text-primary)]">
              {formatBytes(totalLiveSpeed)}/s
            </span>
          </div>
          {engineInfo?.global_speed_limit_bps ? (
            <div className="tabular-nums mt-0.5 font-mono text-[10px] text-[var(--warn)]">
              Cap: {formatBytes(engineInfo.global_speed_limit_bps)}/s
            </div>
          ) : null}
          {scheduledTime && (
            <div className="mt-1 inline-flex items-center gap-1 font-mono text-[10px] text-[var(--warn)]">
              <Clock className="h-3 w-3" /> Queue @ {scheduledTime}
            </div>
          )}
          <div className="mt-2 flex items-center justify-between border-t border-[var(--border)] pt-2">
            <div className="flex items-center gap-2">
              <span
                className="inline-flex items-center gap-1.5 font-mono text-[10px] text-[var(--text-muted)]"
                title={
                  systemHealth.online
                    ? "Companion bridge active & internet online"
                    : "Internet appears offline — auto-reconnect watcher active"
                }
              >
                <span
                  className="h-1.5 w-1.5 rounded-full"
                  style={{
                    backgroundColor: systemHealth.online
                      ? "var(--success)"
                      : "var(--warn)",
                  }}
                />
                {systemHealth.online ? "127.0.0.1:47892" : "Offline"}
              </span>
              {systemHealth.wake_lock_active && (
                <span
                  className="rounded border border-[var(--border)] bg-[var(--bg-surface)] px-1 text-[9px] font-medium text-[var(--text-secondary)]"
                  title="Windows Wake-Lock active: PC will stay awake until downloads finish"
                >
                  Awake
                </span>
              )}
            </div>
            <button
              type="button"
              onClick={() => setDarkMode((d) => !d)}
              className="rounded p-1 text-[var(--text-muted)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
              title={darkMode ? "Switch to Light Mode" : "Switch to Dark Mode"}
            >
              {darkMode ? (
                <Sun className="h-3.5 w-3.5" />
              ) : (
                <Moon className="h-3.5 w-3.5" />
              )}
            </button>
          </div>
        </div>
      </aside>

      {/* Main Content Shell */}
      <div className="flex min-w-0 flex-1 flex-col">
        {/* Top Utility Toolbar */}
        <header className="flex h-12 shrink-0 items-center justify-between gap-3 border-b border-[var(--border)] bg-[var(--bg-surface)] px-4">
          {/* Left: Search + Sort + Queue Controls */}
          <div className="flex min-w-0 items-center gap-2">
            <div className="relative w-56">
              <Search className="pointer-events-none absolute top-2 left-2.5 h-3.5 w-3.5 text-[var(--text-muted)]" />
              <input
                ref={searchRef}
                type="text"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder={`${t.searchPlaceholder} (Ctrl+K)`}
                className="w-full rounded-md border border-[var(--border-strong)] bg-[var(--bg-chrome)] py-1 pr-2.5 pl-8 text-xs text-[var(--text-primary)] outline-none placeholder:text-[var(--text-muted)] focus:border-[var(--accent)] focus:bg-[var(--bg-surface)]"
              />
            </div>

            <select
              value={sortBy}
              onChange={(e) => setSortBy(e.target.value as SortKey)}
              className="hidden rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 py-1 text-xs text-[var(--text-secondary)] outline-none focus:border-[var(--accent)] lg:block"
              title="Sort downloads"
            >
              <option value="newest">Sort: Newest</option>
              <option value="name">Sort: Name</option>
              <option value="size">Sort: Size</option>
              <option value="progress">Sort: Progress</option>
            </select>

            <select
              value={engineInfo?.max_concurrent_downloads ?? 3}
              onChange={(e) =>
                void handleChangeLiveMaxConcurrent(Number(e.target.value))
              }
              className="tabular-nums hidden rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 py-1 font-mono text-xs text-[var(--text-secondary)] outline-none focus:border-[var(--accent)] md:block"
              title="Live Max Concurrent Active Downloads (updates queue immediately)"
            >
              {[1, 2, 3, 4, 5, 6, 8, 10, 12, 16].map((n) => (
                <option key={n} value={n}>
                  Max: {n}
                </option>
              ))}
            </select>

            <div className="hidden h-4 w-px bg-[var(--border)] sm:block" />

            <div className="hidden items-center gap-1 sm:flex">
              <button
                type="button"
                onClick={() => void handleStartAll()}
                className="rounded-md p-1.5 text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
                title="Resume all queued/paused"
              >
                <Play className="h-3.5 w-3.5" />
              </button>
              <button
                type="button"
                onClick={() => void handlePauseAll()}
                className="rounded-md p-1.5 text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
                title="Pause all active"
              >
                <Pause className="h-3.5 w-3.5" />
              </button>
              {failedCount > 0 && (
                <button
                  type="button"
                  onClick={() => void handleRetryAllFailed()}
                  className="inline-flex items-center gap-1 rounded-md border border-[var(--danger-border)] bg-[var(--danger-soft)] px-2 py-1 text-[11px] font-medium text-[var(--danger)] hover:opacity-90"
                  title="Retry all failed downloads immediately"
                >
                  <RefreshCw className="h-3 w-3" />
                  Retry Failed ({failedCount})
                </button>
              )}
              {categoryCounts.completed > 0 && (
                <button
                  type="button"
                  onClick={() => void handleClearCompleted()}
                  className="rounded-md px-2 py-1 text-[11px] font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
                  title="Clear completed items from list (keeps files on disk)"
                >
                  Clear Done
                </button>
              )}
            </div>
          </div>

          {/* Right: Paste, Lang, Settings, Primary New Download */}
          <div className="flex shrink-0 items-center gap-1.5">
            <button
              type="button"
              onClick={() => void handlePasteClipboard()}
              className="inline-flex items-center gap-1.5 rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1 text-xs font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
              title="Smart Paste URL or HTML from Clipboard (Ctrl+V)"
            >
              <ClipboardPaste className="h-3.5 w-3.5" />
              <span className="hidden md:inline">Paste</span>
            </button>

            <button
              type="button"
              onClick={() => setLocale(locale === "en" ? "id" : "en")}
              className="inline-flex items-center gap-1 rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 py-1 text-xs font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
              title="Switch Language (EN / ID)"
            >
              <Globe className="h-3.5 w-3.5" />
              {locale.toUpperCase()}
            </button>

            <button
              type="button"
              onClick={() => setShowSettings(true)}
              className="rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] p-1.5 text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
              title={t.settings}
            >
              <Settings className="h-3.5 w-3.5" />
            </button>

            <button
              type="button"
              onClick={() => openNewModal("direct")}
              className="inline-flex items-center gap-1.5 rounded-md bg-[var(--btn-primary-bg)] px-3 py-1.5 text-xs font-medium text-[var(--btn-primary-fg)] hover:bg-[var(--btn-primary-hover)]"
              title="Add New Download (Ctrl+N)"
            >
              <Plus className="h-3.5 w-3.5" />
              {t.newDownload}
            </button>
          </div>
        </header>

        {(!systemHealth.online || systemHealth.pending_auto_retries > 0) && (
          <div className="flex items-center justify-between border-b border-[var(--warn-border)] bg-[var(--warn-soft)] px-4 py-1.5 text-xs text-[var(--warn)]">
            <span className="inline-flex items-center gap-1.5 font-medium">
              <WifiOff className="h-3.5 w-3.5" />
              {systemHealth.online
                ? `Auto-reconnect watcher monitoring ${systemHealth.pending_auto_retries} failed download(s)...`
                : `Connection lost — waiting to auto-resume ${systemHealth.pending_auto_retries} download(s) when internet returns.`}
            </span>
            {failedCount > 0 && (
              <button
                type="button"
                onClick={() => void handleRetryAllFailed()}
                className="rounded border border-[var(--warn-border)] bg-[var(--bg-surface)] px-2 py-0.5 text-[11px] font-medium text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
              >
                Retry Now
              </button>
            )}
          </div>
        )}

        {engineInfo?.shutdown_on_complete && (
          <div className="flex items-center justify-between border-b border-[var(--danger-border)] bg-[var(--danger-soft)] px-4 py-1.5 text-xs text-[var(--danger)]">
            <span className="inline-flex items-center gap-1.5 font-medium">
              <Power className="h-3.5 w-3.5" />
              Auto-Shutdown armed: PC will shut down 60s after all queued downloads complete.
            </span>
            <button
              type="button"
              onClick={() => void handleCancelShutdown()}
              className="rounded border border-[var(--danger-border)] bg-[var(--bg-surface)] px-2 py-0.5 text-[11px] font-medium text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
            >
              Disarm Shutdown
            </button>
          </div>
        )}

        {toast && (
          <div className="flex items-center justify-between border-b border-[var(--accent-border)] bg-[var(--accent-soft)] px-4 py-1.5 text-xs text-[var(--accent)]">
            <span className="font-medium">{toast}</span>
            <button
              type="button"
              onClick={() => setToast(null)}
              className="text-[11px] opacity-70 hover:opacity-100"
            >
              Dismiss
            </button>
          </div>
        )}

        {selectedIds.size > 0 && (
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--border)] bg-[var(--bg-selected)] px-4 py-1.5 text-xs">
            <div className="flex items-center gap-2">
              <span className="tabular-nums font-semibold text-[var(--text-primary)]">
                {selectedIds.size} selected
              </span>
              <select
                value=""
                onChange={(e) => {
                  const v = e.target.value as
                    | "all"
                    | "active"
                    | "completed"
                    | "failed"
                    | "invert"
                    | "none";
                  if (v) handleQuickSelect(v);
                }}
                className="rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-1.5 py-0.5 text-[11px] text-[var(--text-secondary)] outline-none"
              >
                <option value="">Quick select...</option>
                <option value="all">Select All Visible</option>
                <option value="active">Select Active / Queued</option>
                <option value="completed">Select Completed</option>
                <option value="failed">Select Failed / Paused</option>
                <option value="invert">Invert Selection</option>
                <option value="none">Clear Selection</option>
              </select>
            </div>
            <div className="flex flex-wrap items-center gap-1.5">
              <button
                type="button"
                onClick={() =>
                  void api
                    .resumeDownloadsBulk(Array.from(selectedIds))
                    .then((n) => notify(`Resumed ${n} selected item(s).`))
                    .catch((err) => notify(`Resume failed: ${String(err)}`))
                }
                className="rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 py-0.5 text-[11px] font-medium text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
              >
                Resume
              </button>
              <button
                type="button"
                onClick={() =>
                  void api
                    .pauseDownloadsBulk(Array.from(selectedIds))
                    .then((n) => notify(`Paused ${n} selected item(s).`))
                }
                className="rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 py-0.5 text-[11px] font-medium text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
              >
                Pause
              </button>
              <button
                type="button"
                onClick={() => void handleCopySelectedUrls()}
                className="rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 py-0.5 text-[11px] font-medium text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
              >
                Copy URLs
              </button>
              <button
                type="button"
                onClick={() => {
                  setBulkDeleteWithFiles(false);
                  setBulkDeleteOpen(true);
                }}
                className="rounded border border-[var(--danger-border)] bg-[var(--danger-soft)] px-2 py-0.5 text-[11px] font-medium text-[var(--danger)] hover:opacity-90"
              >
                Remove / Delete ({selectedIds.size})
              </button>
              <button
                type="button"
                onClick={() => setSelectedIds(new Set())}
                className="px-1.5 py-0.5 text-[11px] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
              >
                Clear
              </button>
            </div>
          </div>
        )}

        {/* Transfer List Viewport */}
        <main className="flex min-h-0 flex-1 flex-col">
          <div className="flex-1 overflow-y-auto bg-[var(--bg-canvas)]">
            {filteredDownloads.length === 0 ? (
              <div className="flex h-full flex-col items-center justify-center px-6 text-center">
                <div className="mb-3 flex h-11 w-11 items-center justify-center rounded-lg border border-[var(--border)] bg-[var(--bg-chrome)] text-[var(--text-secondary)]">
                  <Download className="h-5 w-5" />
                </div>
                <h2 className="text-sm font-semibold text-[var(--text-primary)]">
                  {t.emptyTitle}
                </h2>
                <p className="mt-1 max-w-md text-xs leading-relaxed text-[var(--text-muted)]">
                  {t.emptyHint}
                </p>
                <div className="mt-4 flex flex-wrap items-center justify-center gap-2">
                  <button
                    type="button"
                    onClick={() => openNewModal("direct")}
                    className="inline-flex items-center gap-1.5 rounded-md bg-[var(--btn-primary-bg)] px-3.5 py-1.5 text-xs font-medium text-[var(--btn-primary-fg)] hover:bg-[var(--btn-primary-hover)]"
                  >
                    <Plus className="h-3.5 w-3.5" />
                    {t.newDownload}
                  </button>
                  <button
                    type="button"
                    onClick={() => openNewModal("media")}
                    className="inline-flex items-center gap-1.5 rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3.5 py-1.5 text-xs font-medium text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
                  >
                    <Film className="h-3.5 w-3.5 text-[var(--text-secondary)]" />
                    Video / Playlist
                  </button>
                  <button
                    type="button"
                    onClick={() => openNewModal("batch")}
                    className="inline-flex items-center gap-1.5 rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3.5 py-1.5 text-xs font-medium text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
                  >
                    <ClipboardPaste className="h-3.5 w-3.5 text-[var(--text-secondary)]" />
                    Batch LinkGrabber
                  </button>
                </div>
                <div className="mt-4 font-mono text-[10px] text-[var(--text-muted)]">
                  Shortcuts: Ctrl+N New · Ctrl+V Smart Paste · Ctrl+K Search
                </div>
              </div>
            ) : (
              <div>
                {/* Crisp Sticky Column Header */}
                <div className="sticky top-0 z-10 grid grid-cols-12 items-center gap-3 border-b border-[var(--border)] bg-[var(--bg-chrome)] px-4 py-1.5 text-[10px] font-semibold uppercase tracking-wider text-[var(--text-muted)]">
                  <div className="col-span-5 flex items-center gap-2.5">
                    <input
                      type="checkbox"
                      checked={
                        filteredDownloads.length > 0 &&
                        filteredDownloads.every((d) => selectedIds.has(d.id))
                      }
                      onChange={(e) =>
                        handleQuickSelect(e.target.checked ? "all" : "none")
                      }
                      className="h-3.5 w-3.5 accent-[var(--accent)]"
                      title="Select all visible downloads"
                    />
                    <span>File</span>
                  </div>
                  <div className="col-span-3">Progress</div>
                  <div className="col-span-2 text-right">Speed / ETA</div>
                  <div className="col-span-2 text-right">Actions</div>
                </div>

                {/* High-Density Hairline Transfer Rows */}
                <div className="divide-y divide-[var(--border)]">
                  {filteredDownloads.map((dl, rowIdx) => {
                    const prog = liveProgress[dl.id];
                    const segs = prog?.segments ?? savedSegments[dl.id] ?? [];
                    const isSelected = dl.id === selectedId;
                    const isChecked = selectedIds.has(dl.id);
                    const isZip = dl.filename.toLowerCase().endsWith(".zip");
                    const isFailed =
                      dl.status === "failed" || dl.status === "link_expired";
                    const pct =
                      dl.total_size && dl.total_size > 0
                        ? Math.min(
                            100,
                            Math.round((dl.downloaded_bytes / dl.total_size) * 100)
                          )
                        : dl.status === "completed"
                          ? 100
                          : 0;

                    return (
                      <div
                        key={dl.id}
                        onClick={(e) => {
                          setSelectedId(dl.id);
                          if (e.ctrlKey || e.metaKey || e.shiftKey) {
                            toggleRowCheck(dl.id, rowIdx, e.shiftKey);
                          }
                        }}
                        onContextMenu={(e) => {
                          e.preventDefault();
                          setSelectedId(dl.id);
                          setContextMenu({
                            x: Math.min(e.clientX, window.innerWidth - 220),
                            y: Math.min(e.clientY, window.innerHeight - 320),
                            record: dl,
                          });
                        }}
                        className={`group cursor-pointer px-4 py-2.5 transition-colors ${
                          isSelected || isChecked
                            ? "bg-[var(--bg-selected)]"
                            : "bg-[var(--bg-canvas)] hover:bg-[var(--bg-hover)]"
                        }`}
                      >
                        <div className="grid grid-cols-12 items-center gap-3">
                          {/* File & Status */}
                          <div className="col-span-5 flex min-w-0 items-center gap-2.5">
                            <input
                              type="checkbox"
                              checked={isChecked}
                              onClick={(e) => {
                                e.stopPropagation();
                                toggleRowCheck(dl.id, rowIdx, e.shiftKey);
                              }}
                              onChange={() => {}}
                              className="h-3.5 w-3.5 shrink-0 accent-[var(--accent)]"
                            />
                            <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-md border border-[var(--border)] bg-[var(--bg-chrome)]">
                              <FileTypeIcon filename={dl.filename} />
                            </div>
                            <div className="min-w-0 flex-1">
                              <div className="flex items-center gap-1.5">
                                <span
                                  className="truncate text-xs font-semibold text-[var(--text-primary)]"
                                  title={dl.filename}
                                >
                                  {dl.filename}
                                </span>
                                {dl.verified_checksum && (
                                  <span
                                    className="inline-flex shrink-0 items-center gap-0.5 text-[10px] font-medium text-[var(--success)]"
                                    title={`Verified: ${dl.verified_checksum}`}
                                  >
                                    <ShieldCheck className="h-3 w-3" />
                                  </span>
                                )}
                              </div>
                              <div className="mt-0.5 flex items-center gap-2 text-[11px] text-[var(--text-muted)]">
                                <StatusBadge
                                  status={dl.status}
                                  label={t.status[dl.status] ?? dl.status}
                                />
                                <span className="tabular-nums font-mono">
                                  {formatBytes(dl.downloaded_bytes)} /{" "}
                                  {formatBytes(dl.total_size)}
                                </span>
                              </div>
                            </div>
                          </div>

                          {/* Progress Bar + Percentage */}
                          <div className="col-span-3 space-y-1">
                            <div className="tabular-nums flex items-center justify-between font-mono text-[10px] text-[var(--text-secondary)]">
                              <span>{pct}%</span>
                              {dl.status === "downloading" && prog && (
                                <span className="text-[var(--text-muted)]">
                                  {prog.active_connections}/{dl.max_connections}{" "}
                                  conn
                                </span>
                              )}
                            </div>
                            <SegmentBar
                              segments={segs}
                              totalSize={dl.total_size}
                              downloadedBytes={dl.downloaded_bytes}
                              completed={dl.status === "completed"}
                              failed={isFailed}
                              compact
                            />
                          </div>

                          {/* Speed / ETA */}
                          <div className="col-span-2 text-right font-mono text-[11px] tabular-nums">
                            {dl.status === "downloading" && prog ? (
                              <>
                                <div className="font-semibold text-[var(--accent)]">
                                  {formatBytes(prog.speed_bps)}/s
                                </div>
                                <div className="text-[10px] text-[var(--text-muted)]">
                                  ETA {formatEta(prog.eta_secs)}
                                </div>
                              </>
                            ) : dl.status === "completed" ? (
                              <div className="text-[10px] text-[var(--text-muted)]">
                                {formatTimestamp(dl.updated_at)}
                              </div>
                            ) : (
                              <div className="text-[10px] text-[var(--text-muted)]">
                                —
                              </div>
                            )}
                          </div>

                          {/* Row Actions */}
                          <div
                            className="col-span-2 flex items-center justify-end gap-0.5"
                            onClick={(e) => e.stopPropagation()}
                          >
                            {dl.status === "downloading" ? (
                              <RowIconBtn
                                onClick={() => void api.pauseDownload(dl.id)}
                                title={t.actions.pause}
                              >
                                <Pause className="h-3.5 w-3.5" />
                              </RowIconBtn>
                            ) : dl.status === "completed" ? (
                              <>
                                {isZip && (
                                  <RowIconBtn
                                    onClick={() =>
                                      void handleExtractZip(dl.final_path)
                                    }
                                    title="Extract ZIP safely"
                                  >
                                    <FileArchive className="h-3.5 w-3.5" />
                                  </RowIconBtn>
                                )}
                                <RowIconBtn
                                  onClick={() =>
                                    void api
                                      .openFileInOs(dl.final_path)
                                      .catch((err) =>
                                        notify(String(err))
                                      )
                                  }
                                  title={t.actions.openFile}
                                >
                                  <ExternalLink className="h-3.5 w-3.5" />
                                </RowIconBtn>
                                <RowIconBtn
                                  onClick={() =>
                                    void api
                                      .revealInExplorer(dl.final_path)
                                      .catch((err) =>
                                        notify(String(err))
                                      )
                                  }
                                  title={t.actions.openFolder}
                                >
                                  <FolderOpen className="h-3.5 w-3.5" />
                                </RowIconBtn>
                              </>
                            ) : (
                              <RowIconBtn
                                onClick={() =>
                                  void api
                                    .resumeDownload(dl.id)
                                    .catch((err) =>
                                      notify(`Resume failed: ${String(err)}`)
                                    )
                                }
                                title={t.actions.resume}
                              >
                                <Play className="h-3.5 w-3.5" />
                              </RowIconBtn>
                            )}

                            {(dl.status === "link_expired" ||
                              dl.status === "failed" ||
                              dl.status === "paused") && (
                              <RowIconBtn
                                onClick={() => setRefreshTarget(dl)}
                                title={t.actions.refreshLink}
                              >
                                <RefreshCw className="h-3.5 w-3.5" />
                              </RowIconBtn>
                            )}

                            {(dl.status === "link_expired" ||
                              Boolean(
                                dl.error_message &&
                                  /captcha|browser verification|403|html page/i.test(
                                    dl.error_message
                                  )
                              )) && (
                              <RowIconBtn
                                onClick={() =>
                                  void api
                                    .openUrlInBrowser(
                                      dl.referrer_page_url || dl.url
                                    )
                                    .catch((err) => notify(String(err)))
                                }
                                title="Open in browser to verify / refresh session"
                              >
                                <ExternalLink className="h-3.5 w-3.5" />
                              </RowIconBtn>
                            )}

                            <RowIconBtn
                              onClick={() => void handleCopyUrl(dl.final_url)}
                              title="Copy source URL"
                            >
                              <Copy className="h-3.5 w-3.5" />
                            </RowIconBtn>

                            <RowIconBtn
                              danger
                              onClick={() => handleRequestDelete(dl)}
                              title={t.actions.delete}
                            >
                              <Trash2 className="h-3.5 w-3.5" />
                            </RowIconBtn>
                          </div>
                        </div>

                        {dl.error_message && (
                          <div className="mt-1.5 rounded border border-[var(--danger-border)] bg-[var(--danger-soft)] px-2.5 py-1 font-mono text-[10px] text-[var(--danger)]">
                            {dl.error_message}
                          </div>
                        )}
                      </div>
                    );
                  })}
                </div>
              </div>
            )}
          </div>

          {/* Collapsible Pro Bottom Inspector + Live Diagnostics Console */}
          <section className="shrink-0 border-t border-[var(--border)] bg-[var(--bg-chrome)]">
            {(() => {
              const selProg = selected ? liveProgress[selected.id] : undefined;
              const selSegs = selected
                ? (selProg?.segments ?? savedSegments[selected.id] ?? [])
                : [];
              const selSamples = selected
                ? (speedHistory[selected.id] ?? [])
                : [];
              const startedMs = selected
                ? new Date(selected.created_at).getTime()
                : Number.NaN;
              const updatedMs = selected
                ? new Date(selected.updated_at).getTime()
                : Number.NaN;
              const completedDurationSecs =
                Number.isFinite(startedMs) &&
                Number.isFinite(updatedMs) &&
                updatedMs >= startedMs
                  ? Math.max(1, Math.round((updatedMs - startedMs) / 1000))
                  : null;
              const elapsedSecs =
                selProg?.elapsed_secs !== undefined
                  ? selProg.elapsed_secs
                  : completedDurationSecs;
              const currentSpeed =
                selected?.status === "downloading"
                  ? (selProg?.speed_bps ?? 0)
                  : 0;
              const avgSpeed =
                selProg?.avg_speed_bps ??
                (selected?.status === "completed" &&
                completedDurationSecs &&
                selected.downloaded_bytes > 0
                  ? Math.round(selected.downloaded_bytes / completedDurationSecs)
                  : 0);
              const peakSpeed = Math.max(
                selProg?.peak_speed_bps ?? 0,
                selSamples.length > 0 ? Math.max(...selSamples) : 0,
                avgSpeed
              );
              const activeConns =
                selected?.status === "downloading"
                  ? (selProg?.active_connections ?? 0)
                  : 0;

              return (
                <div>
                  {/* Inspector Tab Bar */}
                  <div className="flex h-9 items-center justify-between gap-2 px-3">
                    <div className="flex items-center gap-1">
                      <button
                        type="button"
                        onClick={() => setInspectorOpen((o) => !o)}
                        className="rounded p-1 text-[var(--text-muted)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
                        title={
                          inspectorOpen ? "Collapse inspector" : "Expand inspector"
                        }
                      >
                        {inspectorOpen ? (
                          <ChevronDown className="h-3.5 w-3.5" />
                        ) : (
                          <ChevronUp className="h-3.5 w-3.5" />
                        )}
                      </button>
                      {(
                        [
                          ["telemetry", "Overview"],
                          ["segments", `Segments (${selSegs.length})`],
                          ["graph", "Speed Graph"],
                        ] as const
                      ).map(([key, label]) => (
                        <button
                          key={key}
                          type="button"
                          onClick={() => {
                            setInspectorTab(key);
                            setInspectorOpen(true);
                          }}
                          className={`rounded px-2 py-1 text-[11px] font-medium transition-colors ${
                            inspectorTab === key && inspectorOpen
                              ? "bg-[var(--bg-surface)] font-semibold text-[var(--text-primary)] ring-1 ring-[var(--border)]"
                              : "text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
                          }`}
                        >
                          {label}
                        </button>
                      ))}
                      <button
                        type="button"
                        onClick={() => {
                          setInspectorTab("logs");
                          setInspectorOpen(true);
                        }}
                        className={`inline-flex items-center gap-1 rounded px-2 py-1 text-[11px] font-medium transition-colors ${
                          inspectorTab === "logs" && inspectorOpen
                            ? "bg-[var(--bg-surface)] font-semibold text-[var(--text-primary)] ring-1 ring-[var(--border)]"
                            : "text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
                        }`}
                      >
                        <Terminal className="h-3 w-3" />
                        Logs ({logs.length})
                        {errorLogCount > 0 && (
                          <span className="tabular-nums rounded bg-[var(--danger-soft)] px-1 text-[10px] font-semibold text-[var(--danger)]">
                            {errorLogCount} ERR
                          </span>
                        )}
                      </button>
                    </div>

                    <div className="flex items-center gap-1.5 text-[11px] text-[var(--text-muted)]">
                      {inspectorTab === "logs" && inspectorOpen ? (
                        <>
                          <button
                            type="button"
                            onClick={() => void handleCopyDiagnosticReport()}
                            className="inline-flex items-center gap-1 rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 py-0.5 text-[10px] font-medium text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
                            title="Copy Markdown Diagnostic Report + recent logs"
                          >
                            <ClipboardCopy className="h-3 w-3" />
                            Copy Report
                          </button>
                          <button
                            type="button"
                            onClick={() => void api.openLogFolder()}
                            className="inline-flex items-center gap-1 rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 py-0.5 text-[10px] font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
                            title={
                              engineInfo?.log_file_path ?? "Open log folder"
                            }
                          >
                            <FolderOpen className="h-3 w-3" />
                            Log Folder
                          </button>
                          <button
                            type="button"
                            onClick={() => {
                              void api.clearLogs();
                              setLogs([]);
                            }}
                            className="rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 py-0.5 text-[10px] text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
                          >
                            Clear
                          </button>
                        </>
                      ) : selected ? (
                        <>
                          <span className="rounded border border-[var(--border)] bg-[var(--bg-surface)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--text-secondary)]">
                            {selected.supports_range
                              ? t.inspector.multiSegment
                              : t.inspector.singleStream}
                          </span>
                          {selected.content_type && (
                            <span className="hidden truncate font-mono text-[10px] sm:inline">
                              {selected.content_type}
                            </span>
                          )}
                        </>
                      ) : null}
                    </div>
                  </div>

                  {/* Inspector Drawer Body */}
                  {inspectorOpen && (
                    <div className="border-t border-[var(--border)] px-4 py-2.5">
                      {inspectorTab === "logs" ? (
                        <div className="space-y-2">
                          <div className="flex flex-wrap items-center justify-between gap-2">
                            <div className="flex items-center gap-1">
                              {(
                                ["ALL", "ERROR", "WARN", "INFO", "DEBUG"] as const
                              ).map((lvl) => (
                                <button
                                  key={lvl}
                                  type="button"
                                  onClick={() => setLogLevelFilter(lvl)}
                                  className={`rounded px-2 py-0.5 text-[10px] font-semibold ${
                                    logLevelFilter === lvl
                                      ? "bg-[var(--btn-primary-bg)] text-[var(--btn-primary-fg)]"
                                      : "border border-[var(--border)] bg-[var(--bg-surface)] text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
                                  }`}
                                >
                                  {lvl}
                                </button>
                              ))}
                            </div>
                            <input
                              type="text"
                              value={logSearch}
                              onChange={(e) => setLogSearch(e.target.value)}
                              placeholder="Filter logs (ytdlp, error, url...)"
                              className="w-56 rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1 text-[11px] text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
                            />
                          </div>

                          <div className="max-h-36 overflow-y-auto rounded-md border border-[var(--border)] bg-[var(--bg-surface)] p-2 font-mono text-[11px]">
                            {filteredLogs.length === 0 ? (
                              <div className="py-4 text-center font-sans text-xs text-[var(--text-muted)]">
                                No log entries match this filter.
                              </div>
                            ) : (
                              [...filteredLogs].reverse().map((entry) => (
                                <div
                                  key={entry.id}
                                  className="border-b border-[var(--border)] py-1 last:border-b-0"
                                >
                                  <div className="flex items-start gap-2">
                                    <span className="tabular-nums shrink-0 text-[10px] text-[var(--text-muted)]">
                                      {entry.timestamp.slice(11, 19)}
                                    </span>
                                    <span
                                      className="shrink-0 rounded px-1 text-[10px] font-semibold"
                                      style={{
                                        backgroundColor:
                                          entry.level === "ERROR"
                                            ? "var(--danger-soft)"
                                            : entry.level === "WARN"
                                              ? "var(--warn-soft)"
                                              : entry.level === "DEBUG"
                                                ? "var(--bg-subtle)"
                                                : "var(--accent-soft)",
                                        color:
                                          entry.level === "ERROR"
                                            ? "var(--danger)"
                                            : entry.level === "WARN"
                                              ? "var(--warn)"
                                              : entry.level === "DEBUG"
                                                ? "var(--text-muted)"
                                                : "var(--accent)",
                                      }}
                                    >
                                      {entry.level}
                                    </span>
                                    <span className="shrink-0 text-[10px] text-[var(--text-muted)]">
                                      [{entry.component}]
                                    </span>
                                    <span className="min-w-0 break-all text-[var(--text-primary)]">
                                      {entry.message}
                                    </span>
                                  </div>
                                  {entry.details && (
                                    <pre className="mt-0.5 ml-16 whitespace-pre-wrap break-all text-[10px] text-[var(--danger)]">
                                      {entry.details}
                                    </pre>
                                  )}
                                </div>
                              ))
                            )}
                          </div>
                        </div>
                      ) : !selected ? (
                        <div className="py-2 text-center text-xs text-[var(--text-muted)]">
                          {t.inspector.noSelection}
                        </div>
                      ) : (
                        <>
                          {inspectorTab === "telemetry" && (
                            <div className="space-y-2.5">
                              <div className="grid grid-cols-2 gap-2 sm:grid-cols-4 lg:grid-cols-8">
                                <MetricBox
                                  label="Current"
                                  value={`${formatBytes(currentSpeed)}/s`}
                                  accent="var(--accent)"
                                />
                                <MetricBox
                                  label="Average"
                                  value={`${formatBytes(avgSpeed)}/s`}
                                  accent="var(--success)"
                                />
                                <MetricBox
                                  label="Peak"
                                  value={`${formatBytes(peakSpeed)}/s`}
                                />
                                <MetricBox
                                  label="ETA"
                                  value={
                                    selected.status === "completed"
                                      ? "Done"
                                      : formatEta(selProg?.eta_secs)
                                  }
                                />
                                <MetricBox
                                  label="Connections"
                                  value={`${activeConns} / ${selected.max_connections}`}
                                />
                                <MetricBox
                                  label="Elapsed"
                                  value={formatDuration(elapsedSecs)}
                                />
                                <MetricBox
                                  label="Started"
                                  value={formatTimestamp(selected.created_at)}
                                />
                                <MetricBox
                                  label={
                                    selected.status === "completed"
                                      ? "Finished"
                                      : "Updated"
                                  }
                                  value={formatTimestamp(selected.updated_at)}
                                />
                              </div>

                              <SegmentBar
                                segments={selSegs}
                                totalSize={selected.total_size}
                                downloadedBytes={selected.downloaded_bytes}
                                completed={selected.status === "completed"}
                                failed={
                                  selected.status === "failed" ||
                                  selected.status === "link_expired"
                                }
                              />

                              <div className="grid grid-cols-1 gap-1.5 text-[11px] text-[var(--text-muted)] sm:grid-cols-2 lg:grid-cols-3">
                                <div className="truncate">
                                  <span>{t.inspector.sourceUrl}: </span>
                                  <span className="font-mono text-[var(--text-secondary)]">
                                    {selected.final_url}
                                  </span>
                                </div>
                                <div className="truncate">
                                  <span>{t.inspector.destination}: </span>
                                  <span className="font-mono text-[var(--text-secondary)]">
                                    {selected.final_path}
                                  </span>
                                </div>
                                <div className="truncate">
                                  <span>ETag / Hash: </span>
                                  <span className="font-mono text-[var(--text-secondary)]">
                                    {selected.verified_checksum ??
                                      selected.etag ??
                                      "—"}
                                  </span>
                                </div>
                              </div>

                              {selected.error_message && (() => {
                                const diag = translateError(selected.error_message, locale);
                                return (
                                  <div
                                    className="rounded-md border px-3 py-2 text-xs"
                                    style={{
                                      borderColor:
                                        diag.severity === "warn"
                                          ? "var(--warn-border)"
                                          : "var(--danger-border)",
                                      backgroundColor:
                                        diag.severity === "warn"
                                          ? "var(--warn-soft)"
                                          : "var(--danger-soft)",
                                    }}
                                  >
                                    <div className="flex flex-wrap items-center justify-between gap-2">
                                      <div className="font-semibold text-[var(--text-primary)]">
                                        [{diag.code}] {diag.title}
                                      </div>
                                      <div className="flex items-center gap-1.5">
                                        {diag.canOpenBrowser && (
                                          <button
                                            type="button"
                                            onClick={() =>
                                              void api.openUrlInBrowser(
                                                selected.referrer_page_url ||
                                                  selected.url
                                              )
                                            }
                                            className="rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 py-0.5 text-[10px] font-medium text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
                                          >
                                            Open in Browser
                                          </button>
                                        )}
                                        {diag.canRetry && (
                                          <button
                                            type="button"
                                            onClick={() =>
                                              void api
                                                .resumeDownload(selected.id)
                                                .catch((err) =>
                                                  notify(
                                                    `Resume failed: ${String(err)}`
                                                  )
                                                )
                                            }
                                            className="rounded bg-[var(--btn-primary-bg)] px-2 py-0.5 text-[10px] font-medium text-[var(--btn-primary-fg)]"
                                          >
                                            Retry Now
                                          </button>
                                        )}
                                      </div>
                                    </div>
                                    <div className="mt-1 text-[11px] text-[var(--text-secondary)]">
                                      {diag.explanation} <strong>Fix:</strong> {diag.fix}
                                    </div>
                                  </div>
                                );
                              })()}
                            </div>
                          )}

                          {inspectorTab === "segments" && (
                            <div className="max-h-36 overflow-y-auto rounded-md border border-[var(--border)] bg-[var(--bg-surface)]">
                              {selSegs.length === 0 ? (
                                <div className="py-4 text-center text-xs text-[var(--text-muted)]">
                                  Single-stream or sidecar-managed transfer (no split byte ranges).
                                </div>
                              ) : (
                                <table className="tabular-nums w-full text-left font-mono text-[11px]">
                                  <thead className="sticky top-0 border-b border-[var(--border)] bg-[var(--bg-chrome)] font-sans text-[10px] font-semibold uppercase tracking-wide text-[var(--text-muted)]">
                                    <tr>
                                      <th className="px-2.5 py-1.5">#</th>
                                      <th className="px-2.5 py-1.5">
                                        Byte Range
                                      </th>
                                      <th className="px-2.5 py-1.5">
                                        Downloaded
                                      </th>
                                      <th className="px-2.5 py-1.5">Size</th>
                                      <th className="px-2.5 py-1.5">Progress</th>
                                      <th className="px-2.5 py-1.5">Status</th>
                                    </tr>
                                  </thead>
                                  <tbody className="divide-y divide-[var(--border)] text-[var(--text-primary)]">
                                    {selSegs.map((seg) => {
                                      const segLen = Math.max(
                                        1,
                                        seg.end - seg.start + 1
                                      );
                                      const segPct = Math.min(
                                        100,
                                        Math.round(
                                          (seg.downloaded / segLen) * 100
                                        )
                                      );
                                      return (
                                        <tr key={seg.id}>
                                          <td className="px-2.5 py-1 text-[var(--text-muted)]">
                                            #{seg.id}
                                          </td>
                                          <td className="px-2.5 py-1">
                                            {formatBytes(seg.start)} –{" "}
                                            {formatBytes(seg.end)}
                                          </td>
                                          <td className="px-2.5 py-1 font-medium text-[var(--accent)]">
                                            {formatBytes(seg.downloaded)}
                                          </td>
                                          <td className="px-2.5 py-1 text-[var(--text-secondary)]">
                                            {formatBytes(segLen)}
                                          </td>
                                          <td className="px-2.5 py-1">
                                            {segPct}%
                                          </td>
                                          <td className="px-2.5 py-1 font-sans">
                                            <span
                                              className="rounded px-1.5 py-0.5 text-[10px] font-semibold"
                                              style={{
                                                backgroundColor:
                                                  seg.status === "completed"
                                                    ? "var(--success-soft)"
                                                    : seg.status === "active"
                                                      ? "var(--accent-soft)"
                                                      : "var(--bg-subtle)",
                                                color:
                                                  seg.status === "completed"
                                                    ? "var(--success)"
                                                    : seg.status === "active"
                                                      ? "var(--accent)"
                                                      : "var(--text-muted)",
                                              }}
                                            >
                                              {seg.status}
                                            </span>
                                          </td>
                                        </tr>
                                      );
                                    })}
                                  </tbody>
                                </table>
                              )}
                            </div>
                          )}

                          {inspectorTab === "graph" && (() => {
                            const effectiveMode: "global" | "selected" =
                              chartMode === "auto"
                                ? selected?.status === "downloading" &&
                                  selSamples.length > 0
                                  ? "selected"
                                  : "global"
                                : chartMode;
                            const graphSamples =
                              effectiveMode === "global"
                                ? globalSpeedHistory
                                : selSamples;
                            const graphRaw =
                              effectiveMode === "selected"
                                ? (rawSpeedHistory[selected?.id ?? ""] ?? [])
                                : undefined;
                            const gCur =
                              effectiveMode === "global"
                                ? totalLiveSpeed
                                : currentSpeed;
                            const gAvg =
                              graphSamples.length > 0
                                ? Math.round(
                                    graphSamples.reduce((a, b) => a + b, 0) /
                                      graphSamples.length
                                  )
                                : avgSpeed;
                            const gPeak = Math.max(
                              0,
                              ...graphSamples,
                              effectiveMode === "selected" ? peakSpeed : 0
                            );
                            return (
                              <div className="grid grid-cols-1 items-center gap-3 md:grid-cols-4">
                                <div className="md:col-span-3">
                                  <SpeedSparkline
                                    samples={graphSamples}
                                    rawSamples={graphRaw}
                                    mode={effectiveMode}
                                    onChangeMode={(m) => setChartMode(m)}
                                    label={
                                      effectiveMode === "global"
                                        ? `All Active Transfers (${categoryCounts.active})`
                                        : selected?.filename
                                    }
                                    retryCount={
                                      effectiveMode === "selected"
                                        ? (selProg?.retry_count ?? 0)
                                        : 0
                                    }
                                    activeConnections={
                                      effectiveMode === "selected"
                                        ? activeConns
                                        : undefined
                                    }
                                  />
                                </div>
                                <div className="grid grid-cols-3 gap-2 md:grid-cols-1">
                                  <MetricBox
                                    label="Current Speed"
                                    value={`${formatBytes(gCur)}/s`}
                                    accent="var(--accent)"
                                  />
                                  <MetricBox
                                    label="Average Speed"
                                    value={`${formatBytes(gAvg)}/s`}
                                    accent="var(--success)"
                                  />
                                  <MetricBox
                                    label="Peak Speed"
                                    value={`${formatBytes(gPeak)}/s`}
                                  />
                                </div>
                              </div>
                            );
                          })()}
                        </>
                      )}
                    </div>
                  )}
                </div>
              );
            })()}
          </section>
        </main>
      </div>

      {showAdd && (
        <AddDownloadModal
          key={addModalKey}
          locale={locale}
          defaultDir={engineInfo?.default_download_dir ?? ""}
          defaultConnections={engineInfo?.default_max_connections ?? 8}
          defaultMaxConcurrent={engineInfo?.max_concurrent_downloads ?? 3}
          initialTab={addInitialTab}
          initialUrl={addInitialUrl}
          initialFilename={addInitialFilename}
          initialReferrer={addInitialReferrer}
          initialHeaders={addInitialHeaders}
          initialBatchText={addInitialBatchText}
          autoProbe={addAutoProbe}
          onClose={() => setShowAdd(false)}
          onSubmit={handleAdd}
          onMaxConcurrentUpdated={(maxC) =>
            setEngineInfo((prev) =>
              prev ? { ...prev, max_concurrent_downloads: maxC } : prev
            )
          }
          onNotify={notify}
        />
      )}

      {refreshTarget && (
        <RefreshLinkModal
          locale={locale}
          record={refreshTarget}
          onClose={() => setRefreshTarget(null)}
          onRefresh={handleRefreshLink}
        />
      )}

      {showSettings && (
        <SettingsModal
          locale={locale}
          darkMode={darkMode}
          engineInfo={engineInfo}
          scheduledTime={scheduledTime}
          onChangeLocale={setLocale}
          onToggleDark={setDarkMode}
          onSaveSettings={handleSaveSettings}
          onResetOptimal={handleResetOptimal}
          onClose={() => setShowSettings(false)}
        />
      )}

      {interceptQueue.length > 0 && (
        <InterceptQueueModal
          items={interceptQueue}
          recordsById={recordsById}
          progressById={liveProgress}
          onUpdateItem={handleUpdateInterceptItem}
          onCommitOne={handleCommitInterceptOne}
          onCancelOne={handleCancelInterceptOne}
          onCommitAll={handleCommitInterceptAll}
          onCancelAll={handleCancelInterceptAll}
        />
      )}

      {bulkDeleteOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-4"
          style={{ backgroundColor: "var(--backdrop)" }}
        >
          <div className="w-full max-w-md rounded-lg border border-[var(--border)] bg-[var(--bg-surface)] p-5 shadow-xl">
            <h3 className="text-sm font-semibold text-[var(--text-primary)]">
              Remove {selectedIds.size} Selected Download(s)?
            </h3>
            <p className="mt-1 text-xs text-[var(--text-secondary)]">
              Choose whether to remove entries only from Vayulyn history or also delete the actual files on disk.
            </p>
            <label className="mt-3 flex cursor-pointer items-center gap-2 text-xs text-[var(--text-secondary)]">
              <input
                type="checkbox"
                checked={bulkDeleteWithFiles}
                onChange={(e) => setBulkDeleteWithFiles(e.target.checked)}
                className="accent-[var(--danger)]"
              />
              <span>Also delete downloaded / partial files from disk</span>
            </label>
            <div className="mt-4 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setBulkDeleteOpen(false)}
                className="rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3 py-1.5 text-xs font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
              >
                {t.actions.cancel}
              </button>
              <button
                type="button"
                onClick={() => void handleConfirmBulkDelete()}
                className="rounded-md px-3 py-1.5 text-xs font-medium text-white hover:opacity-90"
                style={{ backgroundColor: "var(--danger)" }}
              >
                {bulkDeleteWithFiles
                  ? `Delete Files & History (${selectedIds.size})`
                  : `Remove History Only (${selectedIds.size})`}
              </button>
            </div>
          </div>
        </div>
      )}

      {contextMenu && (
        <div
          className="fixed z-50 w-52 rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] py-1 text-xs shadow-lg"
          style={{ left: contextMenu.x, top: contextMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          {contextMenu.record.status === "downloading" ? (
            <button
              type="button"
              onClick={() => {
                void api.pauseDownload(contextMenu.record.id);
                setContextMenu(null);
              }}
              className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
            >
              <Pause className="h-3.5 w-3.5" /> Pause
            </button>
          ) : (
            <button
              type="button"
              onClick={() => {
                void api
                  .resumeDownload(contextMenu.record.id)
                  .catch((err) => notify(`Resume failed: ${String(err)}`));
                setContextMenu(null);
              }}
              className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
            >
              <Play className="h-3.5 w-3.5" /> Resume / Start
            </button>
          )}
          <button
            type="button"
            onClick={() => {
              void handleRedownload(contextMenu.record);
              setContextMenu(null);
            }}
            className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
          >
            <RefreshCw className="h-3.5 w-3.5" /> Redownload from 0%
          </button>
          <button
            type="button"
            onClick={() => {
              setRefreshTarget(contextMenu.record);
              setContextMenu(null);
            }}
            className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
          >
            <Globe className="h-3.5 w-3.5" /> Refresh Link
          </button>
          <button
            type="button"
            onClick={() => {
              void api.openUrlInBrowser(
                contextMenu.record.referrer_page_url || contextMenu.record.url
              );
              setContextMenu(null);
            }}
            className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
          >
            <ExternalLink className="h-3.5 w-3.5" /> Open in Browser
          </button>
          {contextMenu.record.status === "completed" && (
            <>
              <div className="my-1 border-t border-[var(--border)]" />
              <button
                type="button"
                onClick={() => {
                  void api.openFileInOs(contextMenu.record.final_path);
                  setContextMenu(null);
                }}
                className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
              >
                <ExternalLink className="h-3.5 w-3.5" /> Open File
              </button>
              <button
                type="button"
                onClick={() => {
                  void api.revealInExplorer(contextMenu.record.final_path);
                  setContextMenu(null);
                }}
                className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
              >
                <FolderOpen className="h-3.5 w-3.5" /> Show in Folder
              </button>
            </>
          )}
          <div className="my-1 border-t border-[var(--border)]" />
          <button
            type="button"
            onClick={() => {
              void handleCopyUrl(contextMenu.record.url);
              setContextMenu(null);
            }}
            className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
          >
            <Copy className="h-3.5 w-3.5" /> Copy URL
          </button>
          <button
            type="button"
            onClick={() => {
              void api
                .deleteDownload(contextMenu.record.id, false)
                .then(() => notify("Removed from history (file kept)."));
              setContextMenu(null);
            }}
            className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
          >
            <Trash2 className="h-3.5 w-3.5" /> Remove (History Only)
          </button>
          <button
            type="button"
            onClick={() => {
              setDeleteWithFile(true);
              setDeleteTarget(contextMenu.record);
              setContextMenu(null);
            }}
            className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-[var(--danger)] hover:bg-[var(--danger-soft)]"
          >
            <Trash2 className="h-3.5 w-3.5" /> Delete With File
          </button>
        </div>
      )}

      {deleteTarget && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-4"
          style={{ backgroundColor: "var(--backdrop)" }}
        >
          <div className="w-full max-w-md rounded-lg border border-[var(--border)] bg-[var(--bg-surface)] p-5 shadow-xl">
            <div className="flex items-start gap-3">
              <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-md border border-[var(--danger-border)] bg-[var(--danger-soft)] text-[var(--danger)]">
                <AlertTriangle className="h-4 w-4" />
              </div>
              <div className="min-w-0 flex-1">
                <h3 className="text-sm font-semibold text-[var(--text-primary)]">
                  Remove Download?
                </h3>
                <p className="mt-1 break-words text-xs text-[var(--text-secondary)]">
                  <strong className="text-[var(--text-primary)]">
                    {deleteTarget.filename}
                  </strong>
                  {["downloading", "queued", "probing", "verifying"].includes(
                    deleteTarget.status
                  )
                    ? " is still active. Removing it will cancel the transfer immediately."
                    : " will be removed from the Vayulyn list."}
                </p>
                <label className="mt-3 flex cursor-pointer items-center gap-2 text-xs text-[var(--text-secondary)]">
                  <input
                    type="checkbox"
                    checked={deleteWithFile}
                    onChange={(e) => setDeleteWithFile(e.target.checked)}
                    className="accent-[var(--danger)]"
                  />
                  <span>Also delete downloaded / partial file from disk</span>
                </label>
              </div>
            </div>
            <div className="mt-4 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setDeleteTarget(null)}
                className="rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3 py-1.5 text-xs font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
              >
                {t.actions.cancel}
              </button>
              <button
                type="button"
                onClick={() => void handleConfirmDelete()}
                className="rounded-md px-3 py-1.5 text-xs font-medium text-white hover:opacity-90"
                style={{ backgroundColor: "var(--danger)" }}
              >
                {deleteWithFile ? "Delete File & Entry" : "Remove Entry"}
              </button>
            </div>
          </div>
        </div>
      )}

      {closeConfirmCount !== null && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-4"
          style={{ backgroundColor: "var(--backdrop)" }}
        >
          <div className="w-full max-w-md rounded-lg border border-[var(--border)] bg-[var(--bg-surface)] p-5 shadow-xl">
            <div className="flex items-start gap-3">
              <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-md border border-[var(--warn-border)] bg-[var(--warn-soft)] text-[var(--warn)]">
                <AlertTriangle className="h-4 w-4" />
              </div>
              <div className="min-w-0 flex-1">
                <h3 className="text-sm font-semibold text-[var(--text-primary)]">
                  {closeConfirmCount} Active Download(s) Running
                </h3>
                <p className="mt-1 text-xs leading-relaxed text-[var(--text-secondary)]">
                  Do you want to minimize Vayulyn to the System Tray so downloads keep running, or pause all transfers and quit safely?
                </p>
              </div>
            </div>
            <div className="mt-4 flex flex-wrap justify-end gap-2">
              <button
                type="button"
                onClick={() => setCloseConfirmCount(null)}
                className="rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3 py-1.5 text-xs font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
              >
                {t.actions.cancel}
              </button>
              <button
                type="button"
                onClick={() => {
                  setCloseConfirmCount(null);
                  void api.hideToTray();
                }}
                className="rounded-md border border-[var(--accent-border)] bg-[var(--accent-soft)] px-3 py-1.5 text-xs font-medium text-[var(--accent)] hover:opacity-90"
              >
                Minimize to Tray
              </button>
              <button
                type="button"
                onClick={() => {
                  setCloseConfirmCount(null);
                  void api.safeQuitApp();
                }}
                className="rounded-md bg-[var(--btn-primary-bg)] px-3 py-1.5 text-xs font-medium text-[var(--btn-primary-fg)] hover:bg-[var(--btn-primary-hover)]"
              >
                Pause All &amp; Quit
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

const RowIconBtn: React.FC<{
  onClick: () => void;
  title: string;
  danger?: boolean;
  children: React.ReactNode;
}> = ({ onClick, title, danger, children }) => (
  <button
    type="button"
    onClick={onClick}
    title={title}
    className={`rounded-md p-1.5 transition-colors ${
      danger
        ? "text-[var(--text-muted)] hover:bg-[var(--danger-soft)] hover:text-[var(--danger)]"
        : "text-[var(--text-muted)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
    }`}
  >
    {children}
  </button>
);

const MetricBox: React.FC<{
  label: string;
  value: string;
  accent?: string;
}> = ({ label, value, accent }) => (
  <div className="rounded-md border border-[var(--border)] bg-[var(--bg-surface)] px-2.5 py-1.5">
    <div className="text-[10px] font-medium text-[var(--text-muted)]">
      {label}
    </div>
    <div
      className="tabular-nums truncate font-mono text-xs font-semibold"
      style={{ color: accent ?? "var(--text-primary)" }}
    >
      {value}
    </div>
  </div>
);

const StatusBadge: React.FC<{
  status: DownloadRecord["status"];
  label: string;
}> = ({ status, label }) => {
  const colorMap: Record<
    DownloadRecord["status"],
    { bg: string; fg: string; dot: string }
  > = {
    queued: {
      bg: "var(--bg-subtle)",
      fg: "var(--text-secondary)",
      dot: "var(--text-muted)",
    },
    probing: {
      bg: "var(--accent-soft)",
      fg: "var(--accent)",
      dot: "var(--accent)",
    },
    downloading: {
      bg: "var(--accent-soft)",
      fg: "var(--accent)",
      dot: "var(--accent)",
    },
    verifying: {
      bg: "var(--accent-soft)",
      fg: "var(--accent)",
      dot: "var(--accent)",
    },
    paused: {
      bg: "var(--warn-soft)",
      fg: "var(--warn)",
      dot: "var(--warn)",
    },
    completed: {
      bg: "var(--success-soft)",
      fg: "var(--success)",
      dot: "var(--success)",
    },
    failed: {
      bg: "var(--danger-soft)",
      fg: "var(--danger)",
      dot: "var(--danger)",
    },
    link_expired: {
      bg: "var(--warn-soft)",
      fg: "var(--warn)",
      dot: "var(--warn)",
    },
  };
  const c = colorMap[status] ?? colorMap.failed;
  return (
    <span
      className="inline-flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 text-[10px] font-semibold"
      style={{ backgroundColor: c.bg, color: c.fg }}
    >
      <span
        className="h-1.5 w-1.5 rounded-full"
        style={{ backgroundColor: c.dot }}
      />
      {label || status}
    </span>
  );
};
