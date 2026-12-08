import React from "react";
import type { Segment } from "../types";

interface Props {
  segments: Segment[];
  totalSize?: number | null;
  downloadedBytes: number;
  completed?: boolean;
  failed?: boolean;
  compact?: boolean;
}

export const SegmentBar: React.FC<Props> = ({
  segments,
  totalSize,
  downloadedBytes,
  completed,
  failed,
  compact = false,
}) => {
  const heightClass = compact ? "h-1.5" : "h-2";

  if (completed) {
    return (
      <div
        className={`${heightClass} w-full overflow-hidden rounded-sm bg-[var(--bar-track)]`}
      >
        <div
          className="h-full w-full"
          style={{ backgroundColor: "var(--success)" }}
        />
      </div>
    );
  }

  if (!totalSize || totalSize <= 0 || segments.length === 0) {
    const pct =
      totalSize && totalSize > 0
        ? Math.min(100, (downloadedBytes / totalSize) * 100)
        : 0;
    return (
      <div
        className={`${heightClass} w-full overflow-hidden rounded-sm bg-[var(--bar-track)]`}
      >
        <div
          className="h-full transition-all duration-200"
          style={{
            width: `${pct}%`,
            backgroundColor: failed ? "var(--danger)" : "var(--accent)",
          }}
        />
      </div>
    );
  }

  return (
    <div
      className={`relative ${heightClass} w-full overflow-hidden rounded-sm bg-[var(--bar-track)]`}
    >
      {segments.map((seg) => {
        const leftPct = (seg.start / totalSize) * 100;
        const segLen = Math.max(1, seg.end - seg.start + 1);
        const segWidthPct = (segLen / totalSize) * 100;
        const filledPct = (Math.min(seg.downloaded, segLen) / totalSize) * 100;
        const isDone = seg.status === "completed";
        const isActive = seg.status === "active";

        const fillColor = failed
          ? "var(--danger)"
          : isDone
            ? "var(--success)"
            : isActive
              ? "var(--accent)"
              : "var(--warn)";

        return (
          <React.Fragment key={seg.id}>
            <div
              className="absolute top-0 bottom-0 border-l border-[var(--bg-canvas)]/70"
              style={{ left: `${leftPct}%`, width: `${segWidthPct}%` }}
            />
            {filledPct > 0 && (
              <div
                className="absolute top-0 bottom-0 transition-all duration-150"
                style={{
                  left: `${leftPct}%`,
                  width: `${filledPct}%`,
                  backgroundColor: fillColor,
                }}
                title={`Segment #${seg.id}: ${seg.status}`}
              />
            )}
          </React.Fragment>
        );
      })}
    </div>
  );
};
