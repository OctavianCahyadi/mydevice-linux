import React, { useEffect, useState } from "react";
import { Clock, TrendingUp } from "lucide-react";
import { api } from "../api";
import type { AppLanguage, HistoryPoint } from "../types";

interface HistoryChart24hProps {
  language: AppLanguage;
  accentHex: string;
  liveCpu?: number;
  liveRam?: number;
}

export const HistoryChart24h: React.FC<HistoryChart24hProps> = React.memo(({
  language,
  accentHex,
  liveCpu,
  liveRam,
}) => {
  const en = language === "en";
  const [hours, setHours] = useState<1 | 6 | 24>(24);
  const [points, setPoints] = useState<HistoryPoint[]>([]);

  useEffect(() => {
    let active = true;
    const load = () => {
      api
        .getTelemetryHistory(hours)
        .then((res) => {
          if (active) setPoints(res);
        })
        .catch(() => {});
    };
    load();
    const timer = setInterval(load, 60_000);
    return () => {
      active = false;
      clearInterval(timer);
    };
  }, [hours]);

  // Always draw at least two points, so a fresh install shows a flat line instead of nothing.
  const livePoint = (timestamp: number, base?: HistoryPoint): HistoryPoint => ({
    timestamp,
    cpuPercent: liveCpu ?? base?.cpuPercent ?? 0,
    ramPercent: liveRam ?? base?.ramPercent ?? 0,
    loadAvg1: base?.loadAvg1 ?? 0,
    netBytesPerSec: base?.netBytesPerSec ?? 0,
    diskBytesPerSec: base?.diskBytesPerSec ?? 0,
  });
  const displayPoints: HistoryPoint[] =
    points.length >= 2
      ? points
      : points.length === 1
      ? [points[0], livePoint(Date.now(), points[0])]
      : liveCpu != null && liveRam != null
      ? [livePoint(Date.now() - 60_000), livePoint(Date.now())]
      : [];

  const width = 720;
  const height = 112;
  const padX = 6;
  const padY = 8;

  const toPolyline = (getter: (p: HistoryPoint) => number) => {
    if (displayPoints.length < 2) return "";
    const step = (width - padX * 2) / (displayPoints.length - 1);
    return displayPoints
      .map((p, i) => {
        const x = padX + i * step;
        const pct = Math.max(0, Math.min(100, getter(p)));
        const y = height - padY - (pct / 100) * (height - padY * 2);
        return `${x.toFixed(1)},${y.toFixed(1)}`;
      })
      .join(" ");
  };

  const cpuPoly = toPolyline((p) => p.cpuPercent);
  const ramPoly = toPolyline((p) => p.ramPercent);

  const avgCpu =
    displayPoints.length > 0
      ? displayPoints.reduce((a, b) => a + b.cpuPercent, 0) / displayPoints.length
      : 0;
  const peakCpu =
    displayPoints.length > 0
      ? Math.max(...displayPoints.map((p) => p.cpuPercent))
      : 0;
  const peakRam =
    displayPoints.length > 0
      ? Math.max(...displayPoints.map((p) => p.ramPercent))
      : 0;

  const fmtTime = (ts: number) =>
    new Date(ts).toLocaleTimeString(en ? "en-US" : "id-ID", {
      hour: "2-digit",
      minute: "2-digit",
      hour12: false,
    });

  return (
    <div className="rounded-xl bg-slate-900 border border-slate-800 p-4 space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <TrendingUp className="w-4 h-4 text-cyan-400" />
          <span className="text-xs font-semibold text-slate-100">
            {en ? "History" : "Riwayat"}
          </span>
          <span className="text-[11px] text-slate-500 font-mono">
            ({points.length} {en ? "one-minute samples" : "sampel per menit"})
          </span>
        </div>

        <div className="flex items-center gap-3">
          <div className="hidden sm:flex items-center gap-3 text-[11px] font-mono">
            <span className="flex items-center gap-1.5 text-slate-300">
              <span className="w-2.5 h-0.5 rounded-full" style={{ backgroundColor: accentHex }} />
              CPU {en ? "Avg" : "Rata"} {avgCpu.toFixed(0)}% · {en ? "Peak" : "Puncak"}{" "}
              {peakCpu.toFixed(0)}%
            </span>
            <span className="flex items-center gap-1.5 text-slate-300">
              <span className="w-2.5 h-0.5 rounded-full bg-emerald-400" />
              RAM {en ? "Peak" : "Puncak"} {peakRam.toFixed(0)}%
            </span>
          </div>

          <div className="inline-flex rounded-lg bg-slate-950 border border-slate-800 p-0.5 text-[10px] font-mono">
            {([1, 6, 24] as const).map((h) => (
              <button
                key={h}
                onClick={() => setHours(h)}
                className={`px-2 py-0.5 rounded cursor-pointer transition ${
                  hours === h
                    ? "bg-slate-800 text-slate-100 font-bold"
                    : "text-slate-500 hover:text-slate-300"
                }`}
              >
                {h}H
              </button>
            ))}
          </div>
        </div>
      </div>

      <div className="rounded-lg bg-slate-950 border border-slate-800/80 p-2.5">
        <svg
          viewBox={`0 0 ${width} ${height}`}
          preserveAspectRatio="none"
          className="w-full h-28 overflow-visible"
        >
          {[25, 50, 75].map((lvl) => {
            const y = height - padY - (lvl / 100) * (height - padY * 2);
            return (
              <g key={lvl}>
                <line
                  x1={padX}
                  x2={width - padX}
                  y1={y}
                  y2={y}
                  stroke="currentColor"
                  className="text-slate-800"
                  strokeDasharray="3 4"
                  strokeWidth="1"
                  vectorEffect="non-scaling-stroke"
                />
              </g>
            );
          })}
          {ramPoly && (
            <polyline
              fill="none"
              stroke="#10b981"
              strokeWidth="1.75"
              strokeLinejoin="round"
              strokeLinecap="round"
              vectorEffect="non-scaling-stroke"
              points={ramPoly}
              opacity="0.85"
            />
          )}
          {cpuPoly && (
            <polyline
              fill="none"
              stroke={accentHex}
              strokeWidth="2"
              strokeLinejoin="round"
              strokeLinecap="round"
              vectorEffect="non-scaling-stroke"
              points={cpuPoly}
            />
          )}
        </svg>

        <div className="flex items-center justify-between text-[10px] font-mono text-slate-500 mt-1 px-1">
          <span className="flex items-center gap-1">
            <Clock className="w-3 h-3" />
            {displayPoints.length > 0 ? fmtTime(displayPoints[0].timestamp) : "--:--"}
          </span>
          <span className="hidden sm:inline text-center px-2 truncate">
            {en
              ? "Recorded by the server every minute, even with no browser open · last 24 h kept"
              : "Direkam server tiap menit, meski browser ditutup · 24 jam terakhir disimpan"}
          </span>
          <span>
            {displayPoints.length > 0
              ? fmtTime(displayPoints[displayPoints.length - 1].timestamp)
              : "--:--"}
          </span>
        </div>
      </div>
    </div>
  );
});
