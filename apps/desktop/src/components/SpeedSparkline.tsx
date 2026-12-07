import React from "react";
import { formatBytes } from "../api";

interface Props {
  samples: number[];
}

export const SpeedSparkline: React.FC<Props> = ({ samples }) => {
  const width = 260;
  const height = 56;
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
    <div className="relative overflow-hidden rounded-lg border border-slate-800/80 bg-slate-950/70 p-2">
      <svg
        viewBox={`0 0 ${width} ${height}`}
        className="h-14 w-full"
        preserveAspectRatio="none"
      >
        <defs>
          <linearGradient id="vayulynSpark" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="#22d3ee" stopOpacity="0.45" />
            <stop offset="100%" stopColor="#22d3ee" stopOpacity="0.02" />
          </linearGradient>
        </defs>
        <path d={areaPath} fill="url(#vayulynSpark)" />
        <path
          d={linePath}
          fill="none"
          stroke="#38bdf8"
          strokeWidth="2"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      </svg>
      <div className="mt-1 flex items-center justify-between text-[11px] text-slate-400">
        <span>Peak: {formatBytes(peak)}/s</span>
        <span>Current: {formatBytes(samples[samples.length - 1] ?? 0)}/s</span>
      </div>
    </div>
  );
};
