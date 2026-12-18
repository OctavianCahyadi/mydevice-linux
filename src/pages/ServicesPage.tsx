import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  CalendarClock,
  FileText,
  Loader2,
  Lock,
  Play,
  Power,
  PowerOff,
  RefreshCw,
  RotateCw,
  ScrollText,
  Search,
  ServerCog,
  ShieldAlert,
  Square,
} from "lucide-react";
import { api } from "../api";
import { LogLines } from "../components/LogLines";
import {
  Modal,
  MODAL_CANCEL_BUTTON,
  MODAL_DANGER_BUTTON,
  MODAL_PRIMARY_BUTTON,
} from "../components/Modal";
import {
  BANNER_ERROR,
  BANNER_WARN,
  BUTTON_NEUTRAL,
  CARD,
  INPUT,
  ROW_BUTTON_BLUE,
  ROW_BUTTON_DANGER,
  ROW_BUTTON_NEUTRAL,
  SELECT,
  TAB_ACTIVE,
  TAB_BAR,
  TAB_BUTTON,
  TAB_IDLE,
  TABLE,
  TD,
  TH,
  THEAD,
} from "../components/ui";
import type {
  AppLanguage,
  CronWarning,
  ScheduledOverview,
  ServiceUnit,
  ServicesOverview,
  ToastFn,
  UnitAction,
  UnitDetail,
} from "../types";
import {
  formatBytes,
  formatCount,
  formatDateTime,
  formatTimeAgo,
  formatTimeUntil,
} from "../utils/format";

interface ServicesPageProps {
  language: AppLanguage;
  isVisible: boolean;
  onToast: ToastFn;
  /** Opens the Logs page filtered to one unit. */
  onOpenLogs: (unit: string) => void;
}

type ServicesTab = "services" | "scheduled";
type UnitFilter = "main" | "running" | "failed" | "all";

const REFRESH_MS = 15000;
const PAGE_SIZE = 150;

function isUp(unit: ServiceUnit): boolean {
  return ["active", "activating", "reloading"].includes(unit.activeState);
}

/** Units worth seeing first: running, broken, or set to start at boot. */
function isMain(unit: ServiceUnit): boolean {
  return (
    unit.activeState !== "inactive" || unit.fileState === "enabled" || unit.loadState === "masked"
  );
}

export const ServicesPage: React.FC<ServicesPageProps> = ({
  language,
  isVisible,
  onToast,
  onOpenLogs,
}) => {
  const en = language === "en";

  const [tab, setTab] = useState<ServicesTab>("services");
  const [overview, setOverview] = useState<ServicesOverview | null>(null);
  const [scheduled, setScheduled] = useState<ScheduledOverview | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);

  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState<UnitFilter>("main");
  const [visibleRows, setVisibleRows] = useState(PAGE_SIZE);

  const [confirm, setConfirm] = useState<{ unit: ServiceUnit; action: UnitAction } | null>(null);
  const [busyUnit, setBusyUnit] = useState<string | null>(null);
  const [detailUnit, setDetailUnit] = useState<string | null>(null);
  const [detail, setDetail] = useState<UnitDetail | null>(null);
  const [detailError, setDetailError] = useState<string | null>(null);
  /** Identifies the newest detail request, so a slow answer for a closed dialog is ignored. */
  const detailRequestRef = useRef(0);

  const loadServices = useCallback(async () => {
    try {
      setOverview(await api.getServices());
      setLoadError(null);
    } catch (err) {
      setLoadError(String(err));
    }
  }, []);

  const loadScheduled = useCallback(async () => {
    try {
      setScheduled(await api.getScheduled());
      setLoadError(null);
    } catch (err) {
      setLoadError(String(err));
    }
  }, []);

  useEffect(() => {
    if (!isVisible) return;
    const load = tab === "services" ? loadServices : loadScheduled;
    load();
    const interval = window.setInterval(load, REFRESH_MS);
    return () => window.clearInterval(interval);
  }, [tab, isVisible, loadServices, loadScheduled]);

  const refresh = async () => {
    setRefreshing(true);
    await (tab === "services" ? loadServices() : loadScheduled());
    setRefreshing(false);
  };

  const openDetail = useCallback((unit: string) => {
    const requestId = ++detailRequestRef.current;
    setDetailUnit(unit);
    setDetail(null);
    setDetailError(null);
    api
      .getServiceDetail(unit)
      .then((result) => {
        if (detailRequestRef.current === requestId) setDetail(result);
      })
      .catch((err) => {
        if (detailRequestRef.current === requestId) setDetailError(String(err));
      });
  }, []);

  const closeDetail = () => {
    detailRequestRef.current += 1;
    setDetailUnit(null);
    setDetail(null);
  };

  const actionLabel = (action: UnitAction): string => {
    switch (action) {
      case "start":
        return en ? "Start" : "Mulai";
      case "stop":
        return en ? "Stop" : "Hentikan";
      case "restart":
        return en ? "Restart" : "Mulai ulang";
      case "enable":
        return en ? "Enable at boot" : "Aktifkan saat boot";
      case "disable":
        return en ? "Disable at boot" : "Nonaktifkan saat boot";
    }
  };

  const doneMessage = (unit: string, action: UnitAction): string => {
    switch (action) {
      case "start":
        return en ? `${unit} started.` : `${unit} dimulai.`;
      case "stop":
        return en ? `${unit} stopped.` : `${unit} dihentikan.`;
      case "restart":
        return en ? `${unit} restarted.` : `${unit} dimulai ulang.`;
      case "enable":
        return en ? `${unit} will start at boot.` : `${unit} akan berjalan saat boot.`;
      case "disable":
        return en
          ? `${unit} will no longer start at boot.`
          : `${unit} tidak lagi berjalan saat boot.`;
    }
  };

  const runAction = async (unit: ServiceUnit, action: UnitAction) => {
    setBusyUnit(unit.name);
    try {
      const updated = await api.runServiceAction(unit.name, action);
      setOverview((prev) =>
        prev
          ? { ...prev, units: prev.units.map((u) => (u.name === updated.name ? updated : u)) }
          : prev
      );
      onToast("success", doneMessage(unit.name, action));
      setConfirm(null);
      if (detailUnit === unit.name) openDetail(unit.name);
    } catch (err) {
      onToast("error", String(err));
      setConfirm(null);
    } finally {
      setBusyUnit(null);
      loadServices();
    }
  };

  /** Stopping, restarting and disabling take something away, so they ask first. */
  const requestAction = (unit: ServiceUnit, action: UnitAction) => {
    if (action === "start" || action === "enable") runAction(unit, action);
    else setConfirm({ unit, action });
  };

  const units = overview?.units ?? [];
  const canManage = overview?.canManage ?? false;
  const noRootReason = en
    ? "The server does not run as root"
    : "Server tidak berjalan sebagai root";
  const protectedReason = en
    ? "Protected: stopping it could cut off access to the server"
    : "Dilindungi: menghentikannya dapat memutus akses ke server";

  const filtered = useMemo(() => {
    const query = search.trim().toLowerCase();
    return units.filter((unit) => {
      if (filter === "main" && !isMain(unit)) return false;
      if (filter === "running" && !(unit.activeState === "active" && unit.subState === "running"))
        return false;
      if (filter === "failed" && unit.activeState !== "failed") return false;
      if (!query) return true;
      return (
        unit.name.toLowerCase().includes(query) || unit.description.toLowerCase().includes(query)
      );
    });
  }, [units, search, filter]);

  const runningCount = useMemo(
    () => units.filter((u) => u.activeState === "active" && u.subState === "running").length,
    [units]
  );

  const statusBadge = (unit: ServiceUnit) => {
    let label: string;
    let tone: string;
    if (unit.activeState === "failed") {
      label = en ? "failed" : "gagal";
      tone = "bg-rose-500/15 text-rose-300 border-rose-500/30";
    } else if (unit.activeState === "active" && unit.subState === "running") {
      label = en ? "running" : "berjalan";
      tone = "bg-emerald-500/10 text-emerald-400 border-emerald-500/30";
    } else if (unit.activeState === "active") {
      // One-shot units finish their work and stay "active (exited)".
      label = en ? "done" : "selesai";
      tone = "bg-slate-800 text-slate-300 border-slate-700";
    } else if (unit.activeState === "inactive") {
      label = en ? "stopped" : "berhenti";
      tone = "bg-slate-800 text-slate-400 border-slate-700";
    } else {
      label = unit.activeState;
      tone = "bg-amber-500/15 text-amber-300 border-amber-500/30";
    }
    return (
      <span
        title={`${unit.activeState} (${unit.subState})`}
        className={`inline-flex px-1.5 py-0.5 rounded border text-[10px] font-semibold ${tone}`}
      >
        {label}
      </span>
    );
  };

  const bootLabel = (unit: ServiceUnit) => {
    switch (unit.fileState) {
      case "enabled":
        return <span className="text-emerald-400">{en ? "enabled" : "aktif"}</span>;
      case "disabled":
        return <span className="text-slate-500">{en ? "disabled" : "nonaktif"}</span>;
      case "static":
        return (
          <span
            className="text-slate-500"
            title={
              en
                ? "Started by other units when needed; it cannot be enabled or disabled."
                : "Dijalankan unit lain saat diperlukan; tidak dapat diaktifkan atau dinonaktifkan."
            }
          >
            {en ? "on demand" : "sesuai kebutuhan"}
          </span>
        );
      case "":
        return <span className="text-slate-600">—</span>;
      default:
        return <span className="text-slate-500">{unit.fileState}</span>;
    }
  };

  const unitActions = (unit: ServiceUnit) => {
    const busy = busyUnit === unit.name;
    const locked = unit.isProtected;
    const disabled = !canManage || busy;
    const title = (action: UnitAction) =>
      !canManage ? noRootReason : `systemctl ${action} ${unit.name}`;
    return (
      <div className="flex flex-wrap items-center justify-end gap-1.5">
        {busy && <Loader2 className="w-3.5 h-3.5 animate-spin text-blue-400" />}
        {isUp(unit) ? (
          locked ? (
            <span
              title={protectedReason}
              className="inline-flex items-center gap-1 px-2 py-1 text-[11px] font-semibold text-slate-500"
            >
              <Lock className="w-3 h-3" />
              {en ? "protected" : "dilindungi"}
            </span>
          ) : (
            <>
              <button
                onClick={() => requestAction(unit, "restart")}
                disabled={disabled}
                title={title("restart")}
                aria-label={`${actionLabel("restart")} ${unit.name}`}
                className={ROW_BUTTON_NEUTRAL}
              >
                <RotateCw className="w-3 h-3" />
                {en ? "Restart" : "Ulang"}
              </button>
              <button
                onClick={() => requestAction(unit, "stop")}
                disabled={disabled}
                title={title("stop")}
                aria-label={`${actionLabel("stop")} ${unit.name}`}
                className={ROW_BUTTON_DANGER}
              >
                <Square className="w-3 h-3" />
                {en ? "Stop" : "Hentikan"}
              </button>
            </>
          )
        ) : (
          <button
            onClick={() => requestAction(unit, "start")}
            disabled={disabled || unit.loadState === "masked"}
            title={title("start")}
            aria-label={`${actionLabel("start")} ${unit.name}`}
            className={ROW_BUTTON_BLUE}
          >
            <Play className="w-3 h-3" />
            {en ? "Start" : "Mulai"}
          </button>
        )}
        {unit.fileState === "disabled" && (
          <button
            onClick={() => requestAction(unit, "enable")}
            disabled={disabled}
            title={title("enable")}
            aria-label={`${actionLabel("enable")} ${unit.name}`}
            className={ROW_BUTTON_NEUTRAL}
          >
            <Power className="w-3 h-3" />
            {en ? "Enable" : "Aktifkan"}
          </button>
        )}
        {unit.fileState === "enabled" && !locked && (
          <button
            onClick={() => requestAction(unit, "disable")}
            disabled={disabled}
            title={title("disable")}
            aria-label={`${actionLabel("disable")} ${unit.name}`}
            className={ROW_BUTTON_NEUTRAL}
          >
            <PowerOff className="w-3 h-3" />
            {en ? "Disable" : "Nonaktifkan"}
          </button>
        )}
        <button
          onClick={() => openDetail(unit.name)}
          title={en ? "Status and recent log lines" : "Status dan baris log terbaru"}
          aria-label={en ? `Details of ${unit.name}` : `Detail ${unit.name}`}
          className={ROW_BUTTON_NEUTRAL}
        >
          <FileText className="w-3 h-3" />
          {en ? "Details" : "Detail"}
        </button>
      </div>
    );
  };

  const cronWarning = (warning: CronWarning): string => {
    switch (warning) {
      case "download-exec":
        return en ? "downloads and runs code" : "mengunduh lalu menjalankan kode";
      case "temp-path":
        return en ? "uses a temporary folder" : "memakai folder sementara";
      case "encoded":
        return en ? "decodes hidden code" : "membuka kode tersembunyi";
      case "reverse-shell":
        return en ? "opens a remote shell" : "membuka shell jarak jauh";
    }
  };

  const confirmText = (unit: ServiceUnit, action: UnitAction): string => {
    switch (action) {
      case "stop":
        return en
          ? "The service stops now and everything that uses it loses its connection. It stays stopped until you start it again or the server restarts."
          : "Layanan berhenti sekarang dan semua yang memakainya kehilangan koneksi. Layanan tetap berhenti sampai Anda memulainya lagi atau server di-restart.";
      case "restart":
        return en
          ? "The service stops and starts again. Open connections to it are cut for a moment."
          : "Layanan berhenti lalu berjalan lagi. Koneksi yang terbuka terputus sesaat.";
      case "disable":
        return en
          ? `The service will no longer start when the server boots. ${
              isUp(unit) ? "It keeps running for now." : ""
            } You can enable it again here.`
          : `Layanan tidak lagi berjalan saat server boot. ${
              isUp(unit) ? "Untuk sekarang layanan tetap berjalan." : ""
            } Anda dapat mengaktifkannya lagi di sini.`;
      default:
        return "";
    }
  };

  const tabButton = (id: ServicesTab, label: string, Icon: typeof ServerCog) => (
    <button
      onClick={() => setTab(id)}
      aria-pressed={tab === id}
      className={`${TAB_BUTTON} ${tab === id ? TAB_ACTIVE : TAB_IDLE}`}
    >
      <Icon className="w-3.5 h-3.5" />
      {label}
    </button>
  );

  const title = en ? "Services" : "Layanan";

  if (overview && !overview.supported) {
    return (
      <div className="space-y-3.5 pb-6">
        <h2 className="text-lg font-bold text-slate-50 tracking-tight">{title}</h2>
        <div className={`${CARD} px-4 py-10 text-center`}>
          <ServerCog className="w-8 h-8 mx-auto text-slate-600" />
          <p className="mt-3 text-sm font-semibold text-slate-200">
            {en ? "systemd does not run on this system" : "systemd tidak berjalan di sistem ini"}
          </p>
          <p className="mt-1 text-xs text-slate-500">
            {en
              ? "Services are managed through systemd, which Ubuntu servers use. Inside a plain container there is none."
              : "Layanan dikelola lewat systemd, yang dipakai server Ubuntu. Di dalam container biasa systemd tidak ada."}
          </p>
        </div>
      </div>
    );
  }

  return (
    <div className="space-y-3.5 pb-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="min-w-0">
          <h2 className="text-lg font-bold text-slate-50 tracking-tight">{title}</h2>
          <p className="text-xs text-slate-400 mt-0.5">
            {overview
              ? en
                ? `${formatCount(runningCount, language)} running · ${formatCount(
                    overview.failedCount,
                    language
                  )} failed · ${formatCount(units.length, language)} installed`
                : `${formatCount(runningCount, language)} berjalan · ${formatCount(
                    overview.failedCount,
                    language
                  )} gagal · ${formatCount(units.length, language)} terpasang`
              : en
              ? "Loading services..."
              : "Memuat layanan..."}
          </p>
        </div>
        <button onClick={refresh} disabled={refreshing} className={BUTTON_NEUTRAL}>
          <RefreshCw className={`w-3.5 h-3.5 ${refreshing ? "animate-spin" : ""}`} />
          {en ? "Refresh" : "Muat ulang"}
        </button>
      </div>

      {overview && !canManage && (
        <div className={BANNER_WARN}>
          <ShieldAlert className="w-4 h-4 shrink-0 mt-0.5 text-amber-400" />
          <span>
            {en
              ? "The server does not run as root: services are listed, but cannot be started, stopped or changed."
              : "Server tidak berjalan sebagai root: layanan ditampilkan, tetapi tidak dapat dimulai, dihentikan, atau diubah."}
          </span>
        </div>
      )}

      {(loadError || overview?.error || (tab === "scheduled" && scheduled?.error)) && (
        <div className={BANNER_ERROR}>
          <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5 text-rose-400" />
          <span className="break-words min-w-0">
            {loadError || overview?.error || scheduled?.error}
          </span>
        </div>
      )}

      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className={TAB_BAR}>
          {tabButton("services", en ? "Services" : "Layanan", ServerCog)}
          {tabButton("scheduled", en ? "Scheduled tasks" : "Tugas terjadwal", CalendarClock)}
        </div>
        {tab === "services" && (
          <div className="flex flex-wrap items-center gap-2">
            <div className="relative">
              <Search className="w-3.5 h-3.5 text-slate-500 absolute left-2.5 top-1/2 -translate-y-1/2" />
              <input
                type="search"
                value={search}
                onChange={(e) => {
                  setSearch(e.target.value);
                  setVisibleRows(PAGE_SIZE);
                }}
                placeholder={en ? "Search services" : "Cari layanan"}
                aria-label={en ? "Search services" : "Cari layanan"}
                className={`${INPUT} w-52 pl-8`}
              />
            </div>
            <select
              value={filter}
              onChange={(e) => {
                setFilter(e.target.value as UnitFilter);
                setVisibleRows(PAGE_SIZE);
              }}
              aria-label={en ? "Show" : "Tampilkan"}
              className={SELECT}
            >
              <option value="main">{en ? "Active and enabled" : "Aktif dan diaktifkan"}</option>
              <option value="running">{en ? "Running" : "Berjalan"}</option>
              <option value="failed">{en ? "Failed" : "Gagal"}</option>
              <option value="all">{en ? "All units" : "Semua unit"}</option>
            </select>
          </div>
        )}
      </div>

      {tab === "services" && (
        <div className={`${CARD} overflow-hidden`}>
          {!overview ? (
            <div className="px-4 py-10 flex items-center justify-center gap-2 text-xs text-slate-500">
              <Loader2 className="w-4 h-4 animate-spin" />
              {en ? "Loading services..." : "Memuat layanan..."}
            </div>
          ) : filtered.length === 0 ? (
            <div className="px-4 py-10 text-center text-xs text-slate-500">
              {en ? "No service matches the filter." : "Tidak ada layanan yang cocok dengan filter."}
            </div>
          ) : (
            <>
              <div className="overflow-x-auto">
                <table className={`${TABLE} min-w-[860px]`}>
                  <thead className={THEAD}>
                    <tr>
                      <th className={`${TH} pl-4`}>{en ? "Service" : "Layanan"}</th>
                      <th className={TH}>Status</th>
                      <th className={TH}>{en ? "At boot" : "Saat boot"}</th>
                      <th className={`${TH} pr-4 text-right`}>{en ? "Actions" : "Aksi"}</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-slate-800/60">
                    {filtered.slice(0, visibleRows).map((unit) => (
                      <tr key={unit.name} className="hover:bg-slate-800/45">
                        <td className={`${TD} pl-4 max-w-[380px]`}>
                          <div className="font-mono font-semibold text-slate-100 truncate">
                            {unit.name}
                          </div>
                          <div
                            className="text-[11px] text-slate-500 truncate"
                            title={unit.description}
                          >
                            {unit.description || "—"}
                          </div>
                        </td>
                        <td className={TD}>{statusBadge(unit)}</td>
                        <td className={`${TD} whitespace-nowrap`}>{bootLabel(unit)}</td>
                        <td className={`${TD} pr-4`}>{unitActions(unit)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
              <div className="px-4 py-2.5 border-t border-slate-800 flex items-center justify-between gap-3 text-[11px] text-slate-500">
                <span>
                  {en
                    ? `Showing ${formatCount(
                        Math.min(visibleRows, filtered.length),
                        language
                      )} of ${formatCount(filtered.length, language)}`
                    : `Menampilkan ${formatCount(
                        Math.min(visibleRows, filtered.length),
                        language
                      )} dari ${formatCount(filtered.length, language)}`}
                </span>
                {filtered.length > visibleRows && (
                  <button
                    onClick={() => setVisibleRows((prev) => prev + PAGE_SIZE)}
                    className="px-2.5 py-1 rounded-lg bg-slate-950 hover:bg-slate-800 border border-slate-800 text-slate-300 font-semibold cursor-pointer"
                  >
                    {en ? "Show more" : "Tampilkan lagi"}
                  </button>
                )}
              </div>
            </>
          )}
        </div>
      )}

      {tab === "scheduled" && (
        <>
          {scheduled && !scheduled.userCrontabsReadable && (
            <div className={BANNER_WARN}>
              <ShieldAlert className="w-4 h-4 shrink-0 mt-0.5 text-amber-400" />
              <span>
                {en
                  ? "The server does not run as root: the crontabs of single users cannot be read. Only the system-wide cron files are shown."
                  : "Server tidak berjalan sebagai root: crontab milik tiap user tidak dapat dibaca. Hanya berkas cron sistem yang ditampilkan."}
              </span>
            </div>
          )}

          <div className={`${CARD} overflow-hidden`}>
            <div className="px-4 py-3 border-b border-slate-800">
              <h3 className="text-sm font-semibold text-slate-100">
                {en ? "systemd timers" : "Timer systemd"}
                {scheduled && (
                  <span className="ml-2 font-normal text-slate-500">{scheduled.timers.length}</span>
                )}
              </h3>
              <p className="text-[11px] text-slate-500 mt-0.5">
                {en
                  ? "Jobs systemd starts on a schedule, such as log rotation and automatic updates."
                  : "Pekerjaan yang dijalankan systemd sesuai jadwal, seperti rotasi log dan pembaruan otomatis."}
              </p>
            </div>
            {!scheduled ? (
              <div className="px-4 py-8 flex items-center justify-center gap-2 text-xs text-slate-500">
                <Loader2 className="w-4 h-4 animate-spin" />
                {en ? "Loading..." : "Memuat..."}
              </div>
            ) : scheduled.timers.length === 0 ? (
              <div className="px-4 py-8 text-center text-xs text-slate-500">
                {scheduled.timersSupported
                  ? en
                    ? "No timers."
                    : "Tidak ada timer."
                  : en
                  ? "systemd does not run on this system."
                  : "systemd tidak berjalan di sistem ini."}
              </div>
            ) : (
              <div className="overflow-x-auto">
                <table className={`${TABLE} min-w-[680px]`}>
                  <thead className={THEAD}>
                    <tr>
                      <th className={`${TH} pl-4`}>Timer</th>
                      <th className={TH}>{en ? "Starts" : "Menjalankan"}</th>
                      <th className={TH}>{en ? "Next run" : "Berikutnya"}</th>
                      <th className={`${TH} pr-4`}>{en ? "Last run" : "Terakhir"}</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-slate-800/60">
                    {scheduled.timers.map((timer) => (
                      <tr key={timer.name} className="hover:bg-slate-800/45">
                        <td className={`${TD} pl-4 font-mono font-semibold text-slate-100`}>
                          {timer.name}
                        </td>
                        <td className={`${TD} font-mono text-slate-400`}>{timer.activates}</td>
                        <td className={`${TD} whitespace-nowrap`}>
                          {timer.nextRun ? (
                            <span
                              className="text-slate-200"
                              title={formatDateTime(timer.nextRun, language)}
                            >
                              {formatTimeUntil(timer.nextRun, language)}
                              <span className="ml-2 text-slate-500">
                                {formatDateTime(timer.nextRun, language)}
                              </span>
                            </span>
                          ) : (
                            <span className="text-slate-600">
                              {en ? "not planned" : "tidak dijadwalkan"}
                            </span>
                          )}
                        </td>
                        <td className={`${TD} pr-4 whitespace-nowrap text-slate-400`}>
                          {timer.lastRun ? (
                            <span title={formatDateTime(timer.lastRun, language)}>
                              {formatTimeAgo(timer.lastRun, language)}
                            </span>
                          ) : (
                            <span className="text-slate-600">
                              {en ? "not since boot" : "belum sejak boot"}
                            </span>
                          )}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </div>

          <div className={`${CARD} overflow-hidden`}>
            <div className="px-4 py-3 border-b border-slate-800">
              <h3 className="text-sm font-semibold text-slate-100">
                {en ? "Cron jobs" : "Tugas cron"}
                {scheduled && (
                  <span className="ml-2 font-normal text-slate-500">{scheduled.cron.length}</span>
                )}
              </h3>
              <p className="text-[11px] text-slate-500 mt-0.5">
                {en
                  ? "Read from /etc/crontab, /etc/cron.d, the cron.hourly/daily/weekly/monthly folders and the crontabs of single users. View only."
                  : "Dibaca dari /etc/crontab, /etc/cron.d, folder cron.hourly/daily/weekly/monthly, dan crontab tiap user. Hanya untuk dilihat."}
              </p>
            </div>
            {!scheduled ? (
              <div className="px-4 py-8 flex items-center justify-center gap-2 text-xs text-slate-500">
                <Loader2 className="w-4 h-4 animate-spin" />
                {en ? "Loading..." : "Memuat..."}
              </div>
            ) : scheduled.cron.length === 0 ? (
              <div className="px-4 py-8 text-center text-xs text-slate-500">
                {en ? "No cron jobs found." : "Tidak ada tugas cron."}
              </div>
            ) : (
              <div className="overflow-x-auto">
                <table className={`${TABLE} min-w-[760px]`}>
                  <thead className={THEAD}>
                    <tr>
                      <th className={`${TH} pl-4`}>{en ? "Schedule" : "Jadwal"}</th>
                      <th className={TH}>User</th>
                      <th className={TH}>{en ? "Command" : "Perintah"}</th>
                      <th className={`${TH} pr-4`}>{en ? "Source" : "Sumber"}</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-slate-800/60">
                    {scheduled.cron.map((entry) => (
                      <tr
                        key={`${entry.source}:${entry.line}:${entry.command}`}
                        className={
                          entry.warnings.length > 0
                            ? "bg-amber-500/5 hover:bg-amber-500/10"
                            : "hover:bg-slate-800/45"
                        }
                      >
                        <td className={`${TD} pl-4 font-mono text-slate-200 whitespace-nowrap`}>
                          {entry.schedule}
                        </td>
                        <td className={`${TD} font-mono text-slate-400`}>{entry.user}</td>
                        <td className={`${TD} max-w-[460px]`}>
                          <div className="font-mono text-slate-100 break-all">{entry.command}</div>
                          {entry.warnings.length > 0 && (
                            <div className="mt-1 flex flex-wrap gap-1.5">
                              {entry.warnings.map((warning) => (
                                <span
                                  key={warning}
                                  className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-amber-500/15 border border-amber-500/30 text-[10px] font-semibold text-amber-300"
                                >
                                  <AlertTriangle className="w-3 h-3" />
                                  {cronWarning(warning)}
                                </span>
                              ))}
                            </div>
                          )}
                        </td>
                        <td className={`${TD} pr-4 font-mono text-[11px] text-slate-500 break-all`}>
                          {entry.source}
                          {entry.line > 0 && `:${entry.line}`}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </div>
        </>
      )}

      {confirm && (
        <Modal
          title={`${actionLabel(confirm.action)}: ${confirm.unit.name}`}
          onClose={() => setConfirm(null)}
          busy={busyUnit !== null}
          footer={
            <>
              <button
                disabled={busyUnit !== null}
                onClick={() => setConfirm(null)}
                className={MODAL_CANCEL_BUTTON}
              >
                {en ? "Cancel" : "Batal"}
              </button>
              <button
                disabled={busyUnit !== null}
                onClick={() => runAction(confirm.unit, confirm.action)}
                className={confirm.action === "stop" ? MODAL_DANGER_BUTTON : MODAL_PRIMARY_BUTTON}
              >
                {actionLabel(confirm.action)}
              </button>
            </>
          }
        >
          <div className="space-y-3">
            <div className="rounded-lg bg-slate-950 border border-slate-800 px-3 py-2">
              <div className="font-mono text-slate-100">{confirm.unit.name}</div>
              {confirm.unit.description && (
                <div className="text-[11px] text-slate-500">{confirm.unit.description}</div>
              )}
            </div>
            <p className="text-slate-300">{confirmText(confirm.unit, confirm.action)}</p>
            <p className="font-mono text-[11px] text-slate-500">
              systemctl {confirm.action} {confirm.unit.name}
            </p>
          </div>
        </Modal>
      )}

      {detailUnit && (
        <Modal
          title={detailUnit}
          onClose={closeDetail}
          wide
          footer={
            <>
              <button
                onClick={() => {
                  const unit = detailUnit;
                  closeDetail();
                  onOpenLogs(unit);
                }}
                className={MODAL_CANCEL_BUTTON}
              >
                <ScrollText className="inline w-3.5 h-3.5 mr-1.5 -mt-0.5" />
                {en ? "Open in Logs" : "Buka di Log"}
              </button>
              <button onClick={closeDetail} className={MODAL_PRIMARY_BUTTON}>
                {en ? "Close" : "Tutup"}
              </button>
            </>
          }
        >
          {detailError ? (
            <div className="rounded-lg bg-rose-500/10 border border-rose-500/30 px-3 py-2.5 text-rose-200">
              {detailError}
            </div>
          ) : !detail ? (
            <div className="flex items-center gap-2 py-6 justify-center text-slate-400" role="status">
              <Loader2 className="w-4 h-4 animate-spin text-blue-400" />
              {en ? "Loading..." : "Memuat..."}
            </div>
          ) : (
            <div className="space-y-3">
              {detail.unit.description && <p className="text-slate-300">{detail.unit.description}</p>}
              <dl className="grid grid-cols-2 sm:grid-cols-3 gap-2">
                {(
                  [
                    ["Status", statusBadge(detail.unit)],
                    [
                      en ? "Since" : "Sejak",
                      detail.activeSince && isUp(detail.unit)
                        ? formatDateTime(detail.activeSince, language)
                        : "—",
                    ],
                    [en ? "At boot" : "Saat boot", bootLabel(detail.unit)],
                    [en ? "Main PID" : "PID utama", detail.mainPid ?? "—"],
                    [
                      en ? "Memory" : "Memori",
                      detail.memoryBytes !== null ? formatBytes(detail.memoryBytes) : "—",
                    ],
                    [en ? "Tasks" : "Task", detail.tasks ?? "—"],
                    [en ? "Restarts" : "Restart", detail.restarts ?? "—"],
                    [en ? "Last result" : "Hasil terakhir", detail.result || "—"],
                    [
                      en ? "Started by" : "Dipicu oleh",
                      detail.triggeredBy.length > 0 ? detail.triggeredBy.join(", ") : "—",
                    ],
                  ] as [string, React.ReactNode][]
                ).map(([label, value]) => (
                  <div key={label} className="rounded-lg bg-slate-950 border border-slate-800 px-2.5 py-1.5">
                    <dt className="text-[10px] uppercase tracking-wider text-slate-500">{label}</dt>
                    <dd className="mt-0.5 text-slate-200 font-mono text-[11px] break-all">{value}</dd>
                  </div>
                ))}
              </dl>
              {detail.unitFile && (
                <p className="font-mono text-[11px] text-slate-500 break-all">{detail.unitFile}</p>
              )}
              <section>
                <h4 className="text-[11px] font-bold uppercase tracking-wider text-slate-300">
                  {en ? "Recent log lines" : "Baris log terbaru"}
                </h4>
                {detail.logs.length === 0 ? (
                  <p className="mt-1.5 text-slate-500">
                    {en
                      ? "No log lines in the last 7 days."
                      : "Tidak ada baris log dalam 7 hari terakhir."}
                  </p>
                ) : (
                  <div className="mt-1.5 max-h-64 overflow-y-auto rounded-lg bg-slate-950 border border-slate-800">
                    <LogLines entries={detail.logs} language={language} showSource={false} />
                  </div>
                )}
              </section>
            </div>
          )}
        </Modal>
      )}
    </div>
  );
};
