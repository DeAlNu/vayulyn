import React, { useState } from "react";
import { Settings, X } from "lucide-react";
import { translations, type Locale } from "../i18n";

interface Props {
  locale: Locale;
  darkMode: boolean;
  globalSpeedLimitBps?: number | null;
  onChangeLocale: (loc: Locale) => void;
  onToggleDark: (dark: boolean) => void;
  onSaveSpeedLimit: (limitBps: number | null) => Promise<void>;
  onClose: () => void;
}

export const SettingsModal: React.FC<Props> = ({
  locale,
  darkMode,
  globalSpeedLimitBps,
  onChangeLocale,
  onToggleDark,
  onSaveSpeedLimit,
  onClose,
}) => {
  const t = translations[locale];
  const [speedKib, setSpeedKib] = useState(
    globalSpeedLimitBps ? String(Math.round(globalSpeedLimitBps / 1024)) : "0"
  );

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    const num = Number(speedKib);
    const bps = Number.isFinite(num) && num > 0 ? Math.round(num * 1024) : null;
    await onSaveSpeedLimit(bps);
    onClose();
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm">
      <div className="w-full max-w-md rounded-2xl border border-slate-800 bg-slate-900 shadow-2xl">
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
          <div>
            <label className="mb-1.5 block text-xs font-medium text-slate-300">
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
            <label className="mb-1.5 block text-xs font-medium text-slate-300">
              {t.modal.languageLabel}
            </label>
            <div className="grid grid-cols-2 gap-2">
              <button
                type="button"
                onClick={() => onChangeLocale("en")}
                className={`rounded-xl border px-3 py-2 text-xs font-medium ${
                  locale === "en"
                    ? "border-cyan-500 bg-cyan-500/15 text-cyan-300"
                    : "border-slate-700 bg-slate-950 text-slate-400"
                }`}
              >
                English (Default)
              </button>
              <button
                type="button"
                onClick={() => onChangeLocale("id")}
                className={`rounded-xl border px-3 py-2 text-xs font-medium ${
                  locale === "id"
                    ? "border-cyan-500 bg-cyan-500/15 text-cyan-300"
                    : "border-slate-700 bg-slate-950 text-slate-400"
                }`}
              >
                Bahasa Indonesia
              </button>
            </div>
          </div>

          <div>
            <label className="mb-1.5 block text-xs font-medium text-slate-300">
              {t.modal.themeLabel}
            </label>
            <div className="grid grid-cols-2 gap-2">
              <button
                type="button"
                onClick={() => onToggleDark(true)}
                className={`rounded-xl border px-3 py-2 text-xs font-medium ${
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
                className={`rounded-xl border px-3 py-2 text-xs font-medium ${
                  !darkMode
                    ? "border-cyan-500 bg-cyan-500/15 text-cyan-300"
                    : "border-slate-700 bg-slate-950 text-slate-400"
                }`}
              >
                {t.modal.light}
              </button>
            </div>
          </div>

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
