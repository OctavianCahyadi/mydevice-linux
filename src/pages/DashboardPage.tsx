import React, { useMemo, useState } from "react";
import {
  Cpu,
  MemoryStick,
  HardDrive,
  Wifi,
  Clock,
  Layers,
  Thermometer,
  ArrowDown,
  ArrowUp,
  Monitor,
  AlertTriangle,
  ArrowRight,
  Network,
  CheckCircle2,
  Minimize2,
  Maximize2,
  Gauge,
} from "lucide-react";
import { HistoryChart24h } from "../components/HistoryChart24h";
import type { AccentTheme, AppLanguage, NavTab, NetInterface, SystemSnapshot } from "../types";
import { formatBytes, formatSpeed, formatUptime } from "../utils/format";
import { ACCENT_HEX_MAP, t } from "../utils/i18n";
import { Sparkline } from "../components/Sparkline";

interface DashboardPageProps {
  snapshot: SystemSnapshot | null;
  accentTheme: AccentTheme;
  language: AppLanguage;
  cpuHistory: number[];
  ramHistory: number[];
  loadHistory: number[];
  netDownHistory: number[];
  netUpHistory: number[];
  /** Partitions fuller than this are highlighted in the health line. */
  diskAlertPercent: number;
  onNavigate: (tab: NavTab) => void;
  compactMode: boolean;
  onToggleCompactMode: () => void;
}

const MAX_INTERFACES_SHOWN = 6;
const CARD = "rounded-xl bg-slate-900 border border-slate-800 p-4";
const CARD_LABEL =
  "flex items-center gap-1.5 text-[11px] font-semibold text-slate-400 uppercase tracking-wider";

/** Physical interfaces first, then by traffic; idle software interfaces without an address are noise. */
function visibleInterfaces(interfaces: NetInterface[]): NetInterface[] {
  const relevant = interfaces.filter((i) => i.isPhysical || i.isUp || i.addresses.length > 0);
  return [...(relevant.length > 0 ? relevant : interfaces)].sort((a, b) => {
    if (a.isPhysical !== b.isPhysical) return a.isPhysical ? -1 : 1;
    if (a.isUp !== b.isUp) return a.isUp ? -1 : 1;
    return b.totalRx + b.totalTx - (a.totalRx + a.totalTx);
  });
}

export const DashboardPage: React.FC<DashboardPageProps> = ({
  snapshot,
  accentTheme,
  language,
  cpuHistory,
  ramHistory,
  loadHistory,
  netDownHistory,
  netUpHistory,
  diskAlertPercent,
  onNavigate,
  compactMode,
  onToggleCompactMode,
}) => {
  const en = language === "en";
  const [topMetric, setTopMetric] = useState<"ram" | "cpu">("ram");
  const accentHex = ACCENT_HEX_MAP[accentTheme];

  const sortedTopApps = useMemo(() => {
    const list = [...(snapshot?.topProcesses || [])];
    if (topMetric === "cpu") {
      list.sort((a, b) => b.cpuUsage - a.cpuUsage);
    } else {
      list.sort((a, b) => b.memoryBytes - a.memoryBytes);
    }
    return list.slice(0, 6);
  }, [snapshot?.topProcesses, topMetric]);

  const interfaces = useMemo(
    () => visibleInterfaces(snapshot?.networkInterfaces || []),
    [snapshot?.networkInterfaces]
  );

  if (!snapshot) {
    return (
      <div className="h-full flex items-center justify-center text-slate-400 text-sm">
        {en ? "Reading system sensors..." : "Membaca sensor sistem..."}
      </div>
    );
  }

  const threadCount = Math.max(snapshot.cpuCores.length, 1);
  const [load1, load5, load15] = snapshot.loadAverage;
  const loadPerThread = load1 / threadCount;
  const maxTopMem = Math.max(...sortedTopApps.map((p) => p.memoryBytes), 1);

  // Linux keeps file cache in otherwise unused RAM; it is given back as soon as programs need it.
  const cacheBytes = Math.max(0, snapshot.memoryAvailable - snapshot.memoryFree);
  const memTotal = Math.max(snapshot.memoryTotal, 1);
  const usedPct = (snapshot.memoryUsed / memTotal) * 100;
  const cachePct = (cacheBytes / memTotal) * 100;
  const swapPct = snapshot.swapTotal > 0 ? (snapshot.swapUsed / snapshot.swapTotal) * 100 : 0;

  const topRamApp = [...snapshot.topProcesses].sort((a, b) => b.memoryBytes - a.memoryBytes)[0];
  const fullestDisk = [...snapshot.disks].sort((a, b) => b.usedPercent - a.usedPercent)[0];

  // One-line health summary: the most urgent finding first.
  const insights: string[] = [];
  if (fullestDisk && fullestDisk.usedPercent >= diskAlertPercent) {
    insights.push(
      en
        ? `${fullestDisk.mountPoint} is ${fullestDisk.usedPercent.toFixed(0)}% full (${formatBytes(fullestDisk.availableSpace)} free)`
        : `${fullestDisk.mountPoint} terisi ${fullestDisk.usedPercent.toFixed(0)}% (sisa ${formatBytes(fullestDisk.availableSpace)})`
    );
  }
  if (snapshot.memoryPercent >= 85 && topRamApp) {
    insights.push(
      en
        ? `High memory use (${snapshot.memoryPercent.toFixed(0)}%) — ${topRamApp.name} holds ${formatBytes(topRamApp.memoryBytes)}`
        : `Memori tinggi (${snapshot.memoryPercent.toFixed(0)}%) — ${topRamApp.name} memakai ${formatBytes(topRamApp.memoryBytes)}`
    );
  }
  if (loadPerThread >= 1.5) {
    insights.push(
      en
        ? `High load: ${load1.toFixed(2)} on ${threadCount} CPU threads — work is queueing`
        : `Beban tinggi: ${load1.toFixed(2)} pada ${threadCount} thread CPU — pekerjaan mengantre`
    );
  }
  if (snapshot.swapTotal > 0 && swapPct >= 50) {
    insights.push(
      en
        ? `Swap is ${swapPct.toFixed(0)}% used — the server is short on RAM`
        : `Swap terpakai ${swapPct.toFixed(0)}% — server kekurangan RAM`
    );
  }
  const healthy = insights.length === 0;
  const insightText = healthy
    ? en
      ? `CPU, memory, disk and load look healthy (${snapshot.processCount} processes)`
      : `CPU, memori, disk, dan beban dalam kondisi normal (${snapshot.processCount} proses)`
    : insights[0];

  return (
    <div className="space-y-3.5 pb-6">
      {/* Header */}
      <div className="flex flex-wrap items-center justify-between gap-3 pb-3 border-b border-slate-800">
        <div className="min-w-0">
          <h2 className="text-lg font-bold text-slate-50 tracking-tight">
            {t(language, "overviewTitle")}
          </h2>
          <p className="text-xs text-slate-400 mt-0.5 truncate">
            {snapshot.osVersion} &middot; Kernel {snapshot.kernelVersion} &middot;{" "}
            <span className="font-mono">{snapshot.hostname}</span>
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div
            className="flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-slate-900 border border-slate-800 text-xs text-slate-300"
            title={en ? "Uptime" : "Waktu aktif"}
          >
            <Clock className="w-3.5 h-3.5 text-slate-400" />
            <span className="tabular-nums">{formatUptime(snapshot.uptimeSecs, language)}</span>
          </div>
          <button
            onClick={() => onNavigate("processes")}
            className="flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-slate-900 hover:bg-slate-800 border border-slate-800 text-xs text-slate-300 transition cursor-pointer"
          >
            <Layers className="w-3.5 h-3.5 text-slate-400" />
            <span className="tabular-nums">
              {snapshot.processCount} {en ? "processes" : "proses"}
            </span>
          </button>
          <button
            onClick={onToggleCompactMode}
            title={
              en ? "Switch between compact and full layout" : "Ganti tampilan ringkas / lengkap"
            }
            className={`flex items-center gap-1.5 px-2.5 py-1 rounded-lg border text-xs transition cursor-pointer ${
              compactMode
                ? "bg-cyan-500/15 border-cyan-500/40 text-cyan-300 font-semibold"
                : "bg-slate-900 hover:bg-slate-800 border-slate-800 text-slate-300"
            }`}
          >
            {compactMode ? <Maximize2 className="w-3.5 h-3.5" /> : <Minimize2 className="w-3.5 h-3.5" />}
            {compactMode ? (en ? "Full view" : "Lengkap") : en ? "Compact" : "Ringkas"}
          </button>
        </div>
      </div>

      {/* Health line */}
      <div className="rounded-xl bg-slate-900 border border-slate-800 px-3.5 py-2.5 flex items-center gap-2 text-xs min-w-0">
        {healthy ? (
          <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
        ) : (
          <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0" />
        )}
        <span className="text-slate-200 font-medium truncate">{insightText}</span>
        {insights.length > 1 && (
          <span
            className="shrink-0 px-1.5 py-0.5 rounded bg-amber-500/15 border border-amber-500/30 text-[10px] font-semibold text-amber-300"
            title={insights.slice(1).join("\n")}
          >
            +{insights.length - 1}
          </span>
        )}
      </div>

      {/* Row 1: live gauges */}
      <div className="grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-4 gap-3.5">
        {/* CPU */}
        <div className={`${CARD} flex flex-col justify-between`}>
          <div className="flex items-start justify-between gap-2">
            <div className="min-w-0">
              <div className={CARD_LABEL}>
                <Cpu className="w-3.5 h-3.5 text-cyan-400" />
                CPU
              </div>
              <div className="text-2xl font-bold mt-1.5 tabular-nums text-slate-50">
                {snapshot.cpuUsage.toFixed(1)}%
              </div>
              <p className="text-[11px] text-slate-400 mt-0.5 truncate" title={snapshot.cpuBrand}>
                {snapshot.cpuBrand || "CPU"}
              </p>
            </div>
            <div className="text-right text-[11px] text-slate-400 shrink-0 font-mono">
              <div className="font-semibold text-slate-200">
                {snapshot.cpuFrequencyMhz > 0
                  ? `${(snapshot.cpuFrequencyMhz / 1000).toFixed(2)} GHz`
                  : "-"}
              </div>
              <div>
                {snapshot.physicalCores}C / {threadCount}T
              </div>
            </div>
          </div>
          <div className="mt-3">
            <Sparkline data={cpuHistory} max={100} color={accentHex} height={46} />
          </div>
        </div>

        {/* Memory */}
        <div className={`${CARD} flex flex-col justify-between`}>
          <div className="flex items-start justify-between gap-2">
            <div>
              <div className={CARD_LABEL}>
                <MemoryStick className="w-3.5 h-3.5 text-emerald-400" />
                {en ? "Memory" : "Memori"}
              </div>
              <div className="text-2xl font-bold mt-1.5 tabular-nums text-slate-50">
                {snapshot.memoryPercent.toFixed(1)}%
              </div>
              <p className="text-[11px] text-slate-400 mt-0.5 tabular-nums">
                {formatBytes(snapshot.memoryUsed)} / {formatBytes(snapshot.memoryTotal)}
              </p>
            </div>
            <div className="text-right text-[11px] text-slate-400 font-mono">
              <div className="font-semibold text-slate-200">
                {en ? "Avail" : "Tersedia"} {formatBytes(snapshot.memoryAvailable)}
              </div>
              <div>
                Swap{" "}
                {snapshot.swapTotal > 0 ? formatBytes(snapshot.swapUsed) : en ? "off" : "mati"}
              </div>
            </div>
          </div>
          <div className="mt-3">
            <Sparkline data={ramHistory} max={100} color="#10b981" height={46} />
          </div>
        </div>

        {/* Load average */}
        <div className={`${CARD} flex flex-col justify-between`}>
          <div className="flex items-start justify-between gap-2">
            <div>
              <div className={CARD_LABEL}>
                <Gauge className="w-3.5 h-3.5 text-amber-400" />
                {en ? "Load Average" : "Rata-rata Beban"}
              </div>
              <div
                className={`text-2xl font-bold mt-1.5 tabular-nums ${
                  loadPerThread >= 1.5
                    ? "text-rose-400"
                    : loadPerThread >= 1
                    ? "text-amber-400"
                    : "text-slate-50"
                }`}
              >
                {load1.toFixed(2)}
              </div>
              <p className="text-[11px] text-slate-400 mt-0.5 font-mono tabular-nums">
                5m {load5.toFixed(2)} &middot; 15m {load15.toFixed(2)}
              </p>
            </div>
            <div
              className="text-right text-[11px] text-slate-400 font-mono"
              title={
                en
                  ? "Load 1.00 per CPU thread means the CPU is fully busy."
                  : "Beban 1.00 per thread CPU berarti CPU terpakai penuh."
              }
            >
              <div className="font-semibold text-slate-200">
                {(loadPerThread * 100).toFixed(0)}% {en ? "of capacity" : "kapasitas"}
              </div>
              <div>
                {threadCount} {en ? "threads" : "thread"}
              </div>
            </div>
          </div>
          <div className="mt-3">
            <Sparkline data={loadHistory} max={threadCount} color="#f59e0b" height={46} />
          </div>
        </div>

        {/* Network & disk I/O */}
        <div className={`${CARD} flex flex-col justify-between`}>
          <div>
            <div className="flex items-center justify-between text-[11px] font-semibold text-slate-400 uppercase tracking-wider">
              <span className="flex items-center gap-1.5">
                <Wifi className="w-3.5 h-3.5 text-cyan-400" />
                Net &amp; Disk I/O
              </span>
            </div>
            <div className="grid grid-cols-2 gap-2 mt-2 text-xs">
              <div className="min-w-0">
                <div className="text-[10px] text-slate-500 uppercase">
                  {en ? "Network" : "Jaringan"}
                </div>
                <div className="flex items-center gap-1 font-bold text-slate-100 font-mono tabular-nums mt-0.5">
                  <ArrowDown className="w-3 h-3 text-cyan-400 shrink-0" />
                  <span className="truncate">{formatSpeed(snapshot.netRxBytesPerSec)}</span>
                </div>
                <div className="flex items-center gap-1 text-[11px] text-slate-400 font-mono tabular-nums">
                  <ArrowUp className="w-3 h-3 text-indigo-400 shrink-0" />
                  <span className="truncate">{formatSpeed(snapshot.netTxBytesPerSec)}</span>
                </div>
              </div>
              <div className="min-w-0">
                <div className="text-[10px] text-slate-500 uppercase">Disk</div>
                <div className="font-bold text-slate-100 font-mono tabular-nums mt-0.5 truncate">
                  R {formatSpeed(snapshot.diskReadBytesPerSec)}
                </div>
                <div className="text-[11px] text-slate-400 font-mono tabular-nums truncate">
                  W {formatSpeed(snapshot.diskWriteBytesPerSec)}
                </div>
              </div>
            </div>
          </div>
          <div className="mt-2.5 grid grid-cols-2 gap-2">
            <Sparkline data={netDownHistory} max={1024 * 100} color={accentHex} height={36} />
            <Sparkline data={netUpHistory} max={1024 * 50} color="#6366f1" height={36} />
          </div>
        </div>
      </div>

      {/* Row 2: processes, storage, memory */}
      <div className="grid grid-cols-1 lg:grid-cols-3 gap-3.5">
        {/* Top resource consumers */}
        <div className={`${CARD} flex flex-col justify-between`}>
          <div>
            <div className="flex items-center justify-between gap-2 mb-3">
              <div className="text-xs font-semibold text-slate-100">{t(language, "topApps")}</div>
              <div className="inline-flex rounded-md bg-slate-950 border border-slate-800 p-0.5 text-[10px]">
                {(["ram", "cpu"] as const).map((metric) => (
                  <button
                    key={metric}
                    onClick={() => setTopMetric(metric)}
                    className={`px-2 py-0.5 rounded font-semibold cursor-pointer ${
                      topMetric === metric ? "bg-slate-800 text-slate-100" : "text-slate-400"
                    }`}
                  >
                    {metric.toUpperCase()}
                  </button>
                ))}
              </div>
            </div>

            <div className="space-y-2">
              {sortedTopApps.map((proc) => {
                const ratio =
                  topMetric === "cpu"
                    ? Math.min(100, proc.cpuUsage)
                    : Math.min(100, (proc.memoryBytes / maxTopMem) * 100);
                return (
                  <div key={proc.name} className="space-y-1">
                    <div className="flex items-center justify-between text-xs gap-2">
                      <span className="min-w-0 flex items-baseline gap-1.5">
                        <span className="font-medium text-slate-200 truncate">{proc.name}</span>
                        <span className="text-[10px] text-slate-500 shrink-0">{proc.user}</span>
                      </span>
                      <span className="font-mono text-[11px] text-slate-400 shrink-0 tabular-nums">
                        {topMetric === "cpu"
                          ? `${proc.cpuUsage.toFixed(1)}%`
                          : formatBytes(proc.memoryBytes)}
                      </span>
                    </div>
                    <div className="w-full h-1.5 bg-slate-950 rounded-full overflow-hidden">
                      <div
                        className="h-full rounded-full"
                        style={{
                          width: `${Math.max(3, ratio)}%`,
                          backgroundColor: topMetric === "cpu" ? "#f59e0b" : accentHex,
                        }}
                      />
                    </div>
                  </div>
                );
              })}
            </div>
          </div>

          <button
            onClick={() => onNavigate("processes")}
            className="mt-3 pt-2.5 border-t border-slate-800 flex items-center justify-between text-[11px] font-medium text-slate-400 hover:text-slate-100 cursor-pointer"
          >
            <span>
              {en
                ? `Manage all ${snapshot.processCount} processes`
                : `Kelola semua ${snapshot.processCount} proses`}
            </span>
            <ArrowRight className="w-3.5 h-3.5" />
          </button>
        </div>

        {/* Storage partitions */}
        <div className={`${CARD} space-y-2.5`}>
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-1.5 text-xs font-semibold text-slate-100">
              <HardDrive className="w-3.5 h-3.5 text-slate-400" />
              {t(language, "storage")}
            </div>
            <button
              onClick={() => onNavigate("storage")}
              className="flex items-center gap-1 text-[11px] font-medium text-slate-400 hover:text-slate-100 transition cursor-pointer"
            >
              {snapshot.disks.length} {en ? "partitions" : "partisi"} &middot;{" "}
              {en ? "Analyze" : "Analisis"}
              <ArrowRight className="w-3 h-3" />
            </button>
          </div>

          <div className="space-y-2">
            {snapshot.disks.length === 0 && (
              <div className="text-xs text-slate-500 py-4 text-center">
                {en ? "No mounted partitions found." : "Tidak ada partisi terpasang."}
              </div>
            )}
            {snapshot.disks.map((d, idx) => {
              const barColor =
                d.usedPercent > 90
                  ? "bg-rose-500"
                  : d.usedPercent > 80
                  ? "bg-amber-500"
                  : "bg-blue-500";
              return (
                <div
                  key={`${d.mountPoint}-${idx}`}
                  className="rounded-lg bg-slate-950 border border-slate-800 p-2.5"
                >
                  <div className="flex items-center justify-between gap-2 text-xs mb-1.5">
                    <div className="flex items-center gap-1.5 min-w-0">
                      <span
                        className="px-1.5 py-0.5 rounded bg-slate-800 font-mono text-[11px] font-bold text-slate-100 truncate min-w-0"
                        title={d.mountPoint}
                      >
                        {d.mountPoint}
                      </span>
                      <span className="text-slate-400 text-[11px] whitespace-nowrap shrink-0" title={d.name}>
                        {d.fileSystem}
                        {d.name ? ` · ${d.name.replace(/^\/dev\//, "")}` : ""}
                      </span>
                    </div>
                    <span className="font-mono font-semibold text-slate-200 tabular-nums shrink-0">
                      {d.usedPercent.toFixed(1)}%
                    </span>
                  </div>
                  <div className="w-full h-1.5 bg-slate-800 rounded-full overflow-hidden">
                    <div
                      className={`h-full rounded-full ${barColor}`}
                      style={{ width: `${Math.min(100, d.usedPercent)}%` }}
                    />
                  </div>
                  <div className="flex justify-between text-[10px] text-slate-400 mt-1 font-mono">
                    <span>
                      {en ? "Used" : "Terpakai"} {formatBytes(d.usedSpace)} /{" "}
                      {formatBytes(d.totalSpace)}
                    </span>
                    <span>
                      {en ? "Free" : "Kosong"} {formatBytes(d.availableSpace)}
                    </span>
                  </div>
                </div>
              );
            })}
          </div>
        </div>

        {/* Memory & swap breakdown */}
        <div className={`${CARD} space-y-3`}>
          <div className="flex items-center gap-1.5 text-xs font-semibold text-slate-100">
            <MemoryStick className="w-3.5 h-3.5 text-slate-400" />
            {t(language, "memoryBreakdown")}
          </div>

          <div>
            <div className="w-full h-2.5 bg-slate-800 rounded-full overflow-hidden flex">
              <div className="h-full bg-emerald-500" style={{ width: `${Math.min(100, usedPct)}%` }} />
              <div
                className="h-full bg-emerald-500/35"
                style={{ width: `${Math.min(100 - Math.min(100, usedPct), cachePct)}%` }}
              />
            </div>
            <div className="mt-2 divide-y divide-slate-800 rounded-lg bg-slate-950 border border-slate-800 px-3 text-xs">
              <div className="py-1.5 flex justify-between gap-2">
                <span className="flex items-center gap-1.5 text-slate-300">
                  <span className="w-2 h-2 rounded-sm bg-emerald-500" />
                  {en ? "Used by programs" : "Dipakai program"}
                </span>
                <span className="font-mono text-slate-200 tabular-nums">
                  {formatBytes(snapshot.memoryUsed)}
                </span>
              </div>
              <div className="py-1.5 flex justify-between gap-2">
                <span
                  className="flex items-center gap-1.5 text-slate-300"
                  title={
                    en
                      ? "File cache and buffers. Linux frees this automatically when programs need memory."
                      : "Cache file dan buffer. Linux membebaskannya otomatis saat program butuh memori."
                  }
                >
                  <span className="w-2 h-2 rounded-sm bg-emerald-500/35" />
                  {en ? "Cache & buffers" : "Cache & buffer"}
                </span>
                <span className="font-mono text-slate-200 tabular-nums">
                  {formatBytes(cacheBytes)}
                </span>
              </div>
              <div className="py-1.5 flex justify-between gap-2">
                <span className="flex items-center gap-1.5 text-slate-300">
                  <span className="w-2 h-2 rounded-sm bg-slate-800 border border-slate-700" />
                  {en ? "Free" : "Kosong"}
                </span>
                <span className="font-mono text-slate-200 tabular-nums">
                  {formatBytes(snapshot.memoryFree)}
                </span>
              </div>
              <div className="py-1.5 flex justify-between gap-2">
                <span className="text-slate-400">Total</span>
                <span className="font-mono text-slate-200 tabular-nums">
                  {formatBytes(snapshot.memoryTotal)}
                </span>
              </div>
            </div>
          </div>

          <div>
            <div className="flex items-center justify-between text-xs mb-1.5">
              <span className="font-medium text-slate-300">Swap</span>
              <span className="font-mono text-[11px] text-slate-400 tabular-nums">
                {snapshot.swapTotal > 0
                  ? `${formatBytes(snapshot.swapUsed)} / ${formatBytes(snapshot.swapTotal)}`
                  : en
                  ? "Not configured"
                  : "Tidak dikonfigurasi"}
              </span>
            </div>
            <div className="w-full h-1.5 bg-slate-800 rounded-full overflow-hidden">
              <div
                className={`h-full rounded-full ${swapPct >= 50 ? "bg-amber-500" : "bg-blue-500"}`}
                style={{ width: `${Math.min(100, swapPct)}%` }}
              />
            </div>
          </div>
        </div>
      </div>

      {/* Row 3: per-thread CPU and network interfaces (hidden in compact mode) */}
      {!compactMode && (
        <div className="grid grid-cols-1 xl:grid-cols-3 gap-3.5">
          <div className={`xl:col-span-2 ${CARD} flex flex-col justify-between gap-3`}>
            <div>
              <div className="flex items-center justify-between mb-3">
                <div className="flex items-center gap-1.5 text-xs font-semibold text-slate-100">
                  <Cpu className="w-3.5 h-3.5 text-slate-400" />
                  {t(language, "perThreadCpu")}
                </div>
                <span className="text-[11px] font-mono text-slate-500">
                  {snapshot.physicalCores} {en ? "cores" : "core"} / {threadCount}{" "}
                  {en ? "threads" : "thread"}
                </span>
              </div>
              <div className="grid grid-cols-3 sm:grid-cols-4 md:grid-cols-6 gap-2">
                {snapshot.cpuCores.map((load, i) => {
                  const color = load > 85 ? "#f43f5e" : load > 60 ? "#f59e0b" : accentHex;
                  return (
                    <div
                      key={i}
                      className="rounded-lg bg-slate-950 border border-slate-800 px-2.5 py-2 flex flex-col gap-1.5"
                    >
                      <div className="flex items-center justify-between text-[10px] font-mono">
                        <span className="text-slate-500">T{i}</span>
                        <span className="font-semibold text-slate-200 tabular-nums">
                          {Math.round(load)}%
                        </span>
                      </div>
                      <div className="h-1.5 w-full bg-slate-800 rounded-full overflow-hidden">
                        <div
                          className="h-full rounded-full transition-all duration-300"
                          style={{ width: `${Math.min(100, load)}%`, backgroundColor: color }}
                        />
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>

            {(snapshot.temperatures.length > 0 || snapshot.gpu) && (
              <div className="border-t border-slate-800 pt-2.5 flex flex-wrap items-center gap-2">
                {snapshot.temperatures.length > 0 && (
                  <span className="flex items-center gap-1 text-[11px] font-semibold text-slate-400">
                    <Thermometer className="w-3.5 h-3.5 text-amber-500" />
                    {en ? "Temp:" : "Suhu:"}
                  </span>
                )}
                {snapshot.temperatures.slice(0, 6).map((reading, idx) => (
                  <span
                    key={idx}
                    className="px-2 py-0.5 rounded bg-slate-950 border border-slate-800 text-[11px] font-mono text-slate-300"
                  >
                    {reading.label}:{" "}
                    <strong className="text-amber-400">{reading.celsius.toFixed(0)}°C</strong>
                  </span>
                ))}
                {snapshot.gpu && (
                  <span
                    className="flex items-center gap-1.5 px-2 py-0.5 rounded bg-slate-950 border border-slate-800 text-[11px] font-mono text-slate-300"
                    title={snapshot.gpu.source}
                  >
                    <Monitor className="w-3.5 h-3.5 text-amber-400" />
                    {snapshot.gpu.name}
                    {snapshot.gpu.utilizationPercent != null &&
                      ` · ${snapshot.gpu.utilizationPercent.toFixed(0)}%`}
                    {snapshot.gpu.memoryUsedMb != null &&
                      snapshot.gpu.memoryTotalMb != null &&
                      ` · ${snapshot.gpu.memoryUsedMb} / ${snapshot.gpu.memoryTotalMb} MB`}
                    {snapshot.gpu.temperatureC != null &&
                      ` · ${snapshot.gpu.temperatureC.toFixed(0)}°C`}
                  </span>
                )}
              </div>
            )}
          </div>

          {/* Network interfaces */}
          <div className={`${CARD} space-y-2.5`}>
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-1.5 text-xs font-semibold text-slate-100">
                <Network className="w-3.5 h-3.5 text-slate-400" />
                {t(language, "netInterfaces")}
              </div>
              <span
                className="text-[10px] font-mono text-slate-500"
                title={en ? "Total since boot" : "Total sejak boot"}
              >
                ↓ {formatBytes(snapshot.netTotalRx)} · ↑ {formatBytes(snapshot.netTotalTx)}
              </span>
            </div>

            <div className="space-y-1.5">
              {interfaces.length === 0 && (
                <div className="text-xs text-slate-500 py-4 text-center">
                  {en ? "No network interfaces found." : "Tidak ada antarmuka jaringan."}
                </div>
              )}
              {interfaces.slice(0, MAX_INTERFACES_SHOWN).map((iface) => (
                <div
                  key={iface.name}
                  className="rounded-lg bg-slate-950 border border-slate-800 px-2.5 py-2 text-xs"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="flex items-center gap-1.5 min-w-0">
                      <span
                        className={`w-1.5 h-1.5 rounded-full shrink-0 ${
                          iface.isUp ? "bg-emerald-400" : "bg-slate-600"
                        }`}
                        title={iface.isUp ? "up" : "down"}
                      />
                      <span className="font-mono font-semibold text-slate-100 truncate">
                        {iface.name}
                      </span>
                      {!iface.isPhysical && (
                        <span className="px-1 rounded bg-slate-800 text-[9px] font-semibold text-slate-400 uppercase shrink-0">
                          virtual
                        </span>
                      )}
                    </span>
                    <span className="font-mono text-[11px] text-slate-300 tabular-nums shrink-0">
                      ↓ {formatSpeed(iface.rxBytesPerSec)} · ↑ {formatSpeed(iface.txBytesPerSec)}
                    </span>
                  </div>
                  <div
                    className="mt-0.5 font-mono text-[10px] text-slate-500 truncate"
                    title={iface.addresses.join(", ")}
                  >
                    {iface.addresses.length > 0
                      ? iface.addresses.join(", ")
                      : en
                      ? "no address"
                      : "tanpa alamat"}
                  </div>
                </div>
              ))}
              {interfaces.length > MAX_INTERFACES_SHOWN && (
                <div className="text-[11px] text-slate-500 text-center">
                  +{interfaces.length - MAX_INTERFACES_SHOWN} {en ? "more" : "lainnya"}
                </div>
              )}
            </div>
          </div>
        </div>
      )}

      {/* Row 4: 24-hour history kept by the server */}
      {!compactMode && (
        <HistoryChart24h
          language={language}
          accentHex={accentHex}
          liveCpu={snapshot.cpuUsage}
          liveRam={snapshot.memoryPercent}
        />
      )}
    </div>
  );
};
