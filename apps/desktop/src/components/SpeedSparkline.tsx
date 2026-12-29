import React from "react";
import { formatBytes } from "../api";

interface Props {
  samples: number[];
  rawSamples?: number[];
  mode?: "selected" | "global";
  onChangeMode?: (mode: "selected" | "global") => void;
  label?: string;
  retryCount?: number;
  activeConnections?: number;
}

function computeStabilityPercent(values: number[]): number | null {
  const active = values.filter((v) => v > 0);
  if (active.length < 4) return null;
  const mean = active.reduce((a, b) => a + b, 0) / active.length;
  if (mean <= 0) return null;
  const variance =
    active.reduce((acc, v) => acc + (v - mean) ** 2, 0) / active.length;
  const cv = Math.sqrt(variance) / mean;
  return Math.max(0, Math.min(100, Math.round((1 - Math.min(cv, 1)) * 100)));
}

export const SpeedSparkline: React.FC<Props> = ({
  samples,
  rawSamples,
  mode = "selected",
  onChangeMode,
  label,
  retryCount = 0,
  activeConnections,
}) => {
  const width = 460;
  const height = 84;
  const padX = 6;
  const padY = 6;

  const series = samples.length >= 2 ? samples : samples.length === 1 ? [samples[0], samples[0]] : [0, 0];
  const rawSeries =
    rawSamples && rawSamples.length >= 2 ? rawSamples : undefined;
  const maxVal = Math.max(
    1024,
    ...series,
    ...(rawSeries ?? [])
  );

  const toCoords = (vals: number[]) =>
    vals.map((val, idx) => {
      const x =
        padX + (idx / Math.max(1, vals.length - 1)) * (width - padX * 2);
      const y = height - padY - (val / maxVal) * (height - padY * 2);
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    });

  const coords = toCoords(series);
  const linePath = `M ${coords.join(" L ")}`;
  const areaPath = `${linePath} L ${(width - padX).toFixed(1)},${(height - padY).toFixed(1)} L ${padX.toFixed(1)},${(height - padY).toFixed(1)} Z`;
  const rawPath = rawSeries ? `M ${toCoords(rawSeries).join(" L ")}` : null;

  const current = samples[samples.length - 1] ?? 0;
  const peak = Math.max(0, ...samples);
  const avg =
    samples.length > 0
      ? Math.round(samples.reduce((a, b) => a + b, 0) / samples.length)
      : 0;
  const stability = computeStabilityPercent(samples);

  return (
    <div className="rounded-md border border-[var(--border)] bg-[var(--bg-surface)] p-2.5">
      <div className="mb-1.5 flex flex-wrap items-center justify-between gap-2 text-[10px]">
        <div className="flex items-center gap-2">
          <span className="font-semibold text-[var(--text-primary)]">
            {label ?? (mode === "global" ? "Global Throughput" : "Selected Transfer")}
          </span>
          <span className="tabular-nums font-mono text-[var(--text-muted)]">
            Scale: {formatBytes(maxVal)}/s
          </span>
          {stability !== null && (
            <span
              className="tabular-nums rounded border px-1.5 py-0.5 font-mono text-[9px] font-semibold"
              style={{
                borderColor:
                  stability >= 70
                    ? "var(--success-border)"
                    : stability >= 40
                      ? "var(--warn-border)"
                      : "var(--danger-border)",
                backgroundColor:
                  stability >= 70
                    ? "var(--success-soft)"
                    : stability >= 40
                      ? "var(--warn-soft)"
                      : "var(--danger-soft)",
                color:
                  stability >= 70
                    ? "var(--success)"
                    : stability >= 40
                      ? "var(--warn)"
                      : "var(--danger)",
              }}
            >
              Stability {stability}%
            </span>
          )}
          {retryCount > 0 && (
            <span className="tabular-nums rounded border border-[var(--warn-border)] bg-[var(--warn-soft)] px-1.5 py-0.5 font-mono text-[9px] font-semibold text-[var(--warn)]">
              Retries: {retryCount}
            </span>
          )}
          {activeConnections !== undefined && activeConnections > 0 && (
            <span className="tabular-nums font-mono text-[var(--text-muted)]">
              {activeConnections} conn
            </span>
          )}
        </div>

        {onChangeMode && (
          <div className="inline-flex rounded border border-[var(--border)] bg-[var(--bg-chrome)] p-0.5">
            {(["global", "selected"] as const).map((m) => (
              <button
                key={m}
                type="button"
                onClick={() => onChangeMode(m)}
                className={`rounded px-2 py-0.5 text-[10px] font-medium transition-colors ${
                  mode === m
                    ? "bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-sm"
                    : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                }`}
              >
                {m === "global" ? "All Active" : "Selected"}
              </button>
            ))}
          </div>
        )}
      </div>

      <svg
        viewBox={`0 0 ${width} ${height}`}
        className="h-20 w-full"
        preserveAspectRatio="none"
      >
        {[0.25, 0.5, 0.75].map((ratio) => (
          <line
            key={ratio}
            x1={padX}
            y1={height * ratio}
            x2={width - padX}
            y2={height * ratio}
            stroke="var(--border)"
            strokeWidth="0.75"
            strokeDasharray="2 3"
          />
        ))}
        <path d={areaPath} fill="var(--accent)" fillOpacity="0.09" />
        {rawPath && (
          <path
            d={rawPath}
            fill="none"
            stroke="var(--text-muted)"
            strokeOpacity="0.45"
            strokeWidth="1"
            strokeDasharray="2 2"
          />
        )}
        <path
          d={linePath}
          fill="none"
          stroke="var(--accent)"
          strokeWidth="1.75"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      </svg>

      <div className="tabular-nums mt-1.5 flex flex-wrap items-center justify-between gap-2 font-mono text-[10px] text-[var(--text-muted)]">
        <div className="flex items-center gap-3">
          <span>
            Current:{" "}
            <strong className="text-[var(--accent)]">
              {formatBytes(current)}/s
            </strong>
          </span>
          <span>
            Avg:{" "}
            <strong className="text-[var(--text-primary)]">
              {formatBytes(avg)}/s
            </strong>
          </span>
          <span>
            Peak:{" "}
            <strong className="text-[var(--text-primary)]">
              {formatBytes(peak)}/s
            </strong>
          </span>
        </div>
        <span>
          {rawSeries
            ? "Solid: smoothed 1.5s · Dashed: raw"
            : "Live window (last 60s)"}
        </span>
      </div>
    </div>
  );
};
