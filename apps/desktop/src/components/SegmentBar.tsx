import React from "react";
import type { Segment } from "../types";

interface Props {
  segments: Segment[];
  totalSize?: number | null;
  downloadedBytes: number;
  completed?: boolean;
}

export const SegmentBar: React.FC<Props> = ({
  segments,
  totalSize,
  downloadedBytes,
  completed,
}) => {
  if (completed) {
    return (
      <div className="h-3 w-full overflow-hidden rounded-full bg-slate-800/80 ring-1 ring-white/10">
        <div className="h-full w-full bg-gradient-to-r from-emerald-500 to-teal-400" />
      </div>
    );
  }

  if (!totalSize || totalSize <= 0 || segments.length === 0) {
    const pct =
      totalSize && totalSize > 0
        ? Math.min(100, (downloadedBytes / totalSize) * 100)
        : 0;
    return (
      <div className="h-3 w-full overflow-hidden rounded-full bg-slate-800/80 ring-1 ring-white/10">
        <div
          className="h-full bg-gradient-to-r from-cyan-500 to-sky-400 transition-all duration-300"
          style={{ width: `${pct}%` }}
        />
      </div>
    );
  }

  return (
    <div className="relative h-3.5 w-full overflow-hidden rounded-full bg-slate-900/90 ring-1 ring-white/10">
      {segments.map((seg) => {
        const leftPct = (seg.start / totalSize) * 100;
        const segLen = Math.max(1, seg.end - seg.start + 1);
        const segWidthPct = (segLen / totalSize) * 100;
        const filledPct = (Math.min(seg.downloaded, segLen) / totalSize) * 100;
        const isDone = seg.status === "completed";
        const isActive = seg.status === "active";

        return (
          <React.Fragment key={seg.id}>
            {/* Segment boundary slot */}
            <div
              className="absolute top-0 bottom-0 border-l border-slate-950/70"
              style={{ left: `${leftPct}%`, width: `${segWidthPct}%` }}
            />
            {/* Downloaded filled portion */}
            {filledPct > 0 && (
              <div
                className={`absolute top-0 bottom-0 transition-all duration-200 ${
                  isDone
                    ? "bg-emerald-500/90"
                    : isActive
                      ? "bg-gradient-to-r from-cyan-500 to-sky-300"
                      : "bg-amber-400/80"
                }`}
                style={{ left: `${leftPct}%`, width: `${filledPct}%` }}
                title={`Segment #${seg.id}: ${seg.status}`}
              />
            )}
          </React.Fragment>
        );
      })}
    </div>
  );
};
