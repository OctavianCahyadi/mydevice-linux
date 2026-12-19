import React, { useCallback, useEffect, useRef, useState } from "react";
import { AlertTriangle, Loader2, Radio, RefreshCw, ScrollText, Search, ShieldAlert, X } from "lucide-react";
import { api } from "../api";
import { LogLines } from "../components/LogLines";
import {
  BANNER_ERROR,
  BANNER_WARN,
  BUTTON,
  BUTTON_NEUTRAL,
  CARD,
  INPUT,
  SELECT,
} from "../components/ui";
import type { AppLanguage, LogSince, LogsResult } from "../types";
import { formatCount } from "../utils/format";

interface LogsPageProps {
  language: AppLanguage;
  isVisible: boolean;
  /** Unit to filter on when the page opens (set by "Open in Logs" on the Services page). */
  initialUnit?: string;
}

/** "all" or the highest syslog level to show. */
type LevelFilter = "all" | "3" | "4" | "5" | "6";

const LIVE_POLL_MS = 5000;
const TYPING_DELAY_MS = 400;

/** "nginx" means "nginx.service"; anything with a type suffix is taken as typed. */
function normalizeUnit(text: string): string {
  const unit = text.trim();
  if (!unit) return "";
  return unit.includes(".") ? unit : `${unit}.service`;
}

export const LogsPage: React.FC<LogsPageProps> = ({ language, isVisible, initialUnit }) => {
  const en = language === "en";

  const [since, setSince] = useState<LogSince>(initialUnit ? "24h" : "1h");
  const [level, setLevel] = useState<LevelFilter>("all");
  const [limit, setLimit] = useState(200);
  const [unitDraft, setUnitDraft] = useState(initialUnit ?? "");
  const [searchDraft, setSearchDraft] = useState("");
  // Text filters are applied a moment after typing stops.
  const [unit, setUnit] = useState(normalizeUnit(initialUnit ?? ""));
  const [search, setSearch] = useState("");
  const [live, setLive] = useState(false);

  const [result, setResult] = useState<LogsResult | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [unitNames, setUnitNames] = useState<string[]>([]);
  /** Identifies the newest request, so an older, slower answer cannot replace a newer one. */
  const requestRef = useRef(0);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      setUnit(normalizeUnit(unitDraft));
      setSearch(searchDraft.trim());
    }, TYPING_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [unitDraft, searchDraft]);

  // Unit names for the suggestions under the unit field.
  useEffect(() => {
    let active = true;
    api
      .getServices()
      .then((overview) => {
        if (active) setUnitNames(overview.units.map((u) => u.name));
      })
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, []);

  const load = useCallback(async () => {
    const requestId = ++requestRef.current;
    setLoading(true);
    try {
      const next = await api.getLogs({
        since,
        unit: unit || undefined,
        priority: level === "all" ? undefined : Number(level),
        search: search || undefined,
        limit,
      });
      if (requestRef.current !== requestId) return;
      setResult(next);
      setError(null);
    } catch (err) {
      if (requestRef.current !== requestId) return;
      setError(String(err));
    } finally {
      if (requestRef.current === requestId) setLoading(false);
    }
  }, [since, unit, level, search, limit]);

  useEffect(() => {
    load();
  }, [load]);

  useEffect(() => {
    if (!live || !isVisible) return;
    const interval = window.setInterval(load, LIVE_POLL_MS);
    return () => window.clearInterval(interval);
  }, [live, isVisible, load]);

  const title = "Log";
  const entries = result?.entries ?? [];

  if (result && !result.supported) {
    return (
      <div className="space-y-3.5 pb-6">
        <h2 className="text-lg font-bold text-slate-50 tracking-tight">{en ? "Logs" : title}</h2>
        <div className={`${CARD} px-4 py-10 text-center`}>
          <ScrollText className="w-8 h-8 mx-auto text-slate-600" />
          <p className="mt-3 text-sm font-semibold text-slate-200">
            {en
              ? "The systemd journal was not found on this system"
              : "Jurnal systemd tidak ditemukan di sistem ini"}
          </p>
          <p className="mt-1 text-xs text-slate-500">
            {en
              ? "This page reads the journal with journalctl, which Ubuntu servers have."
              : "Halaman ini membaca jurnal dengan journalctl, yang tersedia di server Ubuntu."}
          </p>
        </div>
      </div>
    );
  }

  return (
    <div className="space-y-3.5 pb-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="min-w-0">
          <h2 className="text-lg font-bold text-slate-50 tracking-tight">{en ? "Logs" : title}</h2>
          <p className="text-xs text-slate-400 mt-0.5">
            {en
              ? "System journal: kernel, services and sign-ins. Newest line first."
              : "Jurnal sistem: kernel, layanan, dan login. Baris terbaru di atas."}
          </p>
        </div>
        <div className="flex items-center gap-2">
          <button
            onClick={() => setLive((prev) => !prev)}
            aria-pressed={live}
            title={
              en
                ? "Load new lines every 5 seconds"
                : "Muat baris baru setiap 5 detik"
            }
            className={`${BUTTON} ${
              live
                ? "bg-emerald-500/10 text-emerald-400 border-emerald-500/30"
                : "bg-slate-900 hover:bg-slate-800 text-slate-200 border-slate-800"
            }`}
          >
            <Radio className={`w-3.5 h-3.5 ${live ? "animate-pulse" : ""}`} />
            {en ? "Live" : "Langsung"}
          </button>
          <button onClick={load} disabled={loading} className={BUTTON_NEUTRAL}>
            <RefreshCw className={`w-3.5 h-3.5 ${loading ? "animate-spin" : ""}`} />
            {en ? "Refresh" : "Muat ulang"}
          </button>
        </div>
      </div>

      {result?.limited && (
        <div className={BANNER_WARN}>
          <ShieldAlert className="w-4 h-4 shrink-0 mt-0.5 text-amber-400" />
          <span>
            {en
              ? "The server does not run as root: only its own log lines are visible. Add its account to the systemd-journal group, or run it as root, to see everything."
              : "Server tidak berjalan sebagai root: hanya baris log miliknya yang terlihat. Tambahkan akunnya ke grup systemd-journal, atau jalankan sebagai root, untuk melihat semuanya."}
          </span>
        </div>
      )}

      {(error || result?.error) && (
        <div className={BANNER_ERROR}>
          <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5 text-rose-400" />
          <span className="break-words min-w-0">{error || result?.error}</span>
        </div>
      )}

      <div className={`${CARD} px-3.5 py-3 flex flex-wrap items-center gap-2`}>
        <select
          value={since}
          onChange={(e) => setSince(e.target.value as LogSince)}
          aria-label={en ? "Time range" : "Rentang waktu"}
          className={SELECT}
        >
          <option value="15m">{en ? "Last 15 minutes" : "15 menit terakhir"}</option>
          <option value="1h">{en ? "Last hour" : "1 jam terakhir"}</option>
          <option value="6h">{en ? "Last 6 hours" : "6 jam terakhir"}</option>
          <option value="24h">{en ? "Last 24 hours" : "24 jam terakhir"}</option>
          <option value="7d">{en ? "Last 7 days" : "7 hari terakhir"}</option>
          <option value="boot">{en ? "Since boot" : "Sejak boot"}</option>
        </select>
        <select
          value={level}
          onChange={(e) => setLevel(e.target.value as LevelFilter)}
          aria-label={en ? "Level" : "Tingkat"}
          className={SELECT}
        >
          <option value="all">{en ? "All levels" : "Semua tingkat"}</option>
          <option value="3">{en ? "Errors only" : "Hanya error"}</option>
          <option value="4">{en ? "Warnings and errors" : "Peringatan dan error"}</option>
          <option value="5">{en ? "Notice and above" : "Notice ke atas"}</option>
          <option value="6">{en ? "Info and above" : "Info ke atas"}</option>
        </select>
        <div className="relative">
          <input
            type="text"
            value={unitDraft}
            onChange={(e) => setUnitDraft(e.target.value)}
            list="log-unit-names"
            placeholder={en ? "Unit, e.g. nginx" : "Unit, misal nginx"}
            aria-label={en ? "Unit" : "Unit"}
            spellCheck={false}
            className={`${INPUT} w-48 pr-7 font-mono`}
          />
          {unitDraft && (
            <button
              onClick={() => setUnitDraft("")}
              aria-label={en ? "Clear unit filter" : "Hapus filter unit"}
              className="absolute right-1.5 top-1/2 -translate-y-1/2 p-1 rounded text-slate-500 hover:text-slate-200 cursor-pointer"
            >
              <X className="w-3 h-3" />
            </button>
          )}
          <datalist id="log-unit-names">
            {unitNames.map((name) => (
              <option key={name} value={name} />
            ))}
          </datalist>
        </div>
        <div className="relative flex-1 min-w-[180px]">
          <Search className="w-3.5 h-3.5 text-slate-500 absolute left-2.5 top-1/2 -translate-y-1/2" />
          <input
            type="search"
            value={searchDraft}
            onChange={(e) => setSearchDraft(e.target.value)}
            maxLength={120}
            placeholder={en ? "Text in the message" : "Teks di dalam pesan"}
            aria-label={en ? "Search messages" : "Cari pesan"}
            className={`${INPUT} w-full pl-8`}
          />
        </div>
        <select
          value={limit}
          onChange={(e) => setLimit(Number(e.target.value))}
          aria-label={en ? "Number of lines" : "Jumlah baris"}
          className={SELECT}
        >
          {[200, 500, 1000].map((n) => (
            <option key={n} value={n}>
              {en ? `${n} lines` : `${n} baris`}
            </option>
          ))}
        </select>
      </div>

      <div className={`${CARD} overflow-hidden`}>
        {!result ? (
          <div className="px-4 py-10 flex items-center justify-center gap-2 text-xs text-slate-500">
            <Loader2 className="w-4 h-4 animate-spin" />
            {en ? "Reading the journal..." : "Membaca jurnal..."}
          </div>
        ) : entries.length === 0 ? (
          <div className="px-4 py-10 text-center text-xs text-slate-500">
            {en
              ? "No log lines match these filters."
              : "Tidak ada baris log yang cocok dengan filter ini."}
          </div>
        ) : (
          <>
            <div
              className={`max-h-[68dvh] overflow-y-auto ${loading ? "opacity-70" : ""}`}
              aria-busy={loading}
            >
              <LogLines entries={entries} language={language} />
            </div>
            <div className="px-4 py-2.5 border-t border-slate-800 text-[11px] text-slate-500">
              {result.truncated
                ? en
                  ? `Showing the newest ${formatCount(entries.length, language)} lines. Narrow the filters or raise the line count to see older ones.`
                  : `Menampilkan ${formatCount(entries.length, language)} baris terbaru. Persempit filter atau tambah jumlah baris untuk melihat yang lebih lama.`
                : en
                ? `${formatCount(entries.length, language)} ${entries.length === 1 ? "line" : "lines"}`
                : `${formatCount(entries.length, language)} baris`}
            </div>
          </>
        )}
      </div>
    </div>
  );
};
