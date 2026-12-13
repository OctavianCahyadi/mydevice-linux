import React, { useEffect, useMemo, useState } from "react";
import {
  Cpu,
  MemoryStick,
  HardDrive,
  Wifi,
  BatteryCharging,
  Battery,
  Clock,
  Layers,
  Thermometer,
  ArrowDown,
  ArrowUp,
  Monitor,
  ShieldCheck,
  ShieldAlert,
  AlertTriangle,
  Camera,
  Zap,
  RefreshCw,
  ArrowRight,
  Globe,
  Sparkles,
  FileDown,
  Flame,
  CheckCircle2,
  Minimize2,
  Maximize2,
  Stethoscope,
} from "lucide-react";
import { api } from "../api";
import { HistoryChart24h } from "../components/HistoryChart24h";
import type {
  AccentTheme,
  AppLanguage,
  BatteryHealthReport,
  DiskHealthInfo,
  NavTab,
  NetworkDiagnostics,
  PowerPlanInfo,
  PrivacyAccessEntry,
  SecurityAuditReport,
  SystemSnapshot,
} from "../types";
import { formatBytes, formatSpeed, formatUptime } from "../utils/format";
import { ACCENT_HEX_MAP, t } from "../utils/i18n";
import { Sparkline } from "../components/Sparkline";

interface DashboardPageProps {
  snapshot: SystemSnapshot | null;
  accentTheme: AccentTheme;
  language: AppLanguage;
  focusMode: boolean;
  cpuHistory: number[];
  ramHistory: number[];
  gpuHistory: number[];
  netDownHistory: number[];
  netUpHistory: number[];
  onNavigate: (tab: NavTab) => void;
  onToggleFocusMode: () => void;
  onTrimRam: () => void;
  onOpenDiagnose: () => void;
  compactMode: boolean;
  onToggleCompactMode: () => void;
  onToast: (type: "success" | "error" | "info", text: string) => void;
}

interface SecondaryCacheData {
  ts: number;
  powerPlans: PowerPlanInfo[];
  diskHealth: DiskHealthInfo[];
  securityAudit: SecurityAuditReport | null;
  privacyLogs: PrivacyAccessEntry[];
  netDiag: NetworkDiagnostics | null;
  batteryHealth: BatteryHealthReport | null;
  cleanableBytes: number | null;
  startupCount: number | null;
}

let dashboardSecondaryCache: SecondaryCacheData | null = null;
const SECONDARY_CACHE_TTL_MS = 120_000;

export const DashboardPage: React.FC<DashboardPageProps> = ({
  snapshot,
  accentTheme,
  language,
  focusMode,
  cpuHistory,
  ramHistory,
  gpuHistory,
  netDownHistory,
  netUpHistory,
  onNavigate,
  onToggleFocusMode,
  onTrimRam,
  onOpenDiagnose,
  compactMode,
  onToggleCompactMode,
  onToast,
}) => {
  const en = language === "en";
  const [topMetric, setTopMetric] = useState<"ram" | "cpu">("ram");
  const [powerPlans, setPowerPlans] = useState<PowerPlanInfo[]>(
    () => dashboardSecondaryCache?.powerPlans ?? []
  );
  const [diskHealth, setDiskHealth] = useState<DiskHealthInfo[]>(
    () => dashboardSecondaryCache?.diskHealth ?? []
  );
  const [securityAudit, setSecurityAudit] = useState<SecurityAuditReport | null>(
    () => dashboardSecondaryCache?.securityAudit ?? null
  );
  const [privacyLogs, setPrivacyLogs] = useState<PrivacyAccessEntry[]>(
    () => dashboardSecondaryCache?.privacyLogs ?? []
  );
  const [netDiag, setNetDiag] = useState<NetworkDiagnostics | null>(
    () => dashboardSecondaryCache?.netDiag ?? null
  );
  const [batteryHealth, setBatteryHealth] = useState<BatteryHealthReport | null>(
    () => dashboardSecondaryCache?.batteryHealth ?? null
  );
  const [cleanableBytes, setCleanableBytes] = useState<number | null>(
    () => dashboardSecondaryCache?.cleanableBytes ?? null
  );
  const [startupCount, setStartupCount] = useState<number | null>(
    () => dashboardSecondaryCache?.startupCount ?? null
  );
  const [loadingSecondary, setLoadingSecondary] = useState(false);

  const accentHex = ACCENT_HEX_MAP[accentTheme];

  const loadSecondaryTelemetry = async (force = false) => {
    if (
      !force &&
      dashboardSecondaryCache &&
      Date.now() - dashboardSecondaryCache.ts < SECONDARY_CACHE_TTL_MS
    ) {
      return;
    }
    setLoadingSecondary(true);
    try {
      const [pp, dh, sec, priv, net, bat, quickJunk, startups] = await Promise.all([
        api.getPowerPlans().catch(() => []),
        api.getDiskHealth().catch(() => []),
        api.runSecurityAudit().catch(() => null),
        api.getPrivacyAccess().catch(() => []),
        api.getNetworkDiagnostics().catch(() => null),
        api.getBatteryHealth().catch(() => null),
        api.scanQuickCleanerBytes().catch(() => null),
        api.getStartupItems().catch(() => []),
      ]);
      setPowerPlans(pp);
      setDiskHealth(dh);
      setSecurityAudit(sec);
      setPrivacyLogs(priv);
      setNetDiag(net);
      setBatteryHealth(bat);
      setStartupCount(startups.length);
      setCleanableBytes(quickJunk);
      dashboardSecondaryCache = {
        ts: Date.now(),
        powerPlans: pp,
        diskHealth: dh,
        securityAudit: sec,
        privacyLogs: priv,
        netDiag: net,
        batteryHealth: bat,
        cleanableBytes: quickJunk,
        startupCount: startups.length,
      };
    } finally {
      setLoadingSecondary(false);
    }
  };

  useEffect(() => {
    // Sync Rust backend language BEFORE initial Security Audit so EN startup never caches ID strings
    api
      .setAppLanguage(language)
      .catch(() => {})
      .finally(() => {
        loadSecondaryTelemetry(false);
      });
  }, []);

  // Re-fetch localized security audit summary when language changes
  const prevLangRef = React.useRef<AppLanguage>(language);
  useEffect(() => {
    if (prevLangRef.current === language) return;
    prevLangRef.current = language;
    api
      .setAppLanguage(language)
      .then(() => api.runSecurityAudit())
      .then((sec) => {
        setSecurityAudit(sec);
        if (dashboardSecondaryCache) {
          dashboardSecondaryCache = { ...dashboardSecondaryCache, securityAudit: sec };
        }
      })
      .catch(() => {});
  }, [language]);

  const handlePowerSwitch = async (p: PowerPlanInfo) => {
    try {
      const msg = await api.setPowerPlan(p.guid);
      onToast("success", `${msg} (${p.name})`);
      const freshPlans = await api.getPowerPlans();
      setPowerPlans(freshPlans);
      if (dashboardSecondaryCache) {
        dashboardSecondaryCache = { ...dashboardSecondaryCache, powerPlans: freshPlans };
      }
    } catch (e) {
      onToast("error", String(e));
    }
  };

  const handleQuickCleanTemp = async () => {
    try {
      const res = await api.runCleaner(["user_temp", "browser_cache"]);
      onToast(
        "success",
        en
          ? `Quick Clean finished: ${formatBytes(res.freedBytes)} freed (${res.deletedFiles} files).`
          : `Quick Clean selesai: ${formatBytes(res.freedBytes)} dibebaskan (${res.deletedFiles} file).`
      );
      loadSecondaryTelemetry(true);
    } catch (e) {
      onToast("error", String(e));
    }
  };

  const sortedTopApps = useMemo(() => {
    const list = [...(snapshot?.topProcesses || [])];
    if (topMetric === "cpu") {
      list.sort((a, b) => b.cpuUsage - a.cpuUsage);
    } else {
      list.sort((a, b) => b.memoryBytes - a.memoryBytes);
    }
    return list.slice(0, 6);
  }, [snapshot?.topProcesses, topMetric]);

  if (!snapshot) {
    return (
      <div className="h-full flex items-center justify-center text-slate-400 text-sm">
        {en ? "Initializing hardware sensors..." : "Menginisialisasi sensor sistem..."}
      </div>
    );
  }

  const activePrivacy = privacyLogs.filter((p) => p.isActiveNow);
  const maxTopMem = Math.max(...sortedTopApps.map((p) => p.memoryBytes), 1);
  const cDrive = snapshot.disks.find((d) => d.mountPoint.toUpperCase().startsWith("C:"));

  // Always pick the actual highest-RAM app for the High RAM health insight (independent of topMetric tab)
  const topRamApp = [...(snapshot.topProcesses || [])].sort(
    (a, b) => b.memoryBytes - a.memoryBytes
  )[0];

  // Smart 1-line System Health Insight
  const insights: { tone: "ok" | "warn"; text: string }[] = [];
  if (snapshot.memoryPercent >= 85 && topRamApp) {
    insights.push({
      tone: "warn",
      text: en
        ? `High RAM (${snapshot.memoryPercent.toFixed(0)}%) — ${topRamApp.name} using ${formatBytes(topRamApp.memoryBytes)}`
        : `RAM tinggi (${snapshot.memoryPercent.toFixed(0)}%) — ${topRamApp.name} memakai ${formatBytes(topRamApp.memoryBytes)}`,
    });
  }
  if (cDrive && cDrive.usedPercent >= 85) {
    insights.push({
      tone: "warn",
      text: en
        ? `Drive C: ${cDrive.usedPercent.toFixed(0)}% full (${formatBytes(cDrive.availableSpace)} free)`
        : `Drive C: terisi ${cDrive.usedPercent.toFixed(0)}% (kosong ${formatBytes(cDrive.availableSpace)})`,
    });
  }
  if (activePrivacy.length > 0) {
    insights.push({
      tone: "warn",
      text: en
        ? `${activePrivacy[0].device} is currently used by ${activePrivacy[0].appName}`
        : `${activePrivacy[0].device} sedang dipakai oleh ${activePrivacy[0].appName}`,
    });
  }
  const primaryInsight =
    insights[0] || {
      tone: "ok" as const,
      text:
        language === "en"
          ? `All hardware & security sensors look healthy (${snapshot.processCount} active processes)`
          : `Semua sensor hardware & keamanan dalam kondisi normal (${snapshot.processCount} proses aktif)`,
    };

  return (
    <div className="space-y-4 pb-6">
      {/* Top Header */}
      <div className="flex flex-wrap items-center justify-between gap-3 pb-3 border-b border-slate-800">
        <div>
          <h2 className="text-lg font-bold text-slate-50 tracking-tight">
            {t(language, "overviewTitle")}
          </h2>
          <p className="text-xs text-slate-400 mt-0.5">
            {snapshot.osVersion} &middot; Kernel {snapshot.kernelVersion} &middot;{" "}
            <span className="font-mono">{snapshot.hostname}</span>
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div className="flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-slate-900 border border-slate-800 text-xs text-slate-300">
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
          {snapshot.battery && (
            <button
              onClick={() => onNavigate("tools")}
              className="flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-slate-900 hover:bg-slate-800 border border-slate-800 text-xs text-slate-300 transition cursor-pointer"
            >
              {snapshot.battery.isCharging ? (
                <BatteryCharging className="w-3.5 h-3.5 text-emerald-400" />
              ) : (
                <Battery className="w-3.5 h-3.5 text-amber-400" />
              )}
              <span className="tabular-nums">
                {snapshot.battery.percent}% ({snapshot.battery.status})
              </span>
            </button>
          )}
          <button
            onClick={onToggleCompactMode}
            title={
              en
                ? "Toggle Compact / Full Dashboard layout"
                : "Ganti tampilan Dashboard Ringkas / Lengkap"
            }
            className={`flex items-center gap-1.5 px-2.5 py-1 rounded-lg border text-xs transition cursor-pointer ${
              compactMode
                ? "bg-cyan-500/15 border-cyan-500/40 text-cyan-300 font-semibold"
                : "bg-slate-900 hover:bg-slate-800 border-slate-800 text-slate-300"
            }`}
          >
            {compactMode ? (
              <Maximize2 className="w-3.5 h-3.5" />
            ) : (
              <Minimize2 className="w-3.5 h-3.5" />
            )}
            {compactMode ? (en ? "Full View" : "Lengkap") : en ? "Compact" : "Ringkas"}
          </button>
          <button
            onClick={() => loadSecondaryTelemetry(true)}
            disabled={loadingSecondary}
            title={
              en
                ? "Refresh security audit, S.M.A.R.T., cleaner estimate, and ping"
                : "Segarkan audit, S.M.A.R.T., cleaner, dan ping"
            }
            className="flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-slate-900 hover:bg-slate-800 border border-slate-800 text-xs text-slate-300 transition cursor-pointer"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${loadingSecondary ? "animate-spin" : ""}`} />
            Sync
          </button>
        </div>
      </div>

      {/* System Health Insight Banner + Quick Actions Strip */}
      <div className="rounded-xl bg-slate-900 border border-slate-800 px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-2 text-xs min-w-0">
          {primaryInsight.tone === "ok" ? (
            <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
          ) : (
            <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0" />
          )}
          <span className="text-slate-200 font-medium truncate">{primaryInsight.text}</span>
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          <button
            onClick={onOpenDiagnose}
            title={
              en
                ? '1-Click root-cause check: "Why is my laptop slow / hot?"'
                : 'Diagnosa 1-klik: "Kenapa laptop lemot / panas?"'
            }
            className="flex items-center gap-1 px-2.5 py-1 rounded-md bg-cyan-500/15 hover:bg-cyan-500/25 border border-cyan-500/40 text-[11px] font-semibold text-cyan-300 transition cursor-pointer"
          >
            <Stethoscope className="w-3 h-3 text-cyan-400" />
            {en ? "Quick Diagnose" : "Diagnosa Cepat"}
          </button>
          <button
            onClick={onTrimRam}
            title={
              en
                ? "Safely trim idle RAM working sets via Win32 API"
                : "Bebaskan memori RAM mengendap secara aman lewat Win32 API"
            }
            className="flex items-center gap-1 px-2.5 py-1 rounded-md bg-slate-950 hover:bg-slate-800 border border-slate-800 text-[11px] font-medium text-slate-200 cursor-pointer"
          >
            <MemoryStick className="w-3 h-3 text-emerald-400" />
            Trim RAM
          </button>
          <button
            onClick={handleQuickCleanTemp}
            className="flex items-center gap-1 px-2.5 py-1 rounded-md bg-slate-950 hover:bg-slate-800 border border-slate-800 text-[11px] font-medium text-slate-200 cursor-pointer"
          >
            <Sparkles className="w-3 h-3 text-cyan-400" />
            Quick Clean
          </button>
          <button
            onClick={() =>
              api
                .runQuickAction("flush_dns")
                .then((r) => onToast(r.ok ? "success" : "error", r.message))
                .catch((e) => onToast("error", String(e)))
            }
            className="flex items-center gap-1 px-2.5 py-1 rounded-md bg-slate-950 hover:bg-slate-800 border border-slate-800 text-[11px] font-medium text-slate-200 cursor-pointer"
          >
            <Globe className="w-3 h-3 text-cyan-400" />
            Flush DNS
          </button>
          <button
            onClick={onToggleFocusMode}
            className={`flex items-center gap-1 px-2.5 py-1 rounded-md border text-[11px] font-medium cursor-pointer ${
              focusMode
                ? "bg-amber-500/15 text-amber-400 border-amber-500/40"
                : "bg-slate-950 hover:bg-slate-800 text-slate-200 border-slate-800"
            }`}
          >
            <Flame className="w-3 h-3 text-amber-400" />
            {focusMode ? (en ? "Exit Focus" : "Matikan Focus") : "Focus Mode"}
          </button>
          <button
            onClick={() =>
              api
                .exportHealthReport()
                .then((p) =>
                  onToast(
                    "success",
                    en ? `HTML report saved: ${p}` : `Laporan HTML dibuat: ${p}`
                  )
                )
                .catch((e) => onToast("error", String(e)))
            }
            className="flex items-center gap-1 px-2.5 py-1 rounded-md bg-slate-950 hover:bg-slate-800 border border-slate-800 text-[11px] font-medium text-slate-200 cursor-pointer"
          >
            <FileDown className="w-3 h-3 text-emerald-400" />
            Export HTML
          </button>
          {powerPlans.length > 0 && (
            <div className="hidden lg:flex items-center gap-1 pl-2 ml-1 border-l border-slate-800">
              <Zap className="w-3 h-3 text-amber-400" />
              {powerPlans.map((p) => (
                <button
                  key={p.guid}
                  onClick={() => handlePowerSwitch(p)}
                  className={`px-2 py-1 rounded-md text-[10px] font-semibold border cursor-pointer ${
                    p.isActive
                      ? "bg-slate-800 text-slate-50 border-slate-600"
                      : "bg-slate-950 text-slate-400 border-slate-800 hover:text-slate-200"
                  }`}
                >
                  {p.name}
                </button>
              ))}
            </div>
          )}
        </div>
      </div>

      {/* ROW 1: 4 Primary Hardware Telemetry Cards */}
      <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-4 gap-3.5">
        {/* CPU */}
        <div className="rounded-xl bg-slate-900 border border-slate-800 p-4 flex flex-col justify-between">
          <div className="flex items-start justify-between gap-2">
            <div className="min-w-0">
              <div className="flex items-center gap-1.5 text-[11px] font-semibold text-slate-400 uppercase tracking-wider">
                <Cpu className="w-3.5 h-3.5 text-cyan-400" />
                CPU
              </div>
              <div className="text-2xl font-bold mt-1.5 tabular-nums text-slate-50">
                {snapshot.cpuUsage.toFixed(1)}%
              </div>
              <p className="text-[11px] text-slate-400 mt-0.5 truncate" title={snapshot.cpuBrand}>
                {snapshot.cpuBrand}
              </p>
            </div>
            <div className="text-right text-[11px] text-slate-400 shrink-0 font-mono">
              <div className="font-semibold text-slate-200">
                {(snapshot.cpuFrequencyMhz / 1000).toFixed(2)} GHz
              </div>
              <div>
                {snapshot.physicalCores}C / {snapshot.cpuCores.length}T
              </div>
            </div>
          </div>
          <div className="mt-3">
            <Sparkline data={cpuHistory} max={100} color={accentHex} height={46} />
          </div>
        </div>

        {/* RAM */}
        <div className="rounded-xl bg-slate-900 border border-slate-800 p-4 flex flex-col justify-between">
          <div className="flex items-start justify-between gap-2">
            <div>
              <div className="flex items-center gap-1.5 text-[11px] font-semibold text-slate-400 uppercase tracking-wider">
                <MemoryStick className="w-3.5 h-3.5 text-emerald-400" />
                Memory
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
                Free {formatBytes(snapshot.memoryAvailable)}
              </div>
              <div>Swap {formatBytes(snapshot.swapUsed)}</div>
            </div>
          </div>
          <div className="mt-3">
            <Sparkline data={ramHistory} max={100} color="#10b981" height={46} />
          </div>
        </div>

        {/* GPU & 64-bit VRAM */}
        <div className="rounded-xl bg-slate-900 border border-slate-800 p-4 flex flex-col justify-between">
          <div className="flex items-start justify-between gap-2">
            <div className="min-w-0">
              <div className="flex items-center gap-1.5 text-[11px] font-semibold text-slate-400 uppercase tracking-wider">
                <Monitor className="w-3.5 h-3.5 text-amber-400" />
                Graphics (GPU)
              </div>
              <div className="text-2xl font-bold mt-1.5 tabular-nums text-slate-50">
                {snapshot.gpu?.utilizationPercent != null
                  ? `${snapshot.gpu.utilizationPercent.toFixed(0)}%`
                  : "Idle"}
              </div>
              <p
                className="text-[11px] text-slate-400 mt-0.5 truncate"
                title={snapshot.gpu?.name || ""}
              >
                {snapshot.gpu?.name || (en ? "Detecting GPU..." : "Mendeteksi GPU...")}
              </p>
            </div>
            <div className="text-right text-[11px] text-slate-400 shrink-0 font-mono">
              <div className="font-semibold text-slate-200">
                {snapshot.gpu?.memoryUsedMb != null ? `${snapshot.gpu.memoryUsedMb}` : "-"}
                {snapshot.gpu?.memoryTotalMb ? ` / ${snapshot.gpu.memoryTotalMb} MB` : " MB"}
              </div>
              <div>
                {snapshot.gpu?.temperatureC != null
                  ? `${snapshot.gpu.temperatureC.toFixed(0)}°C`
                  : snapshot.gpu?.source || "-"}
              </div>
            </div>
          </div>
          <div className="mt-3">
            <Sparkline data={gpuHistory} max={100} color="#f59e0b" height={46} />
          </div>
        </div>

        {/* Network & Physical Disk I/O */}
        <div className="rounded-xl bg-slate-900 border border-slate-800 p-4 flex flex-col justify-between">
          <div>
            <div className="flex items-center justify-between text-[11px] font-semibold text-slate-400 uppercase tracking-wider">
              <span className="flex items-center gap-1.5">
                <Wifi className="w-3.5 h-3.5 text-cyan-400" />
                Net &amp; Disk I/O
              </span>
              <span className="font-mono text-[10px] text-slate-500">
                RX {formatBytes(snapshot.netTotalRx)}
              </span>
            </div>
            <div className="grid grid-cols-2 gap-2 mt-2 text-xs">
              <div>
                <div className="text-[10px] text-slate-500 uppercase">Network</div>
                <div className="flex items-center gap-1 font-bold text-slate-100 font-mono tabular-nums mt-0.5">
                  <ArrowDown className="w-3 h-3 text-cyan-400 shrink-0" />
                  <span className="truncate">{formatSpeed(snapshot.netRxBytesPerSec)}</span>
                </div>
                <div className="flex items-center gap-1 text-[11px] text-slate-400 font-mono tabular-nums">
                  <ArrowUp className="w-3 h-3 text-indigo-400 shrink-0" />
                  <span className="truncate">{formatSpeed(snapshot.netTxBytesPerSec)}</span>
                </div>
              </div>
              <div>
                <div className="text-[10px] text-slate-500 uppercase">
                  {en ? "Physical Disk" : "Disk Fisik"}
                </div>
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

      {/* ROW 2: 3-Column Operational Intelligence Grid */}
      <div className="grid grid-cols-1 lg:grid-cols-3 gap-3.5">
        {/* Column 1: Top Resource Consumers */}
        <div className="rounded-xl bg-slate-900 border border-slate-800 p-4 flex flex-col justify-between">
          <div>
            <div className="flex items-center justify-between gap-2 mb-3">
              <div className="text-xs font-semibold text-slate-100">
                {t(language, "topApps")}
              </div>
              <div className="inline-flex rounded-md bg-slate-950 border border-slate-800 p-0.5 text-[10px]">
                <button
                  onClick={() => setTopMetric("ram")}
                  className={`px-2 py-0.5 rounded font-semibold cursor-pointer ${
                    topMetric === "ram" ? "bg-slate-800 text-slate-100" : "text-slate-400"
                  }`}
                >
                  RAM
                </button>
                <button
                  onClick={() => setTopMetric("cpu")}
                  className={`px-2 py-0.5 rounded font-semibold cursor-pointer ${
                    topMetric === "cpu" ? "bg-slate-800 text-slate-100" : "text-slate-400"
                  }`}
                >
                  CPU
                </button>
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
                      <span className="font-medium text-slate-200 truncate">{proc.name}</span>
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

        {/* Column 2: Storage Partitions + Cleaner Estimate + S.M.A.R.T. */}
        <div className="rounded-xl bg-slate-900 border border-slate-800 p-4 flex flex-col justify-between">
          <div className="space-y-2.5">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-1.5 text-xs font-semibold text-slate-100">
                <HardDrive className="w-3.5 h-3.5 text-slate-400" />
                {t(language, "storageHealth")}
              </div>
              <span className="text-[11px] text-slate-500">
                {snapshot.disks.length} {en ? "partitions" : "partisi"}
              </span>
            </div>

            <div className="space-y-2">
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
                    <div className="flex items-center justify-between text-xs mb-1.5">
                      <div className="flex items-center gap-1.5 min-w-0">
                        <span className="px-1.5 py-0.5 rounded bg-slate-800 font-mono text-[11px] font-bold text-slate-100">
                          {d.mountPoint}
                        </span>
                        <span className="text-slate-300 truncate">
                          {d.name || "Local Disk"}
                        </span>
                      </div>
                      <span className="font-mono font-semibold text-slate-200 tabular-nums">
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
                        {en ? "Used" : "Terpakai"} {formatBytes(d.usedSpace)}
                      </span>
                      <span>
                        {en ? "Free" : "Kosong"} {formatBytes(d.availableSpace)}
                      </span>
                    </div>
                  </div>
                );
              })}
            </div>

            {/* Cleanable Junk Estimate */}
            <div className="rounded-lg bg-slate-950 border border-slate-800 p-2.5 flex items-center justify-between gap-2 text-xs">
              <div className="min-w-0">
                <div className="text-[10px] text-slate-500 uppercase">
                  {en ? "Temp / Cache Estimate" : "Estimasi Cache / Temp"}
                </div>
                <div className="font-mono font-bold text-cyan-300 mt-0.5">
                  {cleanableBytes != null
                    ? formatBytes(cleanableBytes)
                    : en
                    ? "Scanning..."
                    : "Memindai..."}
                </div>
              </div>
              <button
                onClick={handleQuickCleanTemp}
                className="px-2.5 py-1 rounded-md bg-blue-600 hover:bg-blue-500 text-[11px] font-semibold text-white cursor-pointer shrink-0"
              >
                {en ? "Clean" : "Bersihkan"}
              </button>
            </div>

            {/* Physical Disk S.M.A.R.T. */}
            {diskHealth.length > 0 && (
              <div className="space-y-1.5">
                {diskHealth.slice(0, 2).map((dh, i) => (
                  <div
                    key={`${dh.friendlyName}-${i}`}
                    className="flex items-center justify-between text-[11px] px-2.5 py-1.5 rounded-lg bg-slate-950 border border-slate-800"
                  >
                    <div className="truncate pr-2">
                      <span className="font-medium text-slate-200">{dh.friendlyName}</span>
                      <span className="text-slate-500 ml-1.5">
                        {dh.mediaType}
                        {dh.temperatureC != null ? ` • ${dh.temperatureC}°C` : ""}
                      </span>
                    </div>
                    <span
                      className={`text-[10px] font-semibold shrink-0 ${
                        dh.healthStatus.toLowerCase() === "healthy"
                          ? "text-emerald-400"
                          : dh.healthStatus.toLowerCase().includes("warn")
                          ? "text-amber-400"
                          : "text-rose-400"
                      }`}
                    >
                      {dh.healthStatus}
                    </span>
                  </div>
                ))}
              </div>
            )}
          </div>

          <button
            onClick={() => onNavigate("storage")}
            className="mt-3 pt-2.5 border-t border-slate-800 flex items-center justify-between text-[11px] font-medium text-slate-400 hover:text-slate-100 cursor-pointer"
          >
            <span>
              {en ? "Open Treemap & Safe Cleaner" : "Buka Treemap & Safe Cleaner"}
            </span>
            <ArrowRight className="w-3.5 h-3.5" />
          </button>
        </div>

        {/* Column 3: Security & Privacy Posture */}
        <div className="rounded-xl bg-slate-900 border border-slate-800 p-4 flex flex-col justify-between">
          <div className="space-y-3">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-1.5 text-xs font-semibold text-slate-100">
                <ShieldCheck className="w-3.5 h-3.5 text-emerald-500" />
                {t(language, "secPrivacy")}
              </div>
              {securityAudit && (
                <span
                  className={`font-mono text-xs font-bold px-2 py-0.5 rounded-md border ${
                    securityAudit.score >= 85
                      ? "bg-emerald-500/10 text-emerald-400 border-emerald-500/30"
                      : securityAudit.score >= 60
                      ? "bg-amber-500/10 text-amber-400 border-amber-500/30"
                      : "bg-rose-500/10 text-rose-400 border-rose-500/30"
                  }`}
                >
                  {en ? "Score" : "Skor"} {securityAudit.score}/100
                </span>
              )}
            </div>

            <div className="space-y-1.5">
              {securityAudit ? (
                securityAudit.checks.slice(0, 5).map((chk) => (
                  <div
                    key={chk.id}
                    className="flex items-center justify-between gap-2 text-xs px-2.5 py-1.5 rounded-lg bg-slate-950 border border-slate-800"
                  >
                    <span className="text-slate-300 truncate">{chk.title}</span>
                    <span className="shrink-0 flex items-center gap-1 text-[10px] font-semibold">
                      {chk.status === "ok" && (
                        <>
                          <ShieldCheck className="w-3.5 h-3.5 text-emerald-400" />
                          <span className="text-emerald-400">{en ? "Secure" : "Aman"}</span>
                        </>
                      )}
                      {chk.status === "warning" && (
                        <>
                          <AlertTriangle className="w-3.5 h-3.5 text-amber-400" />
                          <span className="text-amber-400">{en ? "Check" : "Cek"}</span>
                        </>
                      )}
                      {chk.status === "critical" && (
                        <>
                          <ShieldAlert className="w-3.5 h-3.5 text-rose-400" />
                          <span className="text-rose-400">{en ? "Critical" : "Kritis"}</span>
                        </>
                      )}
                      {chk.status === "unknown" && (
                        <span className="text-slate-500">Info</span>
                      )}
                    </span>
                  </div>
                ))
              ) : (
                <div className="text-xs text-slate-500 py-4 text-center">
                  {en ? "Running security audit..." : "Menjalankan audit keamanan..."}
                </div>
              )}

              {/* Live Cam/Mic Indicator */}
              <div className="flex items-center justify-between gap-2 text-xs px-2.5 py-1.5 rounded-lg bg-slate-950 border border-slate-800">
                <span className="flex items-center gap-1.5 text-slate-300">
                  <Camera className="w-3.5 h-3.5 text-slate-400" />
                  {en ? "Camera & Microphone" : "Kamera & Mikrofon"}
                </span>
                {activePrivacy.length > 0 ? (
                  <span className="text-[10px] font-bold text-rose-400">
                    {activePrivacy.length} {en ? "Active" : "Aktif"} ({activePrivacy[0].appName})
                  </span>
                ) : (
                  <span className="text-[10px] font-semibold text-emerald-400">
                    {en ? "Idle" : "Tidak dipakai"}
                  </span>
                )}
              </div>
            </div>
          </div>

          <button
            onClick={() => onNavigate("security")}
            className="mt-3 pt-2.5 border-t border-slate-800 flex items-center justify-between text-[11px] font-medium text-slate-400 hover:text-slate-100 cursor-pointer"
          >
            <span>
              {en
                ? "Open Security, Firewall & Watchdog"
                : "Buka Security, Firewall & Watchdog"}
            </span>
            <ArrowRight className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>

      {/* ROW 3: Per-Thread CPU Matrix + Connectivity & Battery Detail (hidden in Compact Mode) */}
      {!compactMode && (
      <div className="grid grid-cols-1 xl:grid-cols-3 gap-3.5">
        <div className="xl:col-span-2 rounded-xl bg-slate-900 border border-slate-800 p-4 flex flex-col justify-between gap-3">
          <div>
            <div className="flex items-center justify-between mb-3">
              <div className="flex items-center gap-1.5 text-xs font-semibold text-slate-100">
                <Cpu className="w-3.5 h-3.5 text-slate-400" />
                {t(language, "perThreadCpu")} ({snapshot.cpuCores.length} Threads)
              </div>
              <span className="text-[11px] font-mono text-slate-500">
                {snapshot.physicalCores} Physical Cores
              </span>
            </div>
            <div className="grid grid-cols-3 sm:grid-cols-4 md:grid-cols-6 gap-2">
              {snapshot.cpuCores.map((load, i) => {
                const color =
                  load > 85 ? "#f43f5e" : load > 60 ? "#f59e0b" : accentHex;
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

          {snapshot.temperatures.length > 0 && (
            <div className="border-t border-slate-800 pt-2.5 flex flex-wrap items-center gap-2">
              <span className="flex items-center gap-1 text-[11px] font-semibold text-slate-400">
                <Thermometer className="w-3.5 h-3.5 text-amber-500" />
                {en ? "Temp:" : "Suhu:"}
              </span>
              {snapshot.temperatures.slice(0, 6).map((tItem, idx) => (
                <span
                  key={idx}
                  className="px-2 py-0.5 rounded bg-slate-950 border border-slate-800 text-[11px] font-mono text-slate-300"
                >
                  {tItem.label}: <strong className="text-amber-400">{tItem.celsius.toFixed(0)}°C</strong>
                </span>
              ))}
            </div>
          )}
        </div>

        {/* Connectivity, Startup & Battery Panel */}
        <div className="rounded-xl bg-slate-900 border border-slate-800 p-4 flex flex-col justify-between gap-3">
          <div className="space-y-2.5">
            <div className="flex items-center gap-1.5 text-xs font-semibold text-slate-100">
              <Globe className="w-3.5 h-3.5 text-slate-400" />
              {t(language, "netBattery")}
            </div>

            <div className="divide-y divide-slate-800 rounded-lg bg-slate-950 border border-slate-800 px-3 text-xs">
              <div className="py-2 flex justify-between gap-2">
                <span className="text-slate-400">Wi-Fi</span>
                <span className="font-medium text-slate-200 truncate">
                  {netDiag?.wifiConnected
                    ? `${netDiag.ssid}${netDiag.signalPercent != null ? ` (${netDiag.signalPercent}%)` : ""}`
                    : "Ethernet / Offline"}
                </span>
              </div>
              <div className="py-2 flex justify-between gap-2">
                <span className="text-slate-400">Link / Gateway</span>
                <span className="font-mono text-slate-200 truncate">
                  {netDiag?.rxMbps ? `${netDiag.rxMbps} • ` : ""}
                  {netDiag?.gateway || "-"}
                </span>
              </div>
              <div className="py-2 flex justify-between gap-2">
                <span className="text-slate-400">Ping 1.1.1.1 / 8.8.8.8</span>
                <span className="font-mono text-emerald-400">
                  {netDiag?.pingCloudflareMs != null ? `${netDiag.pingCloudflareMs}ms` : "-"} /{" "}
                  {netDiag?.pingGoogleMs != null ? `${netDiag.pingGoogleMs}ms` : "-"}
                </span>
              </div>
              <div className="py-2 flex justify-between gap-2">
                <span className="text-slate-400">
                  {en ? "Battery / Startup" : "Baterai / Startup"}
                </span>
                <span className="font-mono text-slate-200">
                  {batteryHealth?.hasBattery
                    ? `${batteryHealth.cycleCount != null ? `${batteryHealth.cycleCount} cyc` : "Active"}`
                    : "AC"}
                  {startupCount != null ? ` • ${startupCount} startup` : ""}
                </span>
              </div>
            </div>
          </div>

          <button
            onClick={() => onNavigate("tools")}
            className="pt-2.5 border-t border-slate-800 flex items-center justify-between text-[11px] font-medium text-slate-400 hover:text-slate-100 cursor-pointer"
          >
            <span>
              {en
                ? "Open Privacy Tweaker & Hardware Specs"
                : "Lihat Privacy Tweaker & Spek Hardware"}
            </span>
            <ArrowRight className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>
      )}

      {/* ROW 4: Persistent 24-Hour Telemetry History Chart */}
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
