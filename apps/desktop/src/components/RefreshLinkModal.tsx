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
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm">
      <div className="w-full max-w-lg rounded-2xl border border-slate-800 bg-slate-900 shadow-2xl">
        <div className="flex items-center justify-between border-b border-slate-800 px-5 py-4">
          <div className="flex items-center gap-2">
            <RefreshCw className="h-4 w-4 text-amber-400" />
            <h2 className="text-sm font-semibold text-slate-100">
              {t.modal.refreshTitle}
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

        <form onSubmit={handleSubmit} className="space-y-4 p-5">
          <p className="text-xs leading-relaxed text-slate-400">
            {t.modal.refreshDesc}
          </p>
          <div className="rounded-xl bg-slate-950 p-3 text-xs">
            <div className="font-medium text-slate-200">{record.filename}</div>
            {record.referrer_page_url && (
              <div className="mt-1 truncate text-cyan-400">
                Origin: {record.referrer_page_url}
              </div>
            )}
          </div>
          <div>
            <label className="mb-1.5 block text-xs font-medium text-slate-300">
              {t.modal.newUrlLabel}
            </label>
            <input
              type="url"
              required
              autoFocus
              value={newUrl}
              onChange={(e) => setNewUrl(e.target.value)}
              placeholder="https://cdn.example.com/file?token=fresh..."
              className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-amber-400"
            />
          </div>
          {error && (
            <div className="rounded-xl border border-rose-500/40 bg-rose-950/50 px-3 py-2 text-xs text-rose-200">
              {error}
            </div>
          )}
          <div className="flex justify-end gap-2">
            <button
              type="button"
              onClick={onClose}
              className="rounded-xl border border-slate-700 px-4 py-2 text-xs text-slate-300 hover:bg-slate-800"
            >
              {t.actions.cancel}
            </button>
            <button
              type="submit"
              disabled={busy || !newUrl.trim()}
              className="rounded-xl bg-amber-400 px-4 py-2 text-xs font-semibold text-slate-950 hover:bg-amber-300 disabled:opacity-50"
            >
              {t.actions.refreshLink}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
};
