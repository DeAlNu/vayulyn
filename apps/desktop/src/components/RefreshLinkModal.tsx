import React, { useState } from "react";
import { RefreshCw, X } from "lucide-react";
import type { DownloadRecord } from "../types";
import { translations, type Locale } from "../i18n";

interface Props {
  locale: Locale;
  record: DownloadRecord;
  onClose: () => void;
  onRefresh: (downloadId: string, newUrl: string) => Promise<void>;
}

export const RefreshLinkModal: React.FC<Props> = ({
  locale,
  record,
  onClose,
  onRefresh,
}) => {
  const t = translations[locale];
  const [newUrl, setNewUrl] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!newUrl.trim()) return;
    setBusy(true);
    setError(null);
    try {
      await onRefresh(record.id, newUrl.trim());
      onClose();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-4"
      style={{ backgroundColor: "var(--backdrop)" }}
    >
      <div className="w-full max-w-lg rounded-lg border border-[var(--border)] bg-[var(--bg-surface)] shadow-lg">
        <div className="flex items-center justify-between border-b border-[var(--border)] px-5 py-3.5">
          <div className="flex items-center gap-2">
            <RefreshCw className="h-4 w-4 text-[var(--warn)]" />
            <h2 className="text-sm font-semibold text-[var(--text-primary)]">
              {t.modal.refreshTitle}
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

        <form onSubmit={handleSubmit} className="space-y-4 p-5">
          <p className="text-xs leading-relaxed text-[var(--text-secondary)]">
            {t.modal.refreshDesc}
          </p>
          <div className="rounded-md border border-[var(--border)] bg-[var(--bg-chrome)] p-3 text-xs">
            <div className="font-medium text-[var(--text-primary)]">
              {record.filename}
            </div>
            {record.referrer_page_url && (
              <div className="mt-1 truncate font-mono text-[11px] text-[var(--accent)]">
                Origin: {record.referrer_page_url}
              </div>
            )}
          </div>
          <div>
            <label className="mb-1.5 block text-xs font-medium text-[var(--text-secondary)]">
              {t.modal.newUrlLabel}
            </label>
            <input
              type="url"
              required
              autoFocus
              value={newUrl}
              onChange={(e) => setNewUrl(e.target.value)}
              placeholder="https://cdn.example.com/file?token=fresh..."
              className="w-full rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3 py-2 text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
            />
          </div>
          {error && (
            <div className="rounded-md border border-[var(--danger-border)] bg-[var(--danger-soft)] px-3 py-2 text-xs text-[var(--danger)]">
              {error}
            </div>
          )}
          <div className="flex justify-end gap-2 border-t border-[var(--border)] pt-3">
            <button
              type="button"
              onClick={onClose}
              className="rounded-md border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3.5 py-1.5 text-xs font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
            >
              {t.actions.cancel}
            </button>
            <button
              type="submit"
              disabled={busy || !newUrl.trim()}
              className="rounded-md bg-[var(--btn-primary-bg)] px-3.5 py-1.5 text-xs font-medium text-[var(--btn-primary-fg)] hover:bg-[var(--btn-primary-hover)] disabled:opacity-50"
            >
              {t.actions.refreshLink}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
};
