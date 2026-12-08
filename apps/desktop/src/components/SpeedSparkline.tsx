import React from "react";
import { formatBytes } from "../api";

interface Props {
  samples: number[];
}

export const SpeedSparkline: React.FC<Props> = ({ samples }) => {
  const width = 320;
  const height = 64;
  const pad = 4;
  const points = samples.length >= 2 ? samples : [0, ...samples, 0];
  const maxVal = Math.max(1024, ...points);

  const coords = points.map((val, idx) => {
    const x =
      pad + (idx / Math.max(1, points.length - 1)) * (width - pad * 2);
    const y = height - pad - (val / maxVal) * (height - pad * 2);
    return `${x.toFixed(1)},${y.toFixed(1)}`;
  });

  const linePath = `M ${coords.join(" L ")}`;
  const areaPath = `${linePath} L ${(width - pad).toFixed(1)},${(height - pad).toFixed(1)} L ${pad.toFixed(1)},${(height - pad).toFixed(1)} Z`;
  const peak = Math.max(0, ...samples);

  return (
    <div className="rounded-md border border-[var(--border)] bg-[var(--bg-surface)] p-2.5">
      <svg
        viewBox={`0 0 ${width} ${height}`}
        className="h-16 w-full"
        preserveAspectRatio="none"
      >
        <line
          x1={pad}
          y1={height * 0.25}
          x2={width - pad}
          y2={height * 0.25}
          stroke="var(--border)"
          strokeWidth="0.8"
          strokeDasharray="2 3"
        />
        <line
          x1={pad}
          y1={height * 0.5}
          x2={width - pad}
          y2={height * 0.5}
          stroke="var(--border)"
          strokeWidth="0.8"
          strokeDasharray="2 3"
        />
        <line
          x1={pad}
          y1={height * 0.75}
          x2={width - pad}
          y2={height * 0.75}
          stroke="var(--border)"
          strokeWidth="0.8"
          strokeDasharray="2 3"
        />
        <path d={areaPath} fill="var(--accent)" fillOpacity="0.1" />
        <path
          d={linePath}
          fill="none"
          stroke="var(--accent)"
          strokeWidth="1.75"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      </svg>
      <div className="tabular-nums mt-1.5 flex items-center justify-between font-mono text-[11px] text-[var(--text-muted)]">
        <span>Peak: {formatBytes(peak)}/s</span>
        <span>Current: {formatBytes(samples[samples.length - 1] ?? 0)}/s</span>
      </div>
    </div>
  );
};
