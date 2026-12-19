import React from "react";
import type { AppLanguage, LogEntry } from "../types";
import { formatLogTime } from "../utils/format";

/** Syslog levels 0-7 as short labels. */
const LEVEL_NAMES = ["emerg", "alert", "crit", "error", "warn", "notice", "info", "debug"];

function levelClass(priority: number): string {
  if (priority <= 3) return "text-rose-300";
  if (priority === 4) return "text-amber-300";
  if (priority === 7) return "text-slate-500";
  return "text-slate-300";
}

interface LogLinesProps {
  entries: LogEntry[];
  language: AppLanguage;
  /** Hide the unit name when every line belongs to the same unit. */
  showSource?: boolean;
}

/** Journal lines, newest first, one row each. */
export const LogLines: React.FC<LogLinesProps> = ({ entries, language, showSource = true }) => (
  <ul className="divide-y divide-slate-800/60 font-mono text-[11px] leading-relaxed">
    {entries.map((entry, index) => (
      <li
        key={`${entry.timestamp}-${index}`}
        className="px-3 py-1.5 flex flex-wrap sm:flex-nowrap gap-x-3 gap-y-0.5 hover:bg-slate-800/40"
      >
        <span className="shrink-0 text-slate-500 whitespace-nowrap">
          {formatLogTime(entry.timestamp, language)}
        </span>
        <span
          className={`shrink-0 w-12 uppercase font-semibold ${levelClass(entry.priority)}`}
          title={`priority ${entry.priority}`}
        >
          {LEVEL_NAMES[entry.priority] ?? entry.priority}
        </span>
        {showSource && (
          <span
            className="shrink-0 sm:w-36 truncate text-slate-400"
            title={entry.unit ? `${entry.source} · ${entry.unit}` : entry.source}
          >
            {entry.source}
            {entry.pid !== null && <span className="text-slate-600">[{entry.pid}]</span>}
          </span>
        )}
        <span
          className={`min-w-0 basis-full sm:basis-auto flex-1 break-words whitespace-pre-wrap ${levelClass(
            entry.priority
          )}`}
        >
          {entry.message}
        </span>
      </li>
    ))}
  </ul>
);
