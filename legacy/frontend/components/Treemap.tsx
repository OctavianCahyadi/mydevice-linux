import React from "react";
import { Folder, File } from "lucide-react";
import type { AppLanguage, StorageEntry } from "../types";
import { formatBytes } from "../utils/format";

interface TreemapProps {
  items: StorageEntry[];
  disabled?: boolean;
  language?: AppLanguage;
  onDrillDown: (path: string) => void;
}

const PALETTE = [
  "bg-blue-700/85 border-blue-500/50",
  "bg-[#334155]/90 border-[#64748b]/50",
  "bg-teal-700/85 border-teal-500/50",
  "bg-indigo-700/85 border-indigo-500/50",
  "bg-amber-700/85 border-amber-500/50",
  "bg-sky-700/85 border-sky-500/50",
  "bg-emerald-700/85 border-emerald-500/50",
  "bg-rose-700/85 border-rose-500/50",
];

export const StorageTreemap: React.FC<TreemapProps> = ({
  items,
  disabled = false,
  language = "id",
  onDrillDown,
}) => {
  const visible = items.filter((i) => i.sizeBytes > 0).slice(0, 14);
  if (visible.length === 0) return null;

  const total = visible.reduce((sum, i) => sum + i.sizeBytes, 0) || 1;
  const row1: StorageEntry[] = [];
  const row2: StorageEntry[] = [];
  let row1Sum = 0;
  for (const item of visible) {
    if (row1Sum < total * 0.55 || row1.length < 3) {
      row1.push(item);
      row1Sum += item.sizeBytes;
    } else {
      row2.push(item);
    }
  }

  const renderRow = (row: StorageEntry[], offset: number, heightClass: string) => {
    const rowSum = row.reduce((s, i) => s + i.sizeBytes, 0) || 1;
    return (
      <div className={`flex w-full gap-1.5 ${heightClass}`}>
        {row.map((item, idx) => {
          const widthPct = Math.max(6, (item.sizeBytes / rowSum) * 100);
          const color = PALETTE[(idx + offset) % PALETTE.length];
          return (
            <button
              key={item.path}
              type="button"
              disabled={disabled}
              onClick={() => !disabled && item.isDir && onDrillDown(item.path)}
              title={`${item.name} — ${formatBytes(item.sizeBytes)} (${item.percent.toFixed(1)}%)`}
              style={{ flexGrow: widthPct, flexBasis: `${Math.min(widthPct, 40)}%` }}
              className={`min-w-[58px] rounded-lg border p-2.5 text-left overflow-hidden flex flex-col justify-between transition hover:brightness-110 disabled:opacity-60 ${color} ${
                item.isDir && !disabled ? "cursor-pointer" : "cursor-default"
              }`}
            >
              <div className="flex items-center gap-1.5 text-[11px] font-semibold text-white truncate">
                {item.isDir ? (
                  <Folder className="w-3.5 h-3.5 shrink-0 opacity-90" />
                ) : (
                  <File className="w-3.5 h-3.5 shrink-0 opacity-80" />
                )}
                <span className="truncate">{item.name}</span>
              </div>
              <div>
                <div className="text-xs font-bold text-white tabular-nums truncate">
                  {formatBytes(item.sizeBytes)}
                </div>
                <div className="text-[10px] text-white/75 tabular-nums">
                  {item.percent.toFixed(1)}%
                </div>
              </div>
            </button>
          );
        })}
      </div>
    );
  };

  return (
    <div className="rounded-xl bg-slate-900 border border-slate-800 p-4 space-y-2.5">
      <div className="flex items-center justify-between text-xs">
        <span className="font-semibold text-slate-100">Visual Storage Treemap</span>
        <span className="text-[11px] text-slate-500">
          {language === "en" ? "Click a folder to drill down" : "Klik folder untuk masuk ke dalamnya"}
        </span>
      </div>
      <div className="space-y-1.5">
        {renderRow(row1, 0, "h-26")}
        {row2.length > 0 && renderRow(row2, row1.length, "h-20")}
      </div>
    </div>
  );
};
