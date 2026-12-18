import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  Search,
  RefreshCw,
  XCircle,
  ArrowUpDown,
  ChevronDown,
  ChevronRight,
  Layers,
  List,
  Power,
  Radio,
  Globe,
  Lock,
  ShieldAlert,
} from "lucide-react";
import { api } from "../api";
import type { AppLanguage, ListeningPort, ProcessEntry, ToastFn } from "../types";
import { formatBytes } from "../utils/format";

interface ProcessesPageProps {
  isVisible?: boolean;
  language: AppLanguage;
  /** False when the server runs as a normal user and can only signal its own processes. */
  isRoot: boolean;
  onToast: ToastFn;
}

type SortField = "memoryBytes" | "cpuUsage" | "name" | "pid";
type ViewMode = "grouped" | "pid" | "ports";

const PROCESS_REFRESH_MS = 3000;
const PORT_REFRESH_MS = 5000;
/** Rows rendered in the flat PID view; the search box narrows the rest. */
const MAX_PID_ROWS = 300;

const KNOWN_PORTS: Record<number, string> = {
  22: "SSH",
  25: "SMTP",
  53: "DNS",
  80: "HTTP",
  443: "HTTPS",
  3306: "MySQL",
  5432: "PostgreSQL",
  6379: "Redis",
  8080: "HTTP",
  8443: "HTTPS",
  9200: "Elasticsearch",
  11211: "Memcached",
  27017: "MongoDB",
};

interface ProcessGroup {
  key: string;
  name: string;
  /** Command line of the oldest process (lowest PID), which is normally the service's master. */
  command: string;
  leadPid: number;
  users: string[];
  totalCpu: number;
  totalMemory: number;
  totalDiskRead: number;
  totalDiskWrite: number;
  allProtected: boolean;
  items: ProcessEntry[];
}

const cpuClass = (cpu: number) =>
  cpu > 25 ? "text-rose-400 font-semibold" : cpu > 5 ? "text-amber-300" : "text-slate-300";

export const ProcessesPage: React.FC<ProcessesPageProps> = ({
  isVisible = true,
  language,
  isRoot,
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
  const [ports, setPorts] = useState<ListeningPort[]>([]);
  const [loadingPorts, setLoadingPorts] = useState(false);
  const [exposedOnly, setExposedOnly] = useState(false);

  const [confirmPort, setConfirmPort] = useState<ListeningPort | null>(null);
  const [confirmPid, setConfirmPid] = useState<ProcessEntry | null>(null);
  const [confirmAppGroup, setConfirmAppGroup] = useState<ProcessGroup | null>(null);
  const [killing, setKilling] = useState(false);

  const mountedRef = useRef(true);
  const procInFlightRef = useRef(false);
  const portsInFlightRef = useRef(false);
  const timersRef = useRef<number[]>([]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      for (const id of timersRef.current) clearTimeout(id);
      timersRef.current = [];
    };
  }, []);

  // Escape closes the open confirmation dialog.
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

  const groupedMode = viewMode === "grouped";

  // `quiet` is used by the background refresh so a short network drop does not spam toasts.
  const loadProcesses = async (quiet = false) => {
    if (procInFlightRef.current) return;
    procInFlightRef.current = true;
    try {
      const data = await api.getProcesses();
      if (mountedRef.current) setProcesses(data);
    } catch (e) {
      if (mountedRef.current && !quiet) onToast("error", String(e));
    } finally {
      procInFlightRef.current = false;
      if (mountedRef.current) setLoading(false);
    }
  };

  const loadPorts = async (quiet = false) => {
    if (portsInFlightRef.current) return;
    portsInFlightRef.current = true;
    setLoadingPorts(true);
    try {
      const data = await api.getListeningPorts();
      if (mountedRef.current) setPorts(data);
    } catch (e) {
      if (mountedRef.current && !quiet) onToast("error", String(e));
    } finally {
      portsInFlightRef.current = false;
      if (mountedRef.current) setLoadingPorts(false);
    }
  };

  useEffect(() => {
    if (!isVisible) return;
    if (viewMode === "ports") {
      loadPorts();
      if (!autoRefresh) return;
      const timer = setInterval(() => loadPorts(true), PORT_REFRESH_MS);
      return () => clearInterval(timer);
    }
    loadProcesses();
    if (!autoRefresh) return;
    const timer = setInterval(() => loadProcesses(true), PROCESS_REFRESH_MS);
    return () => clearInterval(timer);
    // The loaders are left out of the dependency list on purpose: they only use refs and setters.
  }, [autoRefresh, isVisible, viewMode]);

  const filteredPorts = useMemo(() => {
    const q = search.trim().toLowerCase().replace(/^:/, "");
    const list = ports.filter((p) => {
      if (exposedOnly && !p.isExposed) return false;
      if (!q) return true;
      return (
        String(p.localPort).includes(q) ||
        p.processName.toLowerCase().includes(q) ||
        String(p.pid).includes(q) ||
        p.localAddress.toLowerCase().includes(q) ||
        p.protocol.toLowerCase().includes(q) ||
        (KNOWN_PORTS[p.localPort] || "").toLowerCase().includes(q)
      );
    });
    return [...list].sort((a, b) => {
      if (a.isExposed !== b.isExposed) return a.isExposed ? -1 : 1;
      if (a.localPort !== b.localPort) return a.localPort - b.localPort;
      return a.protocol.localeCompare(b.protocol);
    });
  }, [ports, search, exposedOnly]);

  const exposedCount = useMemo(() => ports.filter((p) => p.isExposed).length, [ports]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    const list = q
      ? processes.filter(
          (p) =>
            p.name.toLowerCase().includes(q) ||
            String(p.pid).includes(q) ||
            p.user.toLowerCase().includes(q) ||
            p.command.toLowerCase().includes(q) ||
            p.exePath.toLowerCase().includes(q)
        )
      : processes;

    return [...list].sort((a, b) => {
      let cmp = 0;
      if (sortBy === "name") cmp = a.name.localeCompare(b.name);
      else cmp = a[sortBy] - b[sortBy];
      return sortDesc ? -cmp : cmp;
    });
  }, [processes, search, sortBy, sortDesc]);

  const groups = useMemo<ProcessGroup[]>(() => {
    const map = new Map<string, ProcessGroup>();
    for (const proc of filtered) {
      const existing = map.get(proc.name);
      if (existing) {
        existing.totalCpu += proc.cpuUsage;
        existing.totalMemory += proc.memoryBytes;
        existing.totalDiskRead += proc.diskReadBytes;
        existing.totalDiskWrite += proc.diskWrittenBytes;
        existing.allProtected = existing.allProtected && proc.isProtected;
        if (!existing.users.includes(proc.user)) existing.users.push(proc.user);
        if (proc.pid < existing.leadPid) {
          existing.leadPid = proc.pid;
          existing.command = proc.command || proc.exePath;
        }
        existing.items.push(proc);
      } else {
        map.set(proc.name, {
          key: proc.name,
          name: proc.name,
          command: proc.command || proc.exePath,
          leadPid: proc.pid,
          users: [proc.user],
          totalCpu: proc.cpuUsage,
          totalMemory: proc.memoryBytes,
          totalDiskRead: proc.diskReadBytes,
          totalDiskWrite: proc.diskWrittenBytes,
          allProtected: proc.isProtected,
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

  const siblingCount = (name: string) => processes.filter((p) => p.name === name).length;
  const childCount = (pid: number) => processes.filter((p) => p.parentPid === pid).length;

  const handleKillSingle = async (proc: ProcessEntry, killTree: boolean) => {
    if (killing) return;
    setKilling(true);
    try {
      const msg = await api.killProcess(proc.pid, killTree, proc.startTime);
      onToast("success", msg);
      setConfirmPid(null);
      scheduleDelayed(loadProcesses, 300);
    } catch (e) {
      onToast("error", String(e));
      // The list was probably stale (process gone or PID reused): show the current state.
      scheduleDelayed(loadProcesses, 300);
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

  const handleKillPort = async (conn: ListeningPort) => {
    if (killing) return;
    setKilling(true);
    try {
      // Worker processes inherit the listening socket, so the whole tree has to go to free the port.
      await api.killProcess(conn.pid, true);
      onToast(
        "success",
        en
          ? `Port ${conn.localPort} freed (${conn.processName}, PID ${conn.pid} stopped).`
          : `Port ${conn.localPort} dibebaskan (${conn.processName}, PID ${conn.pid} dihentikan).`
      );
      setConfirmPort(null);
      scheduleDelayed(loadPorts, 400);
    } catch (e) {
      onToast("error", String(e));
    } finally {
      setKilling(false);
    }
  };

  const protectedTitle = en
    ? "Critical system process — protected by the server"
    : "Proses sistem penting — dilindungi oleh server";

  const viewButton = (mode: ViewMode, label: string, Icon: typeof Layers) => (
    <button
      onClick={() => setViewMode(mode)}
      className={`flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold cursor-pointer ${
        viewMode === mode ? "bg-cyan-500/20 text-cyan-300" : "text-slate-400 hover:text-slate-200"
      }`}
    >
      <Icon className="w-3.5 h-3.5" /> {label}
    </button>
  );

  const sortHeader = (field: SortField, label: string, alignRight = false) => (
    <button
      onClick={() => toggleSort(field)}
      className={`${alignRight ? "inline-flex" : "flex"} items-center gap-1 hover:text-slate-100 cursor-pointer uppercase`}
    >
      {label} <ArrowUpDown className="w-3 h-3" />
    </button>
  );

  const usersLabel = (users: string[]) =>
    users.length === 1 ? users[0] : `${users.length} ${en ? "users" : "user"}`;

  return (
    <div className="space-y-3.5 h-full flex flex-col">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="min-w-0">
          <h2 className="text-lg font-bold text-slate-50 tracking-tight">
            {viewMode === "ports"
              ? en
                ? "Listening Ports"
                : "Port Aktif"
              : en
              ? "Process Manager"
              : "Manajer Proses"}
          </h2>
          <p className="text-xs text-slate-400 mt-0.5">
            {viewMode === "ports"
              ? en
                ? `${ports.length} listening sockets · ${exposedCount} reachable from the network (before firewall rules)`
                : `${ports.length} soket aktif · ${exposedCount} dapat dijangkau dari jaringan (sebelum aturan firewall)`
              : en
              ? `${groups.length} applications · ${processes.length} processes`
              : `${groups.length} aplikasi · ${processes.length} proses`}
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div className="inline-flex rounded-xl bg-slate-900 border border-slate-800 p-0.5">
            {viewButton("grouped", en ? "Grouped" : "Grup", Layers)}
            {viewButton("pid", en ? "All PIDs" : "Semua PID", List)}
            {viewButton("ports", en ? "Ports" : "Port", Radio)}
          </div>

          {viewMode === "ports" && (
            <label className="flex items-center gap-2 text-xs text-slate-300 bg-slate-900 border border-slate-800 px-3 py-2 rounded-xl cursor-pointer select-none">
              <input
                type="checkbox"
                checked={exposedOnly}
                onChange={(e) => setExposedOnly(e.target.checked)}
                className="accent-cyan-500"
              />
              {en ? "Public only" : "Hanya publik"}
            </label>
          )}

          <label className="flex items-center gap-2 text-xs text-slate-300 bg-slate-900 border border-slate-800 px-3 py-2 rounded-xl cursor-pointer select-none">
            <input
              type="checkbox"
              checked={autoRefresh}
              onChange={(e) => setAutoRefresh(e.target.checked)}
              className="accent-cyan-500"
            />
            Auto ({(viewMode === "ports" ? PORT_REFRESH_MS : PROCESS_REFRESH_MS) / 1000}s)
          </label>
          <button
            onClick={() => (viewMode === "ports" ? loadPorts() : loadProcesses())}
            className="flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-slate-900 hover:bg-slate-800 border border-slate-700 text-xs font-medium text-slate-200 transition cursor-pointer"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${loadingPorts && viewMode === "ports" ? "animate-spin" : ""}`} />
            {en ? "Refresh" : "Segarkan"}
          </button>
        </div>
      </div>

      {!isRoot && (
        <div className="flex items-start gap-2 rounded-xl bg-amber-500/10 border border-amber-500/30 px-3.5 py-2.5 text-xs text-amber-200">
          <ShieldAlert className="w-4 h-4 shrink-0 mt-0.5 text-amber-400" />
          <span>
            {en
              ? "The server is not running as root. It can stop only processes of its own account, and the owner of some ports is hidden."
              : "Server tidak berjalan sebagai root. Hanya proses milik akunnya sendiri yang dapat dihentikan, dan pemilik sebagian port tidak terlihat."}
          </span>
        </div>
      )}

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
                ? "Search port, service or process (e.g. 443, ssh, nginx)..."
                : "Cari port, layanan, atau proses (misal 443, ssh, nginx)..."
              : en
              ? "Search name, PID, user or command (e.g. nginx, postgres, www-data)..."
              : "Cari nama, PID, user, atau perintah (misal nginx, postgres, www-data)..."
          }
          className="w-full pl-10 pr-4 py-2.5 rounded-xl bg-slate-900 border border-slate-800 text-sm text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-cyan-500/60"
        />
      </div>

      {/* Table */}
      <div className="flex-1 min-h-[320px] rounded-2xl bg-slate-900/75 border border-slate-800/80 overflow-hidden flex flex-col">
        <div className="overflow-auto flex-1">
          {viewMode === "ports" ? (
            <table className="w-full min-w-[720px] text-left border-collapse text-xs">
              <thead className="sticky top-0 z-10 bg-slate-950/95 backdrop-blur border-b border-slate-800 text-slate-400 uppercase tracking-wider text-[11px]">
                <tr>
                  <th className="py-3 px-4">Port</th>
                  <th className="py-3 px-3">{en ? "Protocol" : "Protokol"}</th>
                  <th className="py-3 px-3">{en ? "Process" : "Proses"}</th>
                  <th className="py-3 px-3">PID</th>
                  <th className="py-3 px-3">{en ? "Bind address" : "Alamat bind"}</th>
                  <th className="py-3 px-3">{en ? "Reach" : "Jangkauan"}</th>
                  <th className="py-3 px-4 text-right">{en ? "Action" : "Aksi"}</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-slate-800/60">
                {loadingPorts && ports.length === 0 ? (
                  <tr>
                    <td colSpan={7} className="py-10 text-center text-slate-500">
                      {en ? "Scanning listening ports..." : "Memindai port aktif..."}
                    </td>
                  </tr>
                ) : filteredPorts.length === 0 ? (
                  <tr>
                    <td colSpan={7} className="py-10 text-center text-slate-500">
                      {en ? "No matching listening ports." : "Tidak ada port aktif yang cocok."}
                    </td>
                  </tr>
                ) : (
                  filteredPorts.map((conn) => {
                    const service = KNOWN_PORTS[conn.localPort];
                    const ownerHidden = conn.pid === 0;
                    const disabled = ownerHidden || conn.isProtected;
                    return (
                      <tr
                        key={`${conn.protocol}-${conn.localAddress}-${conn.localPort}-${conn.pid}`}
                        className="hover:bg-slate-800/40 transition"
                      >
                        <td className="py-2.5 px-4 font-mono font-bold text-slate-100 whitespace-nowrap">
                          {conn.localPort}
                          {service && (
                            <span className="ml-2 px-1.5 py-0.5 rounded bg-slate-800 border border-slate-700 text-[10px] font-sans font-semibold text-slate-300">
                              {service}
                            </span>
                          )}
                        </td>
                        <td className="py-2.5 px-3 font-mono text-slate-400">{conn.protocol}</td>
                        <td className="py-2.5 px-3 font-semibold text-slate-200">
                          {conn.processName || (
                            <span className="font-normal text-slate-500">
                              {en ? "hidden" : "tersembunyi"}
                            </span>
                          )}
                        </td>
                        <td className="py-2.5 px-3 font-mono text-slate-400">
                          {ownerHidden ? "—" : conn.pid}
                        </td>
                        <td className="py-2.5 px-3 font-mono text-slate-400">{conn.localAddress}</td>
                        <td className="py-2.5 px-3">
                          {conn.isExposed ? (
                            <span
                              title={
                                en
                                  ? "Bound to a public or wildcard address. A firewall may still block it."
                                  : "Terikat ke alamat publik atau wildcard. Firewall mungkin masih memblokirnya."
                              }
                              className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-amber-500/15 border border-amber-500/30 text-[10px] font-semibold text-amber-300"
                            >
                              <Globe className="w-3 h-3" />
                              {en ? "Public" : "Publik"}
                            </span>
                          ) : (
                            <span
                              title={
                                en
                                  ? "Loopback only: reachable just from this server."
                                  : "Hanya loopback: hanya dapat diakses dari server ini."
                              }
                              className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-emerald-500/10 border border-emerald-500/30 text-[10px] font-semibold text-emerald-400"
                            >
                              <Lock className="w-3 h-3" />
                              {en ? "Local" : "Lokal"}
                            </span>
                          )}
                        </td>
                        <td className="py-2.5 px-4 text-right">
                          <button
                            disabled={disabled}
                            onClick={() => setConfirmPort(conn)}
                            title={
                              ownerHidden
                                ? en
                                  ? "The owning process is not visible to the server account"
                                  : "Proses pemilik tidak terlihat oleh akun server"
                                : conn.isProtected
                                ? protectedTitle
                                : en
                                ? `Stop PID ${conn.pid} to free port ${conn.localPort}`
                                : `Hentikan PID ${conn.pid} untuk membebaskan port ${conn.localPort}`
                            }
                            className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-[11px] font-semibold transition whitespace-nowrap ${
                              disabled
                                ? "bg-slate-800/60 text-slate-600 cursor-not-allowed"
                                : "bg-rose-500/15 hover:bg-rose-600 text-rose-400 hover:text-white border border-rose-500/30 cursor-pointer"
                            }`}
                          >
                            <XCircle className="w-3.5 h-3.5" />
                            {en ? "Free port" : "Bebaskan"}
                          </button>
                        </td>
                      </tr>
                    );
                  })
                )}
              </tbody>
            </table>
          ) : (
            <table className="w-full min-w-[760px] text-left border-collapse text-xs">
              <thead className="sticky top-0 z-10 bg-slate-950/95 backdrop-blur border-b border-slate-800 text-slate-400 uppercase tracking-wider text-[11px]">
                <tr>
                  <th className="py-3 px-4">
                    {sortHeader(
                      "name",
                      groupedMode ? (en ? "Application" : "Aplikasi") : en ? "Process" : "Proses"
                    )}
                  </th>
                  <th className="py-3 px-3">
                    {sortHeader("pid", groupedMode ? (en ? "Count" : "Jumlah") : "PID")}
                  </th>
                  <th className="py-3 px-3">User</th>
                  <th className="py-3 px-3 text-right">{sortHeader("cpuUsage", "CPU %", true)}</th>
                  <th className="py-3 px-3 text-right">{sortHeader("memoryBytes", "RAM", true)}</th>
                  <th className="py-3 px-3 text-right">{en ? "Disk R/W" : "Disk B/T"}</th>
                  <th className="py-3 px-4 text-right">{en ? "Action" : "Aksi"}</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-slate-800/60">
                {loading ? (
                  <tr>
                    <td colSpan={7} className="py-10 text-center text-slate-500">
                      {en ? "Loading process list..." : "Memuat daftar proses..."}
                    </td>
                  </tr>
                ) : filtered.length === 0 ? (
                  <tr>
                    <td colSpan={7} className="py-10 text-center text-slate-500">
                      {en ? "No matching processes." : "Tidak ada proses yang cocok."}
                    </td>
                  </tr>
                ) : groupedMode ? (
                  groups.map((grp) => {
                    const isMulti = grp.items.length > 1;
                    const expanded = !!expandedGroups[grp.key];
                    return (
                      <React.Fragment key={grp.key}>
                        <tr className="hover:bg-slate-800/45 transition-colors">
                          <td className="py-2.5 px-4 max-w-[220px] sm:max-w-[340px]">
                            <div className="flex items-center gap-2">
                              {isMulti ? (
                                <button
                                  onClick={() =>
                                    setExpandedGroups((prev) => ({
                                      ...prev,
                                      [grp.key]: !prev[grp.key],
                                    }))
                                  }
                                  aria-label={en ? "Show processes" : "Tampilkan proses"}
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
                                {grp.command && (
                                  <div
                                    className="text-[10px] font-mono text-slate-500 truncate"
                                    title={grp.command}
                                  >
                                    {grp.command}
                                  </div>
                                )}
                              </div>
                            </div>
                          </td>
                          <td className="py-2.5 px-3 whitespace-nowrap">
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
                          <td className="py-2.5 px-3 text-slate-400 whitespace-nowrap">
                            {usersLabel(grp.users)}
                          </td>
                          <td className="py-2.5 px-3 text-right font-mono">
                            <span className={cpuClass(grp.totalCpu)}>
                              {Math.min(100, grp.totalCpu).toFixed(1)}%
                            </span>
                          </td>
                          <td className="py-2.5 px-3 text-right font-mono font-semibold text-slate-100 whitespace-nowrap">
                            {formatBytes(grp.totalMemory)}
                          </td>
                          <td className="py-2.5 px-3 text-right font-mono text-[11px] text-slate-400 whitespace-nowrap">
                            {formatBytes(grp.totalDiskRead)} / {formatBytes(grp.totalDiskWrite)}
                          </td>
                          <td className="py-2.5 px-4 text-right">
                            <button
                              disabled={grp.allProtected}
                              onClick={() =>
                                isMulti ? setConfirmAppGroup(grp) : setConfirmPid(grp.items[0])
                              }
                              title={
                                grp.allProtected
                                  ? protectedTitle
                                  : isMulti
                                  ? en
                                    ? `Stop all ${grp.items.length} processes of ${grp.name}`
                                    : `Hentikan semua ${grp.items.length} proses ${grp.name}`
                                  : en
                                  ? `Stop ${grp.name} (PID ${grp.items[0].pid})`
                                  : `Hentikan ${grp.name} (PID ${grp.items[0].pid})`
                              }
                              className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-rose-500/15 hover:bg-rose-500/30 disabled:opacity-35 disabled:cursor-not-allowed text-rose-300 border border-rose-500/30 text-[11px] font-semibold transition cursor-pointer whitespace-nowrap"
                            >
                              <Power className="w-3 h-3" />
                              {isMulti ? (en ? "Stop all" : "Hentikan semua") : en ? "Stop" : "Hentikan"}
                            </button>
                          </td>
                        </tr>

                        {expanded &&
                          grp.items.map((proc) => (
                            <tr
                              key={proc.pid}
                              className="bg-slate-950/55 hover:bg-slate-800/30 text-[11px]"
                            >
                              <td className="py-1.5 pl-12 pr-4 max-w-[220px] sm:max-w-[340px]">
                                <div
                                  className="text-slate-400 font-mono truncate"
                                  title={proc.command || proc.exePath}
                                >
                                  └ {proc.command || proc.name}
                                </div>
                              </td>
                              <td className="py-1.5 px-3 font-mono text-slate-500 whitespace-nowrap">
                                PID {proc.pid}
                              </td>
                              <td className="py-1.5 px-3 text-slate-500">{proc.user}</td>
                              <td className="py-1.5 px-3 text-right font-mono text-slate-400">
                                {proc.cpuUsage.toFixed(1)}%
                              </td>
                              <td className="py-1.5 px-3 text-right font-mono text-slate-300 whitespace-nowrap">
                                {formatBytes(proc.memoryBytes)}
                              </td>
                              <td className="py-1.5 px-3 text-right font-mono text-slate-500 whitespace-nowrap">
                                {formatBytes(proc.diskReadBytes)} /{" "}
                                {formatBytes(proc.diskWrittenBytes)}
                              </td>
                              <td className="py-1.5 px-4 text-right">
                                <button
                                  disabled={proc.isProtected}
                                  onClick={() => setConfirmPid(proc)}
                                  title={
                                    proc.isProtected
                                      ? protectedTitle
                                      : en
                                      ? "Stop this PID only"
                                      : "Hentikan PID ini saja"
                                  }
                                  aria-label={en ? `Stop PID ${proc.pid}` : `Hentikan PID ${proc.pid}`}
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
                  <>
                    {filtered.slice(0, MAX_PID_ROWS).map((proc) => (
                      <tr key={proc.pid} className="hover:bg-slate-800/40 transition-colors">
                        <td className="py-2.5 px-4 max-w-[220px] sm:max-w-[340px]">
                          <div className="font-semibold text-slate-100 truncate">{proc.name}</div>
                          {(proc.command || proc.exePath) && (
                            <div
                              className="text-[10px] font-mono text-slate-500 truncate"
                              title={proc.command || proc.exePath}
                            >
                              {proc.command || proc.exePath}
                            </div>
                          )}
                        </td>
                        <td className="py-2.5 px-3 font-mono text-slate-400">{proc.pid}</td>
                        <td className="py-2.5 px-3 text-slate-400 whitespace-nowrap">{proc.user}</td>
                        <td className="py-2.5 px-3 text-right font-mono">
                          <span className={cpuClass(proc.cpuUsage)}>{proc.cpuUsage.toFixed(1)}%</span>
                        </td>
                        <td className="py-2.5 px-3 text-right font-mono text-slate-200 whitespace-nowrap">
                          {formatBytes(proc.memoryBytes)}
                        </td>
                        <td className="py-2.5 px-3 text-right font-mono text-[11px] text-slate-400 whitespace-nowrap">
                          {formatBytes(proc.diskReadBytes)} / {formatBytes(proc.diskWrittenBytes)}
                        </td>
                        <td className="py-2.5 px-4 text-right">
                          <button
                            disabled={proc.isProtected}
                            onClick={() => setConfirmPid(proc)}
                            title={
                              proc.isProtected
                                ? protectedTitle
                                : en
                                ? "Stop process"
                                : "Hentikan proses"
                            }
                            aria-label={en ? `Stop PID ${proc.pid}` : `Hentikan PID ${proc.pid}`}
                            className="p-1.5 rounded-lg bg-rose-500/10 hover:bg-rose-500/25 disabled:opacity-35 disabled:cursor-not-allowed text-rose-400 border border-rose-500/20 transition cursor-pointer"
                          >
                            <XCircle className="w-3.5 h-3.5" />
                          </button>
                        </td>
                      </tr>
                    ))}
                    {filtered.length > MAX_PID_ROWS && (
                      <tr>
                        <td colSpan={7} className="py-3 text-center text-[11px] text-slate-500">
                          {en
                            ? `Showing ${MAX_PID_ROWS} of ${filtered.length} processes — use the search box to narrow the list.`
                            : `Menampilkan ${MAX_PID_ROWS} dari ${filtered.length} proses — gunakan pencarian untuk mempersempit.`}
                        </td>
                      </tr>
                    )}
                  </>
                )}
              </tbody>
            </table>
          )}
        </div>
      </div>

      {/* Confirm: free a port */}
      {confirmPort && (
        <div
          onClick={() => !killing && setConfirmPort(null)}
          className="fixed inset-0 z-50 bg-black/55 backdrop-blur-xs flex items-center justify-center p-4"
        >
          <div
            role="dialog"
            aria-modal="true"
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md rounded-2xl bg-slate-900 border border-slate-700 p-5 shadow-2xl"
          >
            <h3 className="text-base font-bold text-slate-50">
              {en ? `Free port ${confirmPort.localPort}?` : `Bebaskan port ${confirmPort.localPort}?`}
            </h3>
            <p className="text-xs text-slate-400 mt-2 leading-relaxed">
              {en ? (
                <>
                  <strong className="text-slate-100">{confirmPort.processName}</strong> (PID{" "}
                  <strong className="text-cyan-300">{confirmPort.pid}</strong>) is listening on{" "}
                  <strong className="text-slate-100">
                    {confirmPort.protocol} {confirmPort.localAddress}:{confirmPort.localPort}
                  </strong>
                  . The process and its child processes will be stopped, and the service on this
                  port goes offline.
                </>
              ) : (
                <>
                  <strong className="text-slate-100">{confirmPort.processName}</strong> (PID{" "}
                  <strong className="text-cyan-300">{confirmPort.pid}</strong>) sedang memakai{" "}
                  <strong className="text-slate-100">
                    {confirmPort.protocol} {confirmPort.localAddress}:{confirmPort.localPort}
                  </strong>
                  . Proses ini beserta proses anaknya akan dihentikan, dan layanan pada port ini
                  akan mati.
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
                {en ? `Stop PID ${confirmPort.pid}` : `Hentikan PID ${confirmPort.pid}`}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Confirm: stop every process of an application */}
      {confirmAppGroup && (
        <div
          onClick={() => !killing && setConfirmAppGroup(null)}
          className="fixed inset-0 z-50 bg-black/55 backdrop-blur-xs flex items-center justify-center p-4"
        >
          <div
            role="dialog"
            aria-modal="true"
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md rounded-2xl bg-slate-900 border border-slate-700 p-5 shadow-2xl"
          >
            <h3 className="text-base font-bold text-slate-50">
              {en ? `Stop all of ${confirmAppGroup.name}?` : `Hentikan semua ${confirmAppGroup.name}?`}
            </h3>
            <p className="text-xs text-slate-400 mt-2 leading-relaxed">
              {en ? (
                <>
                  <strong className="text-slate-100">{confirmAppGroup.name}</strong> runs{" "}
                  <strong className="text-cyan-300">
                    {siblingCount(confirmAppGroup.name)} processes
                  </strong>{" "}
                  ({formatBytes(confirmAppGroup.totalMemory)} RAM). All of them are asked to exit
                  (SIGTERM) and force-killed after 2 seconds if they do not. A service manager such
                  as systemd may start the service again.
                </>
              ) : (
                <>
                  <strong className="text-slate-100">{confirmAppGroup.name}</strong> menjalankan{" "}
                  <strong className="text-cyan-300">
                    {siblingCount(confirmAppGroup.name)} proses
                  </strong>{" "}
                  ({formatBytes(confirmAppGroup.totalMemory)} RAM). Semuanya diminta berhenti
                  (SIGTERM) dan dihentikan paksa setelah 2 detik jika tidak merespons. Pengelola
                  layanan seperti systemd mungkin menyalakannya kembali.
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
                  ? `Stop all (${siblingCount(confirmAppGroup.name)})`
                  : `Hentikan semua (${siblingCount(confirmAppGroup.name)})`}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Confirm: stop a single PID */}
      {confirmPid && (
        <div
          onClick={() => !killing && setConfirmPid(null)}
          className="fixed inset-0 z-50 bg-black/55 backdrop-blur-xs flex items-center justify-center p-4"
        >
          <div
            role="dialog"
            aria-modal="true"
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md rounded-2xl bg-slate-900 border border-slate-700 p-5 shadow-2xl space-y-3"
          >
            <h3 className="text-base font-bold text-slate-50">
              {en
                ? `Stop ${confirmPid.name} (PID ${confirmPid.pid})?`
                : `Hentikan ${confirmPid.name} (PID ${confirmPid.pid})?`}
            </h3>
            {confirmPid.command && (
              <p className="px-2.5 py-1.5 rounded-lg bg-slate-950 border border-slate-800 font-mono text-[11px] text-slate-400 break-all line-clamp-3">
                {confirmPid.command}
              </p>
            )}
            <p className="text-xs text-slate-400 leading-relaxed">
              {en
                ? `Owner: ${confirmPid.user}. The process is asked to exit (SIGTERM) and force-killed after 2 seconds if it does not. Unsaved work in it is lost.`
                : `Pemilik: ${confirmPid.user}. Proses diminta berhenti (SIGTERM) dan dihentikan paksa setelah 2 detik jika tidak merespons. Data yang belum disimpan akan hilang.`}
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
                className="px-3.5 py-2 rounded-xl bg-rose-600 hover:bg-rose-500 disabled:opacity-50 text-xs font-semibold text-white cursor-pointer"
              >
                {en ? `Stop PID ${confirmPid.pid}` : `Hentikan PID ${confirmPid.pid}`}
              </button>
              {childCount(confirmPid.pid) > 0 && (
                <button
                  disabled={killing}
                  onClick={() => handleKillSingle(confirmPid, true)}
                  className="px-3.5 py-2 rounded-xl bg-rose-600/80 hover:bg-rose-500 disabled:opacity-50 text-xs font-semibold text-white cursor-pointer"
                >
                  {en
                    ? `Stop with ${childCount(confirmPid.pid)} child ${
                        childCount(confirmPid.pid) === 1 ? "process" : "processes"
                      }`
                    : `Hentikan beserta ${childCount(confirmPid.pid)} proses anak`}
                </button>
              )}
              {siblingCount(confirmPid.name) > 1 && (
                <button
                  disabled={killing}
                  onClick={() => handleKillWholeApp(confirmPid.name)}
                  className="px-3.5 py-2 rounded-xl bg-slate-800 hover:bg-rose-600 border border-rose-500/40 disabled:opacity-50 text-xs font-semibold text-rose-300 hover:text-white cursor-pointer"
                >
                  {en
                    ? `Stop all ${siblingCount(confirmPid.name)} ${confirmPid.name}`
                    : `Hentikan semua ${siblingCount(confirmPid.name)} ${confirmPid.name}`}
                </button>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
