import React, { useEffect, useMemo, useState } from "react";
import {
  Activity,
  Archive,
  CheckCircle2,
  ClipboardCopy,
  ClipboardPaste,
  Clock,
  Cpu,
  Download,
  ExternalLink,
  FileArchive,
  FileText,
  Film,
  FolderOpen,
  Gauge,
  Globe,
  Pause,
  Play,
  Plus,
  RefreshCw,
  Search,
  Settings,
  ShieldCheck,
  Terminal,
  Trash2,
  Waves,
} from "lucide-react";
import { api, formatBytes, formatDuration, formatEta, formatTimestamp } from "./api";
import { AddDownloadModal } from "./components/AddDownloadModal";
import { RefreshLinkModal } from "./components/RefreshLinkModal";
import { SegmentBar } from "./components/SegmentBar";
import { SettingsModal } from "./components/SettingsModal";
import { SpeedSparkline } from "./components/SpeedSparkline";
import { translations, type Locale } from "./i18n";
import type {
  AddDownloadPayload,
  DownloadEvent,
  DownloadProgress,
  DownloadRecord,
  EngineInfo,
  EngineSettingsPayload,
  LogEntry,
  LogLevel,
  Segment,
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

function classifyExt(filename: string): CategoryKey | null {
  const ext = filename.split(".").pop()?.toLowerCase() ?? "";
  if (["mp4", "mkv", "webm", "mov", "avi", "m3u8", "ts"].includes(ext)) return "video";
  if (["zip", "rar", "7z", "tar", "gz", "xz", "zst"].includes(ext)) return "archive";
  if (["exe", "msi", "apk", "appimage", "deb", "rpm", "iso", "dmg"].includes(ext))
    return "program";
  if (["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "epub", "txt", "md"].includes(ext))
    return "document";
  return null;
}

export default function App() {
  const [locale, setLocale] = useState<Locale>("en");
  const [darkMode, setDarkMode] = useState(true);
  const [engineInfo, setEngineInfo] = useState<EngineInfo | null>(null);
  const [downloads, setDownloads] = useState<DownloadRecord[]>([]);
  const [liveProgress, setLiveProgress] = useState<
    Record<string, DownloadProgress>
  >({});
  const [speedHistory, setSpeedHistory] = useState<Record<string, number[]>>(
    {}
  );
  const [savedSegments, setSavedSegments] = useState<Record<string, Segment[]>>(
    {}
  );
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [category, setCategory] = useState<CategoryKey>("all");
  const [search, setSearch] = useState("");
  const [showAdd, setShowAdd] = useState(false);
  const [addInitialTab, setAddInitialTab] = useState<"direct" | "media" | "batch">("direct");
  const [addInitialUrl, setAddInitialUrl] = useState("");
  const [addInitialFilename, setAddInitialFilename] = useState("");
  const [addInitialReferrer, setAddInitialReferrer] = useState("");
  const [addInitialHeaders, setAddInitialHeaders] = useState<Record<string, string> | undefined>(undefined);
  const [addInitialBatchText, setAddInitialBatchText] = useState("");
  const [addAutoProbe, setAddAutoProbe] = useState(false);
  const [addModalKey, setAddModalKey] = useState(0);
  const [showSettings, setShowSettings] = useState(false);
  const [refreshTarget, setRefreshTarget] = useState<DownloadRecord | null>(
    null
  );
  const [scheduledTime, setScheduledTime] = useState("");
  const [inspectorTab, setInspectorTab] = useState<
    "telemetry" | "segments" | "graph" | "logs"
  >("telemetry");
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [logLevelFilter, setLogLevelFilter] = useState<"ALL" | LogLevel>("ALL");
  const [logSearch, setLogSearch] = useState("");
  const [toast, setToast] = useState<string | null>(null);

  const t = translations[locale];

  const notify = (msg: string) => {
    setToast(msg);
    setTimeout(() => setToast((cur) => (cur === msg ? null : cur)), 4500);
  };

  useEffect(() => {
    document.documentElement.classList.toggle("dark", darkMode);
  }, [darkMode]);

  // Queue Scheduler ticker (checks every 15s if HH:MM matches)
  useEffect(() => {
    if (!scheduledTime) return;
    const timer = setInterval(() => {
      const now = new Date();
      const hh = String(now.getHours()).padStart(2, "0");
      const mm = String(now.getMinutes()).padStart(2, "0");
      if (`${hh}:${mm}` === scheduledTime) {
        setScheduledTime("");
        void api.startAllQueued().then((count) => {
          notify(`Scheduler triggered: started ${count} queued download(s)!`);
        });
      }
    }, 15_000);
    return () => clearInterval(timer);
  }, [scheduledTime]);

  useEffect(() => {
    let mounted = true;
    const bootstrap = async () => {
      try {
        const [info, list, recentLogs] = await Promise.all([
          api.getEngineInfo(),
          api.listDownloads(),
          api.getRecentLogs(300),
        ]);
        if (!mounted) return;
        setEngineInfo(info);
        setDownloads(list);
        setLogs(recentLogs);
        if (list.length > 0) setSelectedId(list[0].id);
      } catch (err) {
        console.error("Failed to bootstrap Vayulyn:", err);
      }
    };
    void bootstrap();

    const onWindowError = (evt: ErrorEvent) => {
      void api.logFrontendEvent("ERROR", "ui", evt.message || "Unhandled UI error", evt.error?.stack);
    };
    const onUnhandledRejection = (evt: PromiseRejectionEvent) => {
      void api.logFrontendEvent("ERROR", "ui", "Unhandled promise rejection", String(evt.reason));
    };
    window.addEventListener("error", onWindowError);
    window.addEventListener("unhandledrejection", onUnhandledRejection);

    let unlistenEvents: (() => void) | undefined;
    let unlistenMedia: (() => void) | undefined;
    let unlistenIntercept: (() => void) | undefined;
    let unlistenBatch: (() => void) | undefined;
    let unlistenToast: (() => void) | undefined;
    let unlistenLog: (() => void) | undefined;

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
                    }
                  : d
              )
            );
            break;
          case "progress":
            setLiveProgress((prev) => ({ ...prev, [evt.download_id]: evt }));
            setSpeedHistory((prev) => {
              const next = [...(prev[evt.download_id] ?? []), evt.speed_bps];
              return { ...prev, [evt.download_id]: next.slice(-30) };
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
        setAddInitialTab("direct");
        setAddInitialUrl(payload.url);
        setAddInitialFilename(payload.filename ?? "");
        setAddInitialReferrer(payload.referrer_page_url ?? "");
        setAddInitialHeaders(payload.headers);
        setAddInitialBatchText("");
        setAddAutoProbe(true);
        setAddModalKey((k) => k + 1);
        setShowAdd(true);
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
      const isVideoSite = /(youtube\.com|youtu\.be|tiktok\.com|instagram\.com|vimeo\.com|twitch\.tv|x\.com)/i.test(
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

  const filteredDownloads = useMemo(() => {
    const q = search.trim().toLowerCase();
    return downloads.filter((d) => {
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
  }, [downloads, category, search]);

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
    notify("Engine configuration & tuning saved to settings.json.");
  };

  const handleResetOptimal = async (): Promise<EngineInfo> => {
    const optimal = await api.resetOptimalSettings();
    setEngineInfo(optimal);
    setScheduledTime("");
    notify("Restored Vayulyn benchmarked optimal defaults.");
    return optimal;
  };

  const handleCopyDiagnosticReport = async () => {
    try {
      const report = await api.getDiagnosticReport();
      await navigator.clipboard.writeText(report);
      notify("Diagnostic report copied to clipboard! Ready to paste for debugging.");
    } catch (err) {
      notify(`Failed to copy diagnostic report: ${String(err)}`);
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

  const sidebarItems: {
    key: CategoryKey;
    icon: React.ReactNode;
    label: string;
  }[] = [
    { key: "all", icon: <Download className="h-4 w-4" />, label: t.categories.all },
    { key: "active", icon: <Activity className="h-4 w-4" />, label: t.categories.active },
    { key: "completed", icon: <CheckCircle2 className="h-4 w-4" />, label: t.categories.completed },
    { key: "paused", icon: <Pause className="h-4 w-4" />, label: t.categories.paused },
    { key: "video", icon: <Film className="h-4 w-4" />, label: t.categories.video },
    { key: "archive", icon: <Archive className="h-4 w-4" />, label: t.categories.archive },
    { key: "program", icon: <Cpu className="h-4 w-4" />, label: t.categories.program },
    { key: "document", icon: <FileText className="h-4 w-4" />, label: t.categories.document },
  ];

  return (
    <div
      className={`flex h-screen flex-col ${
        darkMode
          ? "bg-slate-950 text-slate-100"
          : "bg-slate-100 text-slate-900"
      }`}
    >
      {/* Top Toolbar */}
      <header
        className={`flex items-center justify-between border-b px-4 py-3 ${
          darkMode
            ? "border-slate-800/90 bg-slate-900/80"
            : "border-slate-200 bg-white"
        }`}
      >
        <div className="flex items-center gap-3">
          <div className="flex h-9 w-9 items-center justify-center rounded-xl bg-gradient-to-br from-cyan-400 via-sky-500 to-indigo-600 text-slate-950 shadow-lg shadow-cyan-500/20">
            <Waves className="h-5 w-5" />
          </div>
          <div>
            <div className="flex items-center gap-2">
              <h1 className="text-base font-bold tracking-tight">Vayulyn</h1>
              <span className="rounded-md bg-cyan-500/15 px-1.5 py-0.5 font-mono text-[10px] font-semibold text-cyan-400">
                v{engineInfo?.version ?? "0.7.0"}
              </span>
              {scheduledTime && (
                <span className="inline-flex items-center gap-1 rounded-md bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-amber-300">
                  <Clock className="h-3 w-3" /> {scheduledTime}
                </span>
              )}
            </div>
            <p className="text-[11px] text-slate-400">{t.tagline}</p>
          </div>
        </div>

        <div className="flex items-center gap-2">
          <div className="relative hidden w-56 md:block">
            <Search className="pointer-events-none absolute top-2.5 left-3 h-3.5 w-3.5 text-slate-400" />
            <input
              type="text"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder={t.searchPlaceholder}
              className={`w-full rounded-xl border py-1.5 pr-3 pl-8 text-xs outline-none focus:border-cyan-500 ${
                darkMode
                  ? "border-slate-800 bg-slate-950 text-slate-100"
                  : "border-slate-300 bg-slate-50 text-slate-900"
              }`}
            />
          </div>

          <button
            type="button"
            onClick={() => void handlePasteClipboard()}
            className="inline-flex items-center gap-1 rounded-xl border border-slate-700/80 px-2.5 py-1.5 text-xs font-medium text-slate-300 hover:border-cyan-500/60 hover:text-cyan-300"
            title="Grab URL from Clipboard (Direct, YouTube/1000+ Sites, or Batch)"
          >
            <ClipboardPaste className="h-3.5 w-3.5" />
            Paste URL
          </button>

          <button
            type="button"
            onClick={() => setLocale(locale === "en" ? "id" : "en")}
            className="inline-flex items-center gap-1 rounded-xl border border-slate-700/80 px-2.5 py-1.5 text-xs font-medium text-slate-300 hover:border-cyan-500/60 hover:text-cyan-300"
            title="Switch Language (EN / ID)"
          >
            <Globe className="h-3.5 w-3.5" />
            {locale.toUpperCase()}
          </button>

          <button
            type="button"
            onClick={() => setShowSettings(true)}
            className="rounded-xl border border-slate-700/80 p-1.5 text-slate-300 hover:border-cyan-500/60 hover:text-cyan-300"
            title={t.settings}
          >
            <Settings className="h-4 w-4" />
          </button>

          <button
            type="button"
            onClick={() => {
              setAddInitialTab("direct");
              setAddInitialUrl("");
              setShowAdd(true);
            }}
            className="inline-flex items-center gap-1.5 rounded-xl bg-gradient-to-r from-cyan-400 to-sky-500 px-3.5 py-1.5 text-xs font-semibold text-slate-950 shadow-lg shadow-cyan-500/20 hover:brightness-110"
          >
            <Plus className="h-4 w-4" />
            {t.newDownload}
          </button>
        </div>
      </header>

      {toast && (
        <div className="border-b border-cyan-500/30 bg-cyan-950/60 px-4 py-2 text-xs text-cyan-200">
          {toast}
        </div>
      )}

      {/* Main Content */}
      <div className="flex min-h-0 flex-1">
        {/* Sidebar */}
        <aside
          className={`flex w-52 shrink-0 flex-col border-r p-3 ${
            darkMode
              ? "border-slate-800/90 bg-slate-900/40"
              : "border-slate-200 bg-white/70"
          }`}
        >
          <nav className="space-y-1">
            {sidebarItems.map((item) => {
              const active = category === item.key;
              return (
                <button
                  key={item.key}
                  type="button"
                  onClick={() => setCategory(item.key)}
                  className={`flex w-full items-center gap-2.5 rounded-xl px-3 py-2 text-left text-xs font-medium transition-colors ${
                    active
                      ? "bg-cyan-500/15 text-cyan-400"
                      : "text-slate-400 hover:bg-slate-800/60 hover:text-slate-200"
                  }`}
                >
                  {item.icon}
                  <span className="truncate">{item.label}</span>
                </button>
              );
            })}
          </nav>

          <div className="mt-auto space-y-1 rounded-xl border border-slate-800/80 bg-slate-900/70 p-3 text-xs">
            <div className="flex items-center justify-between text-slate-400">
              <span className="inline-flex items-center gap-1.5">
                <Gauge className="h-3.5 w-3.5 text-cyan-400" />
                Speed
              </span>
              <span className="font-mono font-semibold text-cyan-300">
                {formatBytes(totalLiveSpeed)}/s
              </span>
            </div>
            {engineInfo?.global_speed_limit_bps ? (
              <div className="text-[11px] text-amber-400">
                Cap: {formatBytes(engineInfo.global_speed_limit_bps)}/s
              </div>
            ) : null}
            <div className="text-[10px] text-slate-500">
              Bridge: 127.0.0.1:47892
            </div>
          </div>
        </aside>

        {/* Queue List + Inspector */}
        <main className="flex min-w-0 flex-1 flex-col">
          <div className="flex-1 overflow-y-auto p-4">
            {filteredDownloads.length === 0 ? (
              <div className="flex h-full flex-col items-center justify-center text-center">
                <div className="mb-4 flex h-14 w-14 items-center justify-center rounded-2xl bg-cyan-500/10 text-cyan-400 ring-1 ring-cyan-500/20">
                  <Waves className="h-7 w-7" />
                </div>
                <h2 className="text-base font-semibold">{t.emptyTitle}</h2>
                <p className="mt-1.5 max-w-md text-xs leading-relaxed text-slate-400">
                  {t.emptyHint}
                </p>
                <div className="mt-5 flex gap-2">
                  <button
                    type="button"
                    onClick={() => {
                      setAddInitialTab("direct");
                      setAddInitialUrl("");
                      setShowAdd(true);
                    }}
                    className="inline-flex items-center gap-1.5 rounded-xl bg-cyan-500 px-4 py-2 text-xs font-semibold text-slate-950 hover:bg-cyan-400"
                  >
                    <Plus className="h-4 w-4" />
                    {t.newDownload}
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setAddInitialTab("media");
                      setAddInitialUrl("");
                      setShowAdd(true);
                    }}
                    className="inline-flex items-center gap-1.5 rounded-xl border border-slate-700 bg-slate-900 px-4 py-2 text-xs font-semibold text-slate-200 hover:bg-slate-800"
                  >
                    <Film className="h-4 w-4 text-cyan-400" />
                    Video (1,000+ Sites)
                  </button>
                </div>
              </div>
            ) : (
              <div className="space-y-2.5">
                {filteredDownloads.map((dl) => {
                  const prog = liveProgress[dl.id];
                  const segs = prog?.segments ?? savedSegments[dl.id] ?? [];
                  const isSelected = dl.id === selectedId;
                  const isZip = dl.filename.toLowerCase().endsWith(".zip");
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
                      onClick={() => setSelectedId(dl.id)}
                      className={`cursor-pointer rounded-2xl border p-3.5 transition-all ${
                        isSelected
                          ? "border-cyan-500/60 bg-slate-900/95 shadow-lg shadow-cyan-950/30"
                          : darkMode
                            ? "border-slate-800/80 bg-slate-900/50 hover:border-slate-700"
                            : "border-slate-200 bg-white hover:border-slate-300"
                      }`}
                    >
                      <div className="flex items-start justify-between gap-3">
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center gap-2">
                            <span className="truncate text-sm font-semibold">
                              {dl.filename}
                            </span>
                            <StatusBadge
                              status={dl.status}
                              label={t.status[dl.status]}
                            />
                            {dl.verified_checksum && (
                              <span
                                className="inline-flex items-center gap-1 rounded-full bg-emerald-500/15 px-2 py-0.5 text-[10px] font-medium text-emerald-300"
                                title={dl.verified_checksum}
                              >
                                <ShieldCheck className="h-3 w-3" />
                                Verified
                              </span>
                            )}
                          </div>
                          <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-slate-400">
                            <span className="font-mono">
                              {formatBytes(dl.downloaded_bytes)} /{" "}
                              {formatBytes(dl.total_size)} ({pct}%)
                            </span>
                            {dl.status === "downloading" && prog && (
                              <>
                                <span className="font-mono text-cyan-400">
                                  {formatBytes(prog.speed_bps)}/s
                                </span>
                                {prog.avg_speed_bps ? (
                                  <span className="font-mono text-slate-400">
                                    avg {formatBytes(prog.avg_speed_bps)}/s
                                  </span>
                                ) : null}
                                <span>ETA {formatEta(prog.eta_secs)}</span>
                                <span>
                                  {prog.active_connections}/{dl.max_connections} conns
                                </span>
                              </>
                            )}
                          </div>
                        </div>

                        <div
                          className="flex shrink-0 items-center gap-1"
                          onClick={(e) => e.stopPropagation()}
                        >
                          {dl.status === "downloading" ? (
                            <button
                              type="button"
                              onClick={() => void api.pauseDownload(dl.id)}
                              className="rounded-lg bg-slate-800 p-1.5 text-amber-300 hover:bg-slate-700"
                              title={t.actions.pause}
                            >
                              <Pause className="h-3.5 w-3.5" />
                            </button>
                          ) : dl.status === "completed" ? (
                            <>
                              {isZip && (
                                <button
                                  type="button"
                                  onClick={() =>
                                    void handleExtractZip(dl.final_path)
                                  }
                                  className="rounded-lg bg-slate-800 p-1.5 text-violet-300 hover:bg-slate-700"
                                  title="Extract ZIP safely"
                                >
                                  <FileArchive className="h-3.5 w-3.5" />
                                </button>
                              )}
                              <button
                                type="button"
                                onClick={() =>
                                  void api.openFileInOs(dl.final_path)
                                }
                                className="rounded-lg bg-slate-800 p-1.5 text-emerald-300 hover:bg-slate-700"
                                title={t.actions.openFile}
                              >
                                <ExternalLink className="h-3.5 w-3.5" />
                              </button>
                              <button
                                type="button"
                                onClick={() =>
                                  void api.revealInExplorer(dl.final_path)
                                }
                                className="rounded-lg bg-slate-800 p-1.5 text-cyan-300 hover:bg-slate-700"
                                title={t.actions.openFolder}
                              >
                                <FolderOpen className="h-3.5 w-3.5" />
                              </button>
                            </>
                          ) : (
                            <button
                              type="button"
                              onClick={() => void api.resumeDownload(dl.id)}
                              className="rounded-lg bg-slate-800 p-1.5 text-cyan-300 hover:bg-slate-700"
                              title={t.actions.resume}
                            >
                              <Play className="h-3.5 w-3.5" />
                            </button>
                          )}

                          {(dl.status === "link_expired" ||
                            dl.status === "failed" ||
                            dl.status === "paused") && (
                            <button
                              type="button"
                              onClick={() => setRefreshTarget(dl)}
                              className="rounded-lg bg-slate-800 p-1.5 text-amber-300 hover:bg-slate-700"
                              title={t.actions.refreshLink}
                            >
                              <RefreshCw className="h-3.5 w-3.5" />
                            </button>
                          )}

                          <button
                            type="button"
                            onClick={() =>
                              void api.deleteDownload(dl.id, false)
                            }
                            className="rounded-lg bg-slate-800 p-1.5 text-rose-400 hover:bg-slate-700"
                            title={t.actions.delete}
                          >
                            <Trash2 className="h-3.5 w-3.5" />
                          </button>
                        </div>
                      </div>

                      <div className="mt-2.5">
                        <SegmentBar
                          segments={segs}
                          totalSize={dl.total_size}
                          downloadedBytes={dl.downloaded_bytes}
                          completed={dl.status === "completed"}
                        />
                      </div>

                      {dl.error_message && (
                        <div className="mt-2 truncate text-[11px] text-rose-400">
                          {dl.error_message}
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            )}
          </div>

          {/* Pro Bottom Transfer Inspector + Live Diagnostics Console */}
          <section
            className={`shrink-0 border-t px-4 py-3 ${
              darkMode
                ? "border-slate-800/90 bg-slate-900/80"
                : "border-slate-200 bg-white"
            }`}
          >
            {(() => {
              const selProg = selected ? liveProgress[selected.id] : undefined;
              const selSegs = selected
                ? (selProg?.segments ?? savedSegments[selected.id] ?? [])
                : [];
              const selSamples = selected ? (speedHistory[selected.id] ?? []) : [];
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
                <div className="space-y-2.5">
                  {/* Inspector Header & Tabs */}
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex items-center gap-1.5">
                      <button
                        type="button"
                        onClick={() => setInspectorTab("telemetry")}
                        className={`rounded-lg px-2.5 py-1 text-[11px] font-semibold transition ${
                          inspectorTab === "telemetry"
                            ? "bg-cyan-500/20 text-cyan-300"
                            : "text-slate-400 hover:bg-slate-800 hover:text-slate-200"
                        }`}
                      >
                        Overview &amp; Telemetry
                      </button>
                      <button
                        type="button"
                        onClick={() => setInspectorTab("segments")}
                        className={`rounded-lg px-2.5 py-1 text-[11px] font-semibold transition ${
                          inspectorTab === "segments"
                            ? "bg-cyan-500/20 text-cyan-300"
                            : "text-slate-400 hover:bg-slate-800 hover:text-slate-200"
                        }`}
                      >
                        Segments ({selSegs.length})
                      </button>
                      <button
                        type="button"
                        onClick={() => setInspectorTab("graph")}
                        className={`rounded-lg px-2.5 py-1 text-[11px] font-semibold transition ${
                          inspectorTab === "graph"
                            ? "bg-cyan-500/20 text-cyan-300"
                            : "text-slate-400 hover:bg-slate-800 hover:text-slate-200"
                        }`}
                      >
                        Speed Graph
                      </button>
                      <button
                        type="button"
                        onClick={() => setInspectorTab("logs")}
                        className={`inline-flex items-center gap-1 rounded-lg px-2.5 py-1 text-[11px] font-semibold transition ${
                          inspectorTab === "logs"
                            ? "bg-cyan-500/20 text-cyan-300"
                            : "text-slate-400 hover:bg-slate-800 hover:text-slate-200"
                        }`}
                      >
                        <Terminal className="h-3 w-3" />
                        Logs ({logs.length})
                        {errorLogCount > 0 && (
                          <span className="rounded-full bg-rose-500/25 px-1.5 text-[10px] font-bold text-rose-300">
                            {errorLogCount} ERR
                          </span>
                        )}
                      </button>
                    </div>

                    <div className="flex items-center gap-2 text-[11px] text-slate-400">
                      {inspectorTab === "logs" ? (
                        <div className="flex items-center gap-1.5">
                          <button
                            type="button"
                            onClick={() => void handleCopyDiagnosticReport()}
                            className="inline-flex items-center gap-1 rounded-lg border border-cyan-500/40 bg-cyan-500/15 px-2 py-0.5 text-[10px] font-semibold text-cyan-300 hover:bg-cyan-500/25"
                            title="Copy full Markdown Diagnostic Report + recent logs to clipboard"
                          >
                            <ClipboardCopy className="h-3 w-3" />
                            Copy Report
                          </button>
                          <button
                            type="button"
                            onClick={() => void api.openLogFolder()}
                            className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800 px-2 py-0.5 text-[10px] font-medium text-slate-300 hover:bg-slate-700"
                            title={engineInfo?.log_file_path ?? "Open persistent log folder"}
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
                            className="rounded-lg border border-slate-700 px-2 py-0.5 text-[10px] text-slate-400 hover:bg-slate-800 hover:text-slate-200"
                          >
                            Clear
                          </button>
                        </div>
                      ) : selected ? (
                        <>
                          <span className="rounded-md bg-slate-800/80 px-2 py-0.5 font-mono text-[10px] text-slate-300">
                            {selected.supports_range
                              ? t.inspector.multiSegment
                              : t.inspector.singleStream}
                          </span>
                          {selected.content_type && (
                            <span className="hidden truncate font-mono text-[10px] text-slate-400 sm:inline">
                              {selected.content_type}
                            </span>
                          )}
                        </>
                      ) : null}
                    </div>
                  </div>

                  {inspectorTab === "logs" ? (
                    <div className="space-y-2">
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <div className="flex items-center gap-1">
                          {(["ALL", "ERROR", "WARN", "INFO", "DEBUG"] as const).map(
                            (lvl) => (
                              <button
                                key={lvl}
                                type="button"
                                onClick={() => setLogLevelFilter(lvl)}
                                className={`rounded-md px-2 py-0.5 text-[10px] font-semibold ${
                                  logLevelFilter === lvl
                                    ? lvl === "ERROR"
                                      ? "bg-rose-500/25 text-rose-300"
                                      : lvl === "WARN"
                                        ? "bg-amber-500/25 text-amber-300"
                                        : "bg-cyan-500/25 text-cyan-300"
                                    : "bg-slate-950 text-slate-400 hover:text-slate-200"
                                }`}
                              >
                                {lvl}
                              </button>
                            )
                          )}
                        </div>
                        <input
                          type="text"
                          value={logSearch}
                          onChange={(e) => setLogSearch(e.target.value)}
                          placeholder="Filter logs (ytdlp, error, url...)"
                          className="w-56 rounded-lg border border-slate-800 bg-slate-950 px-2.5 py-1 text-[11px] text-slate-200 outline-none focus:border-cyan-500"
                        />
                      </div>

                      <div className="max-h-36 overflow-y-auto rounded-xl border border-slate-800 bg-slate-950 p-2 font-mono text-[11px]">
                        {filteredLogs.length === 0 ? (
                          <div className="py-4 text-center font-sans text-xs text-slate-500">
                            No log entries match this filter.
                          </div>
                        ) : (
                          [...filteredLogs].reverse().map((entry) => (
                            <div
                              key={entry.id}
                              className="border-b border-slate-900/90 py-1 last:border-b-0"
                            >
                              <div className="flex items-start gap-2">
                                <span className="shrink-0 text-[10px] text-slate-500">
                                  {entry.timestamp.slice(11, 19)}
                                </span>
                                <span
                                  className={`shrink-0 rounded px-1 text-[10px] font-bold ${
                                    entry.level === "ERROR"
                                      ? "bg-rose-500/20 text-rose-300"
                                      : entry.level === "WARN"
                                        ? "bg-amber-500/20 text-amber-300"
                                        : entry.level === "DEBUG"
                                          ? "bg-slate-800 text-slate-400"
                                          : "bg-cyan-500/15 text-cyan-300"
                                  }`}
                                >
                                  {entry.level}
                                </span>
                                <span className="shrink-0 text-[10px] text-slate-400">
                                  [{entry.component}]
                                </span>
                                <span className="min-w-0 break-all text-slate-200">
                                  {entry.message}
                                </span>
                              </div>
                              {entry.details && (
                                <pre className="mt-0.5 ml-16 whitespace-pre-wrap break-all text-[10px] text-rose-300/90">
                                  {entry.details}
                                </pre>
                              )}
                            </div>
                          ))
                        )}
                      </div>
                    </div>
                  ) : !selected ? (
                    <div className="py-2 text-center text-xs text-slate-500">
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
                              accent="text-cyan-300"
                            />
                            <MetricBox
                              label="Average"
                              value={`${formatBytes(avgSpeed)}/s`}
                              accent="text-emerald-300"
                            />
                            <MetricBox
                              label="Peak"
                              value={`${formatBytes(peakSpeed)}/s`}
                              accent="text-sky-300"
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
                          />

                          <div className="grid grid-cols-1 gap-1 text-[11px] text-slate-400 sm:grid-cols-2 lg:grid-cols-3">
                            <div className="truncate">
                              <span className="text-slate-500">
                                {t.inspector.sourceUrl}:{" "}
                              </span>
                              <span className="font-mono text-slate-300">
                                {selected.final_url}
                              </span>
                            </div>
                            <div className="truncate">
                              <span className="text-slate-500">
                                {t.inspector.destination}:{" "}
                              </span>
                              <span className="font-mono text-slate-300">
                                {selected.final_path}
                              </span>
                            </div>
                            <div className="truncate">
                              <span className="text-slate-500">ETag / Hash: </span>
                              <span className="font-mono text-slate-300">
                                {selected.verified_checksum ??
                                  selected.etag ??
                                  "—"}
                              </span>
                            </div>
                          </div>
                        </div>
                      )}

                      {inspectorTab === "segments" && (
                        <div className="max-h-36 overflow-y-auto rounded-xl border border-slate-800 bg-slate-950">
                          {selSegs.length === 0 ? (
                            <div className="py-4 text-center text-xs text-slate-500">
                              Single-stream or sidecar-managed transfer (no split ranges).
                            </div>
                          ) : (
                            <table className="w-full text-left font-mono text-[11px]">
                              <thead className="sticky top-0 bg-slate-900 font-sans text-[10px] text-slate-400">
                                <tr>
                                  <th className="px-2.5 py-1.5">#</th>
                                  <th className="px-2.5 py-1.5">Byte Range</th>
                                  <th className="px-2.5 py-1.5">Downloaded</th>
                                  <th className="px-2.5 py-1.5">Size</th>
                                  <th className="px-2.5 py-1.5">Progress</th>
                                  <th className="px-2.5 py-1.5">Status</th>
                                </tr>
                              </thead>
                              <tbody className="divide-y divide-slate-800/60 text-slate-300">
                                {selSegs.map((seg) => {
                                  const segLen = Math.max(
                                    1,
                                    seg.end - seg.start + 1
                                  );
                                  const segPct = Math.min(
                                    100,
                                    Math.round((seg.downloaded / segLen) * 100)
                                  );
                                  return (
                                    <tr key={seg.id}>
                                      <td className="px-2.5 py-1 text-slate-400">
                                        #{seg.id}
                                      </td>
                                      <td className="px-2.5 py-1">
                                        {formatBytes(seg.start)} –{" "}
                                        {formatBytes(seg.end)}
                                      </td>
                                      <td className="px-2.5 py-1 text-cyan-300">
                                        {formatBytes(seg.downloaded)}
                                      </td>
                                      <td className="px-2.5 py-1">
                                        {formatBytes(segLen)}
                                      </td>
                                      <td className="px-2.5 py-1">{segPct}%</td>
                                      <td className="px-2.5 py-1 font-sans">
                                        <span
                                          className={`rounded-full px-1.5 py-0.5 text-[10px] font-semibold ${
                                            seg.status === "completed"
                                              ? "bg-emerald-500/15 text-emerald-300"
                                              : seg.status === "active"
                                                ? "bg-cyan-500/15 text-cyan-300"
                                                : "bg-slate-800 text-slate-400"
                                          }`}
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

                      {inspectorTab === "graph" && (
                        <div className="grid grid-cols-1 items-center gap-3 md:grid-cols-3">
                          <div className="md:col-span-2">
                            <SpeedSparkline samples={selSamples} />
                          </div>
                          <div className="grid grid-cols-3 gap-2 md:grid-cols-1">
                            <MetricBox
                              label="Current Speed"
                              value={`${formatBytes(currentSpeed)}/s`}
                              accent="text-cyan-300"
                            />
                            <MetricBox
                              label="Average Speed"
                              value={`${formatBytes(avgSpeed)}/s`}
                              accent="text-emerald-300"
                            />
                            <MetricBox
                              label="Peak Speed"
                              value={`${formatBytes(peakSpeed)}/s`}
                              accent="text-sky-300"
                            />
                          </div>
                        </div>
                      )}
                    </>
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
          initialTab={addInitialTab}
          initialUrl={addInitialUrl}
          initialFilename={addInitialFilename}
          initialReferrer={addInitialReferrer}
          initialHeaders={addInitialHeaders}
          initialBatchText={addInitialBatchText}
          autoProbe={addAutoProbe}
          onClose={() => setShowAdd(false)}
          onSubmit={handleAdd}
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
    </div>
  );
}

const MetricBox: React.FC<{
  label: string;
  value: string;
  accent?: string;
}> = ({ label, value, accent = "text-slate-200" }) => (
  <div className="rounded-xl border border-slate-800/80 bg-slate-950/70 px-2.5 py-1.5">
    <div className="text-[10px] text-slate-500">{label}</div>
    <div className={`truncate font-mono text-xs font-semibold ${accent}`}>
      {value}
    </div>
  </div>
);

const StatusBadge: React.FC<{
  status: DownloadRecord["status"];
  label: string;
}> = ({ status, label }) => {
  const styles: Record<DownloadRecord["status"], string> = {
    queued: "bg-slate-700/60 text-slate-300",
    probing: "bg-indigo-500/20 text-indigo-300",
    downloading: "bg-cyan-500/20 text-cyan-300",
    verifying: "bg-violet-500/20 text-violet-300",
    paused: "bg-amber-500/20 text-amber-300",
    completed: "bg-emerald-500/20 text-emerald-300",
    failed: "bg-rose-500/20 text-rose-300",
    link_expired: "bg-orange-500/20 text-orange-300",
  };
  return (
    <span
      className={`shrink-0 rounded-full px-2 py-0.5 text-[10px] font-semibold ${styles[status]}`}
    >
      {label}
    </span>
  );
};
