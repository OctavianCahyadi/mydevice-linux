import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  Search,
  RefreshCw,
  XCircle,
  FolderOpen,
  ArrowUpDown,
  ChevronDown,
  ChevronRight,
  Layers,
  List,
  Power,
  Radio,
  Activity,
  ShieldBan,
} from "lucide-react";
import { api } from "../api";
import type { AppBandwidthEntry, AppLanguage, NetworkConnection, ProcessEntry } from "../types";
import { formatBytes, formatSpeed } from "../utils/format";

interface ProcessesPageProps {
  isVisible?: boolean;
  language?: AppLanguage;
  onToast: (type: "success" | "error" | "info", text: string) => void;
}

type SortField = "memoryBytes" | "cpuUsage" | "name" | "pid";
type ViewMode = "grouped" | "pid" | "ports" | "bandwidth";

const parsePort = (p: string | number): number => {
  const n = Number(p);
  return Number.isFinite(n) ? n : 0;
};

const DEV_PORTS = new Set([
  80, 443, 1420, 3000, 3001, 3002, 3306, 4000, 4200, 5000, 5173, 5174, 5432, 5500, 6379, 8000,
  8001, 8080, 8081, 8888, 9000, 27017,
]);

const PROTECTED_PROCS = new Set([
  "system",
  "system idle",
  "registry",
  "smss.exe",
  "csrss.exe",
  "wininit.exe",
  "services.exe",
  "lsass.exe",
  "svchost.exe",
]);

interface ProcessGroup {
  key: string;
  name: string;
  exePath: string;
  totalCpu: number;
  totalMemory: number;
  totalDiskRead: number;
  totalDiskWrite: number;
  items: ProcessEntry[];
}

export const ProcessesPage: React.FC<ProcessesPageProps> = ({
  isVisible = true,
  language = "id",
  onToast,
}) => {
  const en = language === "en";
  const [processes, setProcesses] = useState<ProcessEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [search, setSearch] = useState("");
  const [sortBy, setSortBy] = useState<SortField>("memoryBytes");
  const [sortDesc, setSortDesc] = useState(true);
  const [autoRefresh, setAutoRefresh] = useState(true);
  const [viewMode, setViewMode] = useState<ViewMode>("grouped");
  const [expandedGroups, setExpandedGroups] = useState<Record<string, boolean>>({});
  const [ports, setPorts] = useState<NetworkConnection[]>([]);
  const [loadingPorts, setLoadingPorts] = useState(false);
  const [devPortsOnly, setDevPortsOnly] = useState(false);
  const [confirmPort, setConfirmPort] = useState<NetworkConnection | null>(null);
  const [bandwidthList, setBandwidthList] = useState<AppBandwidthEntry[]>([]);
  const [loadingBw, setLoadingBw] = useState(false);
  const [blockingApp, setBlockingApp] = useState<string | null>(null);

  const [confirmPid, setConfirmPid] = useState<ProcessEntry | null>(null);
  const [confirmAppGroup, setConfirmAppGroup] = useState<ProcessGroup | null>(null);
  const [killing, setKilling] = useState(false);

  const mountedRef = useRef(true);
  const procInFlightRef = useRef(false);
  const portsInFlightRef = useRef(false);
  const bwInFlightRef = useRef(false);
  const timersRef = useRef<number[]>([]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      for (const id of timersRef.current) clearTimeout(id);
      timersRef.current = [];
    };
  }, []);

  // Close active confirmation modal on Escape
  useEffect(() => {
    if (!confirmPort && !confirmAppGroup && !confirmPid) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !killing) {
        setConfirmPort(null);
        setConfirmAppGroup(null);
        setConfirmPid(null);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [confirmPort, confirmAppGroup, confirmPid, killing]);

  const scheduleDelayed = (fn: () => void, ms: number) => {
    const id = window.setTimeout(() => {
      timersRef.current = timersRef.current.filter((t) => t !== id);
      if (mountedRef.current) fn();
    }, ms);
    timersRef.current.push(id);
  };

  const isProtectedProc = (name: string, pid?: number) =>
    (pid !== undefined && pid <= 4) || PROTECTED_PROCS.has(name.toLowerCase());

  const groupedMode = viewMode === "grouped";

  const loadProcesses = async () => {
    if (procInFlightRef.current) return;
    procInFlightRef.current = true;
    try {
      const data = await api.getProcesses();
      if (mountedRef.current) setProcesses(data);
    } catch (e) {
      if (mountedRef.current) onToast("error", String(e));
    } finally {
      procInFlightRef.current = false;
      if (mountedRef.current) setLoading(false);
    }
  };

  const loadPorts = async () => {
    if (portsInFlightRef.current) return;
    portsInFlightRef.current = true;
    setLoadingPorts(true);
    try {
      const conns = await api.getNetworkConnections();
      const listening = conns.filter(
        (c) =>
          (c.state === "LISTENING" || c.state === "LISTEN/OPEN") &&
          parsePort(c.localPort) > 0
      );
      const dedup = new Map<string, NetworkConnection>();
      for (const c of listening) {
        const key = `${c.protocol}:${c.localPort}:${c.pid}`;
        if (!dedup.has(key)) dedup.set(key, c);
      }
      if (mountedRef.current) setPorts(Array.from(dedup.values()));
    } catch (e) {
      if (mountedRef.current) onToast("error", String(e));
    } finally {
      portsInFlightRef.current = false;
      if (mountedRef.current) setLoadingPorts(false);
    }
  };

  const loadBandwidth = async () => {
    if (bwInFlightRef.current) return;
    bwInFlightRef.current = true;
    setLoadingBw(true);
    try {
      const list = await api.getAppBandwidth();
      if (mountedRef.current) setBandwidthList(list);
    } catch (e) {
      if (mountedRef.current) onToast("error", String(e));
    } finally {
      bwInFlightRef.current = false;
      if (mountedRef.current) setLoadingBw(false);
    }
  };

  useEffect(() => {
    if (!isVisible) return;
    if (viewMode === "ports") {
      loadPorts();
      if (!autoRefresh) return;
      const timer = setInterval(loadPorts, 4000);
      return () => clearInterval(timer);
    }
    if (viewMode === "bandwidth") {
      loadBandwidth();
      if (!autoRefresh) return;
      const timer = setInterval(loadBandwidth, 2500);
      return () => clearInterval(timer);
    }
    loadProcesses();
    if (!autoRefresh) return;
    const timer = setInterval(loadProcesses, 3000);
    return () => clearInterval(timer);
  }, [autoRefresh, isVisible, viewMode]);

  const filteredBandwidth = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return bandwidthList;
    return bandwidthList.filter(
      (b) =>
        b.name.toLowerCase().includes(q) ||
        b.exePath.toLowerCase().includes(q) ||
        b.remoteHosts.some((h) => h.toLowerCase().includes(q))
    );
  }, [bandwidthList, search]);

  const handleBlockFirewall = async (entry: AppBandwidthEntry) => {
    if (!entry.exePath) {
      onToast(
        "error",
        en
          ? "Executable path unavailable for this process (may require Admin)."
          : "Path file aplikasi tidak terbaca (mungkin perlu hak Administrator)."
      );
      return;
    }
    setBlockingApp(entry.name);
    try {
      const msg = await api.blockAppFirewall(entry.exePath);
      onToast("success", msg);
    } catch (e) {
      onToast("error", String(e));
    } finally {
      setBlockingApp(null);
    }
  };

  const filteredPorts = useMemo(() => {
    const q = search.trim().toLowerCase().replace(/^:/, "");
    const list = ports.filter((p) => {
      const pNum = parsePort(p.localPort);
      if (devPortsOnly && !DEV_PORTS.has(pNum)) return false;
      if (!q) return true;
      return (
        String(p.localPort).includes(q) ||
        p.processName.toLowerCase().includes(q) ||
        String(p.pid).includes(q) ||
        p.localAddress.toLowerCase().includes(q) ||
        p.protocol.toLowerCase().includes(q)
      );
    });
    return [...list].sort((a, b) => {
      const aPort = parsePort(a.localPort);
      const bPort = parsePort(b.localPort);
      const aDev = DEV_PORTS.has(aPort) ? 0 : 1;
      const bDev = DEV_PORTS.has(bPort) ? 0 : 1;
      if (aDev !== bDev) return aDev - bDev;
      return aPort - bPort;
    });
  }, [ports, search, devPortsOnly]);

  const handleKillPort = async (conn: NetworkConnection) => {
    if (killing) return;
    setKilling(true);
    try {
      const msg = await api.killProcess(conn.pid, true);
      onToast("success", en ? `Freed port :${conn.localPort} (${conn.processName})` : `Port :${conn.localPort} dibebaskan (${msg})`);
      setConfirmPort(null);
      scheduleDelayed(loadPorts, 350);
    } catch (e) {
      onToast("error", String(e));
    } finally {
      setKilling(false);
    }
  };

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    const list = q
      ? processes.filter(
          (p) =>
            p.name.toLowerCase().includes(q) ||
            String(p.pid).includes(q) ||
            p.exePath.toLowerCase().includes(q)
        )
      : processes;

    return [...list].sort((a, b) => {
      let cmp = 0;
      if (sortBy === "name") cmp = a.name.localeCompare(b.name);
      else cmp = (a[sortBy] as number) - (b[sortBy] as number);
      return sortDesc ? -cmp : cmp;
    });
  }, [processes, search, sortBy, sortDesc]);

  const groups = useMemo<ProcessGroup[]>(() => {
    const map = new Map<string, ProcessGroup>();
    for (const proc of filtered) {
      const key = proc.name.toLowerCase();
      const existing = map.get(key);
      if (existing) {
        existing.totalCpu += proc.cpuUsage;
        existing.totalMemory += proc.memoryBytes;
        existing.totalDiskRead += proc.diskReadBytes;
        existing.totalDiskWrite += proc.diskWrittenBytes;
        if (!existing.exePath && proc.exePath) existing.exePath = proc.exePath;
        existing.items.push(proc);
      } else {
        map.set(key, {
          key,
          name: proc.name,
          exePath: proc.exePath,
          totalCpu: proc.cpuUsage,
          totalMemory: proc.memoryBytes,
          totalDiskRead: proc.diskReadBytes,
          totalDiskWrite: proc.diskWrittenBytes,
          items: [proc],
        });
      }
    }
    const arr = Array.from(map.values());
    arr.sort((a, b) => {
      let cmp = 0;
      if (sortBy === "name") cmp = a.name.localeCompare(b.name);
      else if (sortBy === "cpuUsage") cmp = a.totalCpu - b.totalCpu;
      else if (sortBy === "pid") cmp = a.items.length - b.items.length;
      else cmp = a.totalMemory - b.totalMemory;
      return sortDesc ? -cmp : cmp;
    });
    return arr;
  }, [filtered, sortBy, sortDesc]);

  const toggleSort = (field: SortField) => {
    if (sortBy === field) {
      setSortDesc(!sortDesc);
    } else {
      setSortBy(field);
      setSortDesc(field !== "name");
    }
  };

  const handleKillSingle = async (proc: ProcessEntry, killTree = false) => {
    if (killing) return;
    setKilling(true);
    try {
      const msg = await api.killProcess(proc.pid, killTree);
      onToast("success", msg);
      setConfirmPid(null);
      scheduleDelayed(loadProcesses, 300);
    } catch (e) {
      onToast("error", String(e));
    } finally {
      setKilling(false);
    }
  };

  const handleKillWholeApp = async (name: string) => {
    if (killing) return;
    setKilling(true);
    try {
      const msg = await api.killAppByName(name);
      onToast("success", msg);
      setConfirmAppGroup(null);
      setConfirmPid(null);
      scheduleDelayed(loadProcesses, 400);
    } catch (e) {
      onToast("error", String(e));
    } finally {
      setKilling(false);
    }
  };

  const matchingSiblingCount = (name: string) =>
    processes.filter((p) => p.name.toLowerCase() === name.toLowerCase()).length;

  return (
    <div className="space-y-4 h-full flex flex-col">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-xl font-bold text-slate-50 tracking-tight">
            {viewMode === "ports"
              ? en
                ? "Listening Ports & Dev Port Killer"
                : "Port Aktif & Dev Port Killer"
              : viewMode === "bandwidth"
              ? en
                ? "Per-App Network & Socket Activity"
                : "Monitor Bandwidth & Koneksi per Aplikasi"
              : "Process Manager"}
          </h2>
          <p className="text-xs text-slate-400 mt-0.5">
            {viewMode === "ports"
              ? en
                ? `${filteredPorts.length} active listening ports · Find stuck dev servers (3000, 5173, 8080) and free them in 1 click`
                : `${filteredPorts.length} port aktif · Temukan server lokal yang nyangkut (3000, 5173, 8080) dan hentikan dalam 1 klik`
              : viewMode === "bandwidth"
              ? en
                ? `${filteredBandwidth.length} network-active apps · Spot high traffic apps and block them in Windows Firewall in 1 click`
                : `${filteredBandwidth.length} aplikasi aktif di jaringan · Pantau trafik live per aplikasi dan blokir ke Firewall dalam 1 klik`
              : en
              ? `${groups.length} app groups (${processes.length} total processes) · Grouped mode closes multi-process browsers cleanly`
              : `${groups.length} grup aplikasi (${processes.length} total proses) · Mode grup menutup aplikasi multi-proses seperti Brave/Chrome secara tuntas`}
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div className="inline-flex rounded-xl bg-slate-900 border border-slate-800 p-0.5">
            <button
              onClick={() => setViewMode("grouped")}
              className={`flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold cursor-pointer ${
                viewMode === "grouped"
                  ? "bg-cyan-500/20 text-cyan-300"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              <Layers className="w-3.5 h-3.5" /> {en ? "Grouped Apps" : "Grup Aplikasi"}
            </button>
            <button
              onClick={() => setViewMode("pid")}
              className={`flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold cursor-pointer ${
                viewMode === "pid"
                  ? "bg-cyan-500/20 text-cyan-300"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              <List className="w-3.5 h-3.5" /> {en ? "All PIDs" : "Semua PID"}
            </button>
            <button
              onClick={() => setViewMode("ports")}
              className={`flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold cursor-pointer ${
                viewMode === "ports"
                  ? "bg-cyan-500/20 text-cyan-300"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              <Radio className="w-3.5 h-3.5" /> {en ? "Ports (Dev)" : "Port (Dev)"}
            </button>
            <button
              onClick={() => setViewMode("bandwidth")}
              className={`flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold cursor-pointer ${
                viewMode === "bandwidth"
                  ? "bg-cyan-500/20 text-cyan-300"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              <Activity className="w-3.5 h-3.5" /> Bandwidth
            </button>
          </div>

          {viewMode === "ports" && (
            <label className="flex items-center gap-2 text-xs text-slate-300 bg-slate-900 border border-slate-800 px-3 py-2 rounded-xl cursor-pointer select-none">
              <input
                type="checkbox"
                checked={devPortsOnly}
                onChange={(e) => setDevPortsOnly(e.target.checked)}
                className="accent-cyan-500"
              />
              {en ? "Dev Ports Only" : "Khusus Port Dev"}
            </label>
          )}

          <label className="flex items-center gap-2 text-xs text-slate-300 bg-slate-900 border border-slate-800 px-3 py-2 rounded-xl cursor-pointer select-none">
            <input
              type="checkbox"
              checked={autoRefresh}
              onChange={(e) => setAutoRefresh(e.target.checked)}
              className="accent-cyan-500"
            />
            {viewMode === "ports" ? "Auto (4s)" : viewMode === "bandwidth" ? "Auto (2.5s)" : "Auto (3s)"}
          </label>
          <button
            onClick={
              viewMode === "ports"
                ? loadPorts
                : viewMode === "bandwidth"
                ? loadBandwidth
                : loadProcesses
            }
            className="flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-slate-900 hover:bg-slate-800 border border-slate-700 text-xs font-medium text-slate-200 transition cursor-pointer"
          >
            <RefreshCw className="w-3.5 h-3.5" />
            Refresh
          </button>
        </div>
      </div>

      {/* Search */}
      <div className="relative">
        <Search className="w-4 h-4 text-slate-500 absolute left-3.5 top-1/2 -translate-y-1/2" />
        <input
          type="text"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          placeholder={
            viewMode === "ports"
              ? en
                ? "Search port (e.g. 3000, 5173, 8080), process name (node, python), or PID..."
                : "Cari nomor port (misal 3000, 5173, 8080), nama proses (node, python), atau PID..."
              : en
              ? "Search app name (e.g. brave, chrome, code), PID, or executable path..."
              : "Cari nama aplikasi (misal brave, chrome, code), PID, atau path..."
          }
          className="w-full pl-10 pr-4 py-2.5 rounded-xl bg-slate-900 border border-slate-800 text-sm text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-cyan-500/60"
        />
      </div>

      {/* Table */}
      <div className="flex-1 min-h-0 rounded-2xl bg-slate-900/75 border border-slate-800/80 overflow-hidden flex flex-col">
        <div className="overflow-auto flex-1">
          {viewMode === "bandwidth" ? (
            <table className="w-full text-left border-collapse text-xs">
              <thead className="sticky top-0 bg-slate-950/95 backdrop-blur border-b border-slate-800 text-slate-400 uppercase tracking-wider text-[11px]">
                <tr>
                  <th className="py-3 px-4">{en ? "Application" : "Aplikasi"}</th>
                  <th className="py-3 px-3 text-right">{en ? "Live Rate" : "Trafik Live"}</th>
                  <th className="py-3 px-3 text-right">{en ? "Session Total" : "Total Sesi"}</th>
                  <th className="py-3 px-3 text-center">{en ? "Sockets" : "Koneksi"}</th>
                  <th className="py-3 px-3">{en ? "Remote Endpoints" : "Alamat Tujuan"}</th>
                  <th className="py-3 px-4 text-right">{en ? "Firewall" : "Aksi Firewall"}</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-slate-800/60">
                {loadingBw && bandwidthList.length === 0 ? (
                  <tr>
                    <td colSpan={6} className="py-10 text-center text-slate-500">
                      {en ? "Measuring per-app network activity..." : "Mengukur aktivitas jaringan per aplikasi..."}
                    </td>
                  </tr>
                ) : filteredBandwidth.length === 0 ? (
                  <tr>
                    <td colSpan={6} className="py-10 text-center text-slate-500">
                      {en ? "No active network applications found." : "Tidak ada aplikasi jaringan aktif."}
                    </td>
                  </tr>
                ) : (
                  filteredBandwidth.map((entry) => {
                    const isProtected = PROTECTED_PROCS.has(entry.name.toLowerCase());
                    return (
                      <tr key={entry.name} className="hover:bg-slate-800/40 transition">
                        <td className="py-2.5 px-4">
                          <div className="font-semibold text-slate-100">{entry.name}</div>
                          <div className="text-[10px] font-mono text-slate-500 truncate max-w-[260px]" title={entry.exePath}>
                            {entry.exePath || `${entry.pids.length} PID`}
                          </div>
                        </td>
                        <td className="py-2.5 px-3 text-right font-mono font-bold tabular-nums">
                          <span className={entry.bytesPerSec > 102400 ? "text-amber-400" : entry.bytesPerSec > 0 ? "text-emerald-400" : "text-slate-500"}>
                            {formatSpeed(entry.bytesPerSec)}
                          </span>
                        </td>
                        <td className="py-2.5 px-3 text-right font-mono text-slate-300 tabular-nums">
                          {formatBytes(entry.totalBytes)}
                        </td>
                        <td className="py-2.5 px-3 text-center font-mono text-cyan-300">
                          {entry.activeConnections}
                        </td>
                        <td className="py-2.5 px-3 font-mono text-[11px] text-slate-400 truncate max-w-[220px]" title={entry.remoteHosts.join(", ")}>
                          {entry.remoteHosts.length > 0 ? entry.remoteHosts.join(", ") : "Local / UDP"}
                        </td>
                        <td className="py-2.5 px-4 text-right">
                          <button
                            disabled={isProtected || !entry.exePath || blockingApp === entry.name}
                            onClick={() => handleBlockFirewall(entry)}
                            title={
                              isProtected
                                ? en
                                  ? "Protected Windows system process"
                                  : "Proses sistem Windows dilindungi"
                                : en
                                ? "Block outbound internet via Windows Firewall (requires Admin)"
                                : "Blokir akses internet aplikasi di Windows Firewall (butuh Admin)"
                            }
                            className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-[11px] font-semibold transition ${
                              isProtected || !entry.exePath
                                ? "bg-slate-800/60 text-slate-600 cursor-not-allowed"
                                : "bg-rose-500/15 hover:bg-rose-600 text-rose-400 hover:text-white border border-rose-500/30 cursor-pointer"
                            }`}
                          >
                            <ShieldBan className="w-3.5 h-3.5" />
                            {blockingApp === entry.name
                              ? "..."
                              : en
                              ? "Block Internet"
                              : "Blokir Internet"}
                          </button>
                        </td>
                      </tr>
                    );
                  })
                )}
              </tbody>
            </table>
          ) : viewMode === "ports" ? (
            <table className="w-full text-left border-collapse text-xs">
              <thead className="sticky top-0 bg-slate-950/95 backdrop-blur border-b border-slate-800 text-slate-400 uppercase tracking-wider text-[11px]">
                <tr>
                  <th className="py-3 px-4">Port</th>
                  <th className="py-3 px-3">{en ? "Protocol" : "Protokol"}</th>
                  <th className="py-3 px-3">{en ? "Process" : "Proses"}</th>
                  <th className="py-3 px-3">PID</th>
                  <th className="py-3 px-3">{en ? "Bind Address" : "Alamat Lokal"}</th>
                  <th className="py-3 px-4 text-right">{en ? "Action" : "Aksi"}</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-slate-800/60">
                {loadingPorts && ports.length === 0 ? (
                  <tr>
                    <td colSpan={6} className="py-10 text-center text-slate-500">
                      {en ? "Scanning active ports..." : "Memindai port aktif..."}
                    </td>
                  </tr>
                ) : filteredPorts.length === 0 ? (
                  <tr>
                    <td colSpan={6} className="py-10 text-center text-slate-500">
                      {en ? "No matching listening ports found." : "Tidak ada port aktif yang cocok."}
                    </td>
                  </tr>
                ) : (
                  filteredPorts.map((conn) => {
                    const isDev = DEV_PORTS.has(parsePort(conn.localPort));
                    const isProtected =
                      conn.pid <= 4 || PROTECTED_PROCS.has(conn.processName.toLowerCase());
                    return (
                      <tr
                        key={`${conn.protocol}-${conn.localPort}-${conn.pid}`}
                        className="hover:bg-slate-800/40 transition"
                      >
                        <td className="py-2.5 px-4 font-mono font-bold text-slate-100">
                          :{conn.localPort}
                          {isDev && (
                            <span className="ml-2 px-1.5 py-0.5 rounded bg-cyan-500/15 border border-cyan-500/30 text-[10px] font-sans font-semibold text-cyan-400">
                              DEV
                            </span>
                          )}
                        </td>
                        <td className="py-2.5 px-3 font-mono text-slate-400">{conn.protocol}</td>
                        <td className="py-2.5 px-3 font-semibold text-slate-200">
                          {conn.processName}
                        </td>
                        <td className="py-2.5 px-3 font-mono text-slate-400">{conn.pid}</td>
                        <td className="py-2.5 px-3 font-mono text-slate-400">
                          {conn.localAddress}:{conn.localPort}
                        </td>
                        <td className="py-2.5 px-4 text-right">
                          <button
                            disabled={isProtected}
                            onClick={() => setConfirmPort(conn)}
                            title={
                              isProtected
                                ? en
                                  ? "Protected Windows system process"
                                  : "Proses sistem Windows yang dilindungi"
                                : en
                                ? `Kill PID ${conn.pid} to free port :${conn.localPort}`
                                : `Hentikan PID ${conn.pid} untuk membebaskan port :${conn.localPort}`
                            }
                            className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-[11px] font-semibold transition ${
                              isProtected
                                ? "bg-slate-800/60 text-slate-600 cursor-not-allowed"
                                : "bg-rose-500/15 hover:bg-rose-600 text-rose-400 hover:text-white border border-rose-500/30 cursor-pointer"
                            }`}
                          >
                            <XCircle className="w-3.5 h-3.5" />
                            {en ? "Kill Port" : "Bebaskan Port"}
                          </button>
                        </td>
                      </tr>
                    );
                  })
                )}
              </tbody>
            </table>
          ) : (
          <table className="w-full text-left border-collapse text-xs">
            <thead className="sticky top-0 bg-slate-950/95 backdrop-blur border-b border-slate-800 text-slate-400 uppercase tracking-wider text-[11px]">
              <tr>
                <th className="py-3 px-4">
                  <button
                    onClick={() => toggleSort("name")}
                    className="flex items-center gap-1 hover:text-slate-100 cursor-pointer"
                  >
                    {groupedMode
                      ? en
                        ? "Application"
                        : "Aplikasi"
                      : en
                      ? "Process Name"
                      : "Nama Proses"}{" "}
                    <ArrowUpDown className="w-3 h-3" />
                  </button>
                </th>
                <th className="py-3 px-3">
                  <button
                    onClick={() => toggleSort("pid")}
                    className="flex items-center gap-1 hover:text-slate-100 cursor-pointer"
                  >
                    {groupedMode ? (en ? "Count" : "Jumlah") : "PID"}{" "}
                    <ArrowUpDown className="w-3 h-3" />
                  </button>
                </th>
                <th className="py-3 px-3 text-right">
                  <button
                    onClick={() => toggleSort("cpuUsage")}
                    className="inline-flex items-center gap-1 hover:text-slate-100 cursor-pointer"
                  >
                    CPU % <ArrowUpDown className="w-3 h-3" />
                  </button>
                </th>
                <th className="py-3 px-3 text-right">
                  <button
                    onClick={() => toggleSort("memoryBytes")}
                    className="inline-flex items-center gap-1 hover:text-slate-100 cursor-pointer"
                  >
                    RAM <ArrowUpDown className="w-3 h-3" />
                  </button>
                </th>
                <th className="py-3 px-3 text-right">Total Disk R/W</th>
                <th className="py-3 px-4 text-right">{en ? "Action" : "Aksi"}</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-slate-800/60">
              {loading ? (
                <tr>
                  <td colSpan={6} className="py-10 text-center text-slate-500">
                    {en ? "Loading process list..." : "Memuat daftar proses..."}
                  </td>
                </tr>
              ) : groupedMode ? (
                groups.map((grp) => {
                  const isMulti = grp.items.length > 1;
                  const expanded = !!expandedGroups[grp.key];
                  return (
                    <React.Fragment key={grp.key}>
                      <tr className="hover:bg-slate-800/45 transition-colors">
                        <td className="py-2.5 px-4 max-w-[300px]">
                          <div className="flex items-center gap-2">
                            {isMulti ? (
                              <button
                                onClick={() =>
                                  setExpandedGroups((prev) => ({
                                    ...prev,
                                    [grp.key]: !prev[grp.key],
                                  }))
                                }
                                className="p-0.5 rounded hover:bg-slate-700 text-slate-400 cursor-pointer shrink-0"
                              >
                                {expanded ? (
                                  <ChevronDown className="w-3.5 h-3.5" />
                                ) : (
                                  <ChevronRight className="w-3.5 h-3.5" />
                                )}
                              </button>
                            ) : (
                              <span className="w-4.5 shrink-0" />
                            )}
                            <div className="min-w-0">
                              <div className="font-semibold text-slate-100 truncate">
                                {grp.name}
                              </div>
                              {grp.exePath && (
                                <div
                                  className="text-[10px] text-slate-500 truncate"
                                  title={grp.exePath}
                                >
                                  {grp.exePath}
                                </div>
                              )}
                            </div>
                          </div>
                        </td>
                        <td className="py-2.5 px-3">
                          {isMulti ? (
                            <span className="px-2 py-0.5 rounded-full bg-cyan-500/15 text-cyan-300 font-semibold text-[10px]">
                              {grp.items.length} {en ? "processes" : "proses"}
                            </span>
                          ) : (
                            <span className="font-mono text-slate-400">
                              PID {grp.items[0].pid}
                            </span>
                          )}
                        </td>
                        <td className="py-2.5 px-3 text-right font-mono">
                          <span
                            className={
                              grp.totalCpu > 25
                                ? "text-rose-400 font-semibold"
                                : grp.totalCpu > 5
                                ? "text-amber-300"
                                : "text-slate-300"
                            }
                          >
                            {Math.min(100, grp.totalCpu).toFixed(1)}%
                          </span>
                        </td>
                        <td className="py-2.5 px-3 text-right font-mono font-semibold text-slate-100">
                          {formatBytes(grp.totalMemory)}
                        </td>
                        <td className="py-2.5 px-3 text-right font-mono text-[11px] text-slate-400">
                          {formatBytes(grp.totalDiskRead)} / {formatBytes(grp.totalDiskWrite)}
                        </td>
                        <td className="py-2.5 px-4 text-right">
                          <div className="inline-flex items-center gap-1.5">
                            {grp.exePath && (
                              <button
                                onClick={() =>
                                  api
                                    .openInExplorer(grp.exePath)
                                    .catch((e) => onToast("error", String(e)))
                                }
                                title={en ? "Open file location" : "Buka lokasi file"}
                                className="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-300 transition cursor-pointer"
                              >
                                <FolderOpen className="w-3.5 h-3.5" />
                              </button>
                            )}
                            {(() => {
                              const grpProtected = isProtectedProc(
                                grp.name,
                                !isMulti ? grp.items[0]?.pid : undefined
                              );
                              return (
                                <button
                                  disabled={grpProtected}
                                  onClick={() =>
                                    isMulti
                                      ? setConfirmAppGroup(grp)
                                      : setConfirmPid(grp.items[0])
                                  }
                                  title={
                                    grpProtected
                                      ? en
                                        ? "Protected Windows system process"
                                        : "Proses sistem Windows dilindungi"
                                      : isMulti
                                      ? en
                                        ? `Close all ${matchingSiblingCount(grp.name)} processes of ${grp.name}`
                                        : `Tutup semua ${matchingSiblingCount(grp.name)} proses ${grp.name}`
                                      : en
                                      ? `Terminate ${grp.name} (PID ${grp.items[0]?.pid})`
                                      : `Hentikan ${grp.name} (PID ${grp.items[0]?.pid})`
                                  }
                                  className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-rose-500/15 hover:bg-rose-500/30 disabled:opacity-35 disabled:cursor-not-allowed text-rose-300 border border-rose-500/30 text-[11px] font-semibold transition cursor-pointer"
                                >
                                  <Power className="w-3 h-3" />
                                  {isMulti ? (en ? "Close App" : "Tutup App") : "Kill"}
                                </button>
                              );
                            })()}
                          </div>
                        </td>
                      </tr>

                      {/* Expanded Individual PIDs inside group */}
                      {expanded &&
                        grp.items.map((proc) => (
                          <tr
                            key={proc.pid}
                            className="bg-slate-950/55 hover:bg-slate-800/30 text-[11px]"
                          >
                            <td className="py-1.5 pl-12 pr-4 text-slate-400 font-mono">
                              └ {proc.name}
                            </td>
                            <td className="py-1.5 px-3 font-mono text-slate-500">
                              PID {proc.pid}
                            </td>
                            <td className="py-1.5 px-3 text-right font-mono text-slate-400">
                              {proc.cpuUsage.toFixed(1)}%
                            </td>
                            <td className="py-1.5 px-3 text-right font-mono text-slate-300">
                              {formatBytes(proc.memoryBytes)}
                            </td>
                            <td className="py-1.5 px-3 text-right font-mono text-slate-500">
                              {formatBytes(proc.diskReadBytes)} /{" "}
                              {formatBytes(proc.diskWrittenBytes)}
                            </td>
                            <td className="py-1.5 px-4 text-right">
                              <button
                                disabled={isProtectedProc(proc.name, proc.pid)}
                                onClick={() => setConfirmPid(proc)}
                                title={
                                  isProtectedProc(proc.name, proc.pid)
                                    ? en
                                      ? "Protected Windows system process"
                                      : "Proses sistem Windows dilindungi"
                                    : en
                                    ? "Terminate this PID only"
                                    : "Hentikan PID ini saja"
                                }
                                className="p-1 rounded bg-rose-500/10 hover:bg-rose-500/25 disabled:opacity-35 disabled:cursor-not-allowed text-rose-400 cursor-pointer"
                              >
                                <XCircle className="w-3.5 h-3.5" />
                              </button>
                            </td>
                          </tr>
                        ))}
                    </React.Fragment>
                  );
                })
              ) : (
                filtered.slice(0, 220).map((proc) => (
                  <tr key={proc.pid} className="hover:bg-slate-800/40 transition-colors">
                    <td className="py-2.5 px-4 max-w-[280px]">
                      <div className="font-semibold text-slate-100 truncate">{proc.name}</div>
                      {proc.exePath && (
                        <div className="text-[10px] text-slate-500 truncate" title={proc.exePath}>
                          {proc.exePath}
                        </div>
                      )}
                    </td>
                    <td className="py-2.5 px-3 font-mono text-slate-400">{proc.pid}</td>
                    <td className="py-2.5 px-3 text-right font-mono">
                      <span
                        className={
                          proc.cpuUsage > 25
                            ? "text-rose-400 font-semibold"
                            : proc.cpuUsage > 5
                            ? "text-amber-300"
                            : "text-slate-300"
                        }
                      >
                        {proc.cpuUsage.toFixed(1)}%
                      </span>
                    </td>
                    <td className="py-2.5 px-3 text-right font-mono text-slate-200">
                      {formatBytes(proc.memoryBytes)}
                    </td>
                    <td className="py-2.5 px-3 text-right font-mono text-[11px] text-slate-400">
                      {formatBytes(proc.diskReadBytes)} / {formatBytes(proc.diskWrittenBytes)}
                    </td>
                    <td className="py-2.5 px-4 text-right">
                      <div className="inline-flex items-center gap-1.5">
                        {proc.exePath && (
                          <button
                            onClick={() =>
                              api
                                .openInExplorer(proc.exePath)
                                .catch((e) => onToast("error", String(e)))
                            }
                            title={en ? "Open file location" : "Buka lokasi file"}
                            className="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-300 transition cursor-pointer"
                          >
                            <FolderOpen className="w-3.5 h-3.5" />
                          </button>
                        )}
                        <button
                          disabled={isProtectedProc(proc.name, proc.pid)}
                          onClick={() => setConfirmPid(proc)}
                          title={
                            isProtectedProc(proc.name, proc.pid)
                              ? en
                                ? "Protected Windows system process"
                                : "Proses sistem Windows dilindungi"
                              : en
                              ? "Terminate process"
                              : "Hentikan proses"
                          }
                          className="p-1.5 rounded-lg bg-rose-500/10 hover:bg-rose-500/25 disabled:opacity-35 disabled:cursor-not-allowed text-rose-400 border border-rose-500/20 transition cursor-pointer"
                        >
                          <XCircle className="w-3.5 h-3.5" />
                        </button>
                      </div>
                    </td>
                  </tr>
                ))
              )}
            </tbody>
          </table>
          )}
        </div>
      </div>

      {/* Confirm Kill Port Modal */}
      {confirmPort && (
        <div
          onClick={() => !killing && setConfirmPort(null)}
          className="fixed inset-0 z-50 bg-black/55 backdrop-blur-xs flex items-center justify-center p-4"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md rounded-2xl bg-slate-900 border border-slate-700 p-5 shadow-2xl"
          >
            <h3 className="text-base font-bold text-slate-50">
              {en
                ? `Free Port :${confirmPort.localPort}?`
                : `Bebaskan Port :${confirmPort.localPort}?`}
            </h3>
            <p className="text-xs text-slate-400 mt-2 leading-relaxed">
              {en ? (
                <>
                  Process <strong className="text-slate-100">{confirmPort.processName}</strong> (PID{" "}
                  <strong className="text-cyan-300">{confirmPort.pid}</strong>) is currently
                  listening on{" "}
                  <strong className="text-slate-100">
                    {confirmPort.protocol} :{confirmPort.localPort}
                  </strong>
                  . Stopping this process will immediately free the port.
                </>
              ) : (
                <>
                  Proses <strong className="text-slate-100">{confirmPort.processName}</strong> (PID{" "}
                  <strong className="text-cyan-300">{confirmPort.pid}</strong>) sedang menggunakan{" "}
                  <strong className="text-slate-100">
                    {confirmPort.protocol} :{confirmPort.localPort}
                  </strong>
                  . Menghentikan proses ini akan langsung membebaskan port tersebut.
                </>
              )}
            </p>
            <div className="mt-5 flex justify-end gap-2">
              <button
                disabled={killing}
                onClick={() => setConfirmPort(null)}
                className="px-4 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 disabled:opacity-50 text-xs font-medium text-slate-200 cursor-pointer"
              >
                {en ? "Cancel" : "Batal"}
              </button>
              <button
                disabled={killing}
                onClick={() => handleKillPort(confirmPort)}
                className="px-4 py-2 rounded-xl bg-rose-600 hover:bg-rose-500 disabled:opacity-50 text-xs font-semibold text-white cursor-pointer"
              >
                {en ? `Kill PID ${confirmPort.pid}` : `Hentikan PID ${confirmPort.pid}`}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Confirm Close Whole App Group Modal */}
      {confirmAppGroup && (
        <div
          onClick={() => !killing && setConfirmAppGroup(null)}
          className="fixed inset-0 z-50 bg-black/55 backdrop-blur-xs flex items-center justify-center p-4"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md rounded-2xl bg-slate-900 border border-slate-700 p-5 shadow-2xl"
          >
            <h3 className="text-base font-bold text-slate-50">
              {en ? `Close All of ${confirmAppGroup.name}?` : `Tutup Total ${confirmAppGroup.name}?`}
            </h3>
            <p className="text-xs text-slate-400 mt-2 leading-relaxed">
              {en ? (
                <>
                  Application <strong className="text-slate-100">{confirmAppGroup.name}</strong> has{" "}
                  <strong className="text-cyan-300">
                    {matchingSiblingCount(confirmAppGroup.name)} active processes
                  </strong>{" "}
                  (total RAM {formatBytes(confirmAppGroup.totalMemory)}). Closing it will terminate
                  all windows and tabs at once.
                </>
              ) : (
                <>
                  Aplikasi <strong className="text-slate-100">{confirmAppGroup.name}</strong> memiliki{" "}
                  <strong className="text-cyan-300">
                    {matchingSiblingCount(confirmAppGroup.name)} proses aktif
                  </strong>{" "}
                  (total RAM {formatBytes(confirmAppGroup.totalMemory)}). Menutup aplikasi ini akan
                  menghentikan seluruh jendela dan tab-nya sekaligus.
                </>
              )}
            </p>
            <div className="mt-5 flex justify-end gap-2">
              <button
                disabled={killing}
                onClick={() => setConfirmAppGroup(null)}
                className="px-4 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 disabled:opacity-50 text-xs font-medium text-slate-200 cursor-pointer"
              >
                {en ? "Cancel" : "Batal"}
              </button>
              <button
                disabled={killing}
                onClick={() => handleKillWholeApp(confirmAppGroup.name)}
                className="px-4 py-2 rounded-xl bg-rose-600 hover:bg-rose-500 disabled:opacity-50 text-xs font-semibold text-white cursor-pointer"
              >
                {en
                  ? `Close All (${matchingSiblingCount(confirmAppGroup.name)} Processes)`
                  : `Tutup Semua (${matchingSiblingCount(confirmAppGroup.name)} Proses)`}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Confirm Single PID Modal (with smart Multi-Process option) */}
      {confirmPid && (
        <div
          onClick={() => !killing && setConfirmPid(null)}
          className="fixed inset-0 z-50 bg-black/55 backdrop-blur-xs flex items-center justify-center p-4"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md rounded-2xl bg-slate-900 border border-slate-700 p-5 shadow-2xl space-y-3"
          >
            <h3 className="text-base font-bold text-slate-50">
              {en
                ? `Terminate ${confirmPid.name} (PID ${confirmPid.pid})?`
                : `Hentikan ${confirmPid.name} (PID ${confirmPid.pid})?`}
            </h3>
            <p className="text-xs text-slate-400 leading-relaxed">
              {matchingSiblingCount(confirmPid.name) > 1 ? (
                en ? (
                  <>
                    This application runs{" "}
                    <strong className="text-amber-300">
                      {matchingSiblingCount(confirmPid.name)} concurrent processes
                    </strong>{" "}
                    (like browsers/Electron). Killing 1 PID usually closes only a single tab or
                    helper without closing the main window.
                  </>
                ) : (
                  <>
                    Aplikasi ini berjalan dengan{" "}
                    <strong className="text-amber-300">
                      {matchingSiblingCount(confirmPid.name)} proses bersamaan
                    </strong>{" "}
                    (seperti browser/Electron). Mematikan 1 PID saja biasanya hanya menutup 1 tab atau
                    helper tanpa menutup jendela utama.
                  </>
                )
              ) : en ? (
                <>Any unsaved data in this process may be lost if force-terminated.</>
              ) : (
                <>Data yang belum disimpan pada proses ini dapat hilang jika dihentikan paksa.</>
              )}
            </p>
            <div className="pt-2 flex flex-wrap justify-end gap-2">
              <button
                disabled={killing}
                onClick={() => setConfirmPid(null)}
                className="px-3.5 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 disabled:opacity-50 text-xs font-medium text-slate-200 cursor-pointer"
              >
                {en ? "Cancel" : "Batal"}
              </button>
              <button
                disabled={killing}
                onClick={() => handleKillSingle(confirmPid, false)}
                className="px-3.5 py-2 rounded-xl bg-amber-600/80 hover:bg-amber-500 disabled:opacity-50 text-xs font-semibold text-white cursor-pointer"
              >
                {en ? `Kill PID ${confirmPid.pid} Only` : `Kill PID ${confirmPid.pid} Saja`}
              </button>
              {matchingSiblingCount(confirmPid.name) > 1 && (
                <button
                  disabled={killing}
                  onClick={() => handleKillWholeApp(confirmPid.name)}
                  className="px-3.5 py-2 rounded-xl bg-rose-600 hover:bg-rose-500 disabled:opacity-50 text-xs font-semibold text-white cursor-pointer"
                >
                  {en ? `Close All ${confirmPid.name}` : `Tutup Semua ${confirmPid.name}`}
                </button>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
