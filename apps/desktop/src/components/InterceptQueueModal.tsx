import React from "react";
import {
  Check,
  Clock,
  Download,
  FolderOpen,
  Loader2,
  X,
} from "lucide-react";
import { api, formatBytes } from "../api";
import type { DownloadProgress, DownloadRecord, InterceptItem } from "../types";

interface Props {
  items: InterceptItem[];
  recordsById: Record<string, DownloadRecord>;
  progressById: Record<string, DownloadProgress>;
  onUpdateItem: (interceptId: string, patch: Partial<InterceptItem>) => void;
  onCommitOne: (item: InterceptItem, startNow: boolean) => Promise<void>;
  onCancelOne: (item: InterceptItem) => Promise<void>;
  onCommitAll: (startNow: boolean) => Promise<void>;
  onCancelAll: () => Promise<void>;
}

export const InterceptQueueModal: React.FC<Props> = ({
  items,
  recordsById,
  progressById,
  onUpdateItem,
  onCommitOne,
  onCancelOne,
  onCommitAll,
  onCancelAll,
}) => {
  if (items.length === 0) return null;

  const handleBrowse = async (item: InterceptItem) => {
    try {
      const picked = await api.browseFolder(item.saveDir);
      if (picked) {
        onUpdateItem(item.interceptId, { saveDir: picked });
      }
    } catch {
      // ignore cancelled/failed dialog
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-4"
      style={{ backgroundColor: "var(--backdrop)" }}
    >
      <div className="flex max-h-[88vh] w-full max-w-3xl flex-col overflow-hidden rounded-lg border border-[var(--border)] bg-[var(--bg-surface)] shadow-xl">
        {/* Header */}
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--border)] bg-[var(--bg-chrome)] px-5 py-3">
          <div className="flex items-center gap-2">
            <Download className="h-4 w-4 text-[var(--accent)]" />
            <h2 className="text-sm font-semibold text-[var(--text-primary)]">
              Incoming Downloads ({items.length})
            </h2>
            <span className="text-[11px] text-[var(--text-muted)]">
              Multiple popups stacked cleanly — no overwrites
            </span>
          </div>
          <div className="flex items-center gap-1.5">
            {items.length > 1 && (
              <>
                <button
                  type="button"
                  onClick={() => void onCommitAll(true)}
                  className="rounded-md bg-[var(--btn-primary-bg)] px-2.5 py-1 text-[11px] font-medium text-[var(--btn-primary-fg)] hover:bg-[var(--btn-primary-hover)]"
                >
                  Start All ({items.length})
                </button>
                <button
                  type="button"
                  onClick={() => void onCommitAll(false)}
                  className="rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1 text-[11px] font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
                >
                  Queue All Later
                </button>
              </>
            )}
            <button
              type="button"
              onClick={() => void onCancelAll()}
              className="rounded-md border border-[var(--danger-border)] bg-[var(--danger-soft)] px-2.5 py-1 text-[11px] font-medium text-[var(--danger)] hover:opacity-90"
            >
              Cancel All
            </button>
          </div>
        </div>

        {/* Stacked Incoming Items */}
        <div className="divide-y divide-[var(--border)] overflow-y-auto">
          {items.map((item) => {
            const rec = item.downloadId ? recordsById[item.downloadId] : undefined;
            const prog = item.downloadId ? progressById[item.downloadId] : undefined;
            const downloaded = prog?.downloaded_bytes ?? rec?.downloaded_bytes ?? 0;
            const total = prog?.total_size ?? rec?.total_size ?? null;
            const pct =
              total && total > 0
                ? Math.min(100, Math.round((downloaded / total) * 100))
                : rec?.status === "completed"
                  ? 100
                  : 0;

            return (
              <div key={item.interceptId} className="space-y-2.5 px-5 py-3.5">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <span className="truncate font-mono text-[10px] text-[var(--text-muted)]" title={item.url}>
                        {item.url}
                      </span>
                    </div>
                  </div>
                  <div className="flex shrink-0 items-center gap-1.5 text-[10px]">
                    {item.prestarting && (
                      <span className="inline-flex items-center gap-1 rounded border border-[var(--accent-border)] bg-[var(--accent-soft)] px-1.5 py-0.5 font-medium text-[var(--accent)]">
                        <Loader2 className="h-2.5 w-2.5 animate-spin" />
                        Connecting...
                      </span>
                    )}
                    {rec && (
                      <span
                        className="tabular-nums rounded border px-1.5 py-0.5 font-mono font-semibold"
                        style={{
                          borderColor:
                            rec.status === "completed"
                              ? "var(--success-border)"
                              : "var(--accent-border)",
                          backgroundColor:
                            rec.status === "completed"
                              ? "var(--success-soft)"
                              : "var(--accent-soft)",
                          color:
                            rec.status === "completed"
                              ? "var(--success)"
                              : "var(--accent)",
                        }}
                      >
                        {rec.status === "completed"
                          ? `Ready · ${formatBytes(total)}`
                          : `Pre-downloading ${pct}% · ${formatBytes(downloaded)} / ${formatBytes(total)}${prog?.speed_bps ? ` · ${formatBytes(prog.speed_bps)}/s` : ""}`}
                      </span>
                    )}
                  </div>
                </div>

                {rec && (
                  <div className="h-1 w-full overflow-hidden rounded-full bg-[var(--bar-track)]">
                    <div
                      className="h-full transition-all"
                      style={{
                        width: `${pct}%`,
                        backgroundColor:
                          rec.status === "completed"
                            ? "var(--success)"
                            : "var(--accent)",
                      }}
                    />
                  </div>
                )}

                {item.error && (
                  <div className="rounded border border-[var(--danger-border)] bg-[var(--danger-soft)] px-2.5 py-1 text-[11px] text-[var(--danger)]">
                    {item.error}
                  </div>
                )}

                <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                  <div>
                    <label className="mb-0.5 block text-[10px] font-medium text-[var(--text-muted)]">
                      Filename
                    </label>
                    <input
                      type="text"
                      value={item.filename}
                      onChange={(e) =>
                        onUpdateItem(item.interceptId, {
                          filename: e.target.value,
                        })
                      }
                      className="w-full rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1 text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
                    />
                  </div>
                  <div>
                    <label className="mb-0.5 block text-[10px] font-medium text-[var(--text-muted)]">
                      Save To
                    </label>
                    <div className="flex gap-1.5">
                      <input
                        type="text"
                        value={item.saveDir}
                        onChange={(e) =>
                          onUpdateItem(item.interceptId, {
                            saveDir: e.target.value,
                          })
                        }
                        className="min-w-0 flex-1 rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1 font-mono text-[11px] text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
                      />
                      <button
                        type="button"
                        onClick={() => void handleBrowse(item)}
                        className="shrink-0 rounded-md border border-[var(--border-strong)] bg-[var(--bg-chrome)] px-2 py-1 text-[11px] text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
                        title="Browse folder"
                      >
                        <FolderOpen className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  </div>
                </div>

                <div className="flex justify-end gap-1.5">
                  <button
                    type="button"
                    onClick={() => void onCancelOne(item)}
                    className="inline-flex items-center gap-1 rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1 text-[11px] font-medium text-[var(--text-secondary)] hover:bg-[var(--danger-soft)] hover:text-[var(--danger)]"
                  >
                    <X className="h-3 w-3" />
                    Cancel
                  </button>
                  <button
                    type="button"
                    onClick={() => void onCommitOne(item, false)}
                    className="inline-flex items-center gap-1 rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1 text-[11px] font-medium text-[var(--text-primary)] hover:bg-[var(--bg-subtle)]"
                  >
                    <Clock className="h-3 w-3" />
                    Queue Later
                  </button>
                  <button
                    type="button"
                    onClick={() => void onCommitOne(item, true)}
                    className="inline-flex items-center gap-1 rounded-md bg-[var(--btn-primary-bg)] px-3 py-1 text-[11px] font-medium text-[var(--btn-primary-fg)] hover:bg-[var(--btn-primary-hover)]"
                  >
                    <Check className="h-3 w-3" />
                    {rec?.status === "completed" ? "Save File" : "Start Download"}
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
};
