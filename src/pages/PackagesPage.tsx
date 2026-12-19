import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Download,
  Loader2,
  Lock,
  Package,
  PackageCheck,
  RefreshCw,
  RotateCw,
  Search,
  ShieldAlert,
  ShieldCheck,
  Terminal,
  Trash2,
  XCircle,
} from "lucide-react";
import { api } from "../api";
import {
  Modal,
  MODAL_CANCEL_BUTTON,
  MODAL_DANGER_BUTTON,
  MODAL_PRIMARY_BUTTON,
} from "../components/Modal";
import type {
  AppLanguage,
  InstalledOverview,
  JobView,
  PackageAction,
  PackagePlan,
  ToastFn,
  UpdatesOverview,
} from "../types";
import { formatBytes, formatCount, formatDateTime, formatTimeAgo } from "../utils/format";

interface PackagesPageProps {
  language: AppLanguage;
  isVisible: boolean;
  onToast: ToastFn;
}

type PackagesTab = "updates" | "installed";
type InstalledSort = "name" | "size";

/** An operation the administrator is asked to confirm. `plan` is null while APT simulates it. */
interface PendingOperation {
  action: PackageAction;
  packages: string[];
  plan: PackagePlan | null;
  error: string | null;
}

const JOB_POLL_MS = 1000;
/** Rows added to the installed table per "show more"; keeps the DOM small on big servers. */
const INSTALLED_PAGE = 200;
/** Output lines kept in the browser; the server keeps the same amount. */
const MAX_OUTPUT_LINES = 4000;

const CARD = "rounded-xl bg-slate-900 border border-slate-800";
const BUTTON =
  "inline-flex items-center justify-center gap-1.5 px-3 py-2 rounded-xl text-xs font-semibold border transition cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed";
const BUTTON_NEUTRAL = `${BUTTON} bg-slate-900 hover:bg-slate-800 text-slate-200 border-slate-800`;
const BUTTON_PRIMARY = `${BUTTON} bg-blue-600 hover:bg-blue-500 text-white border-blue-500`;
const ROW_BUTTON =
  "inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-[11px] font-semibold border cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed";
const TH = "py-2.5 px-3 font-semibold";

export const PackagesPage: React.FC<PackagesPageProps> = ({ language, isVisible, onToast }) => {
  const en = language === "en";

  const [tab, setTab] = useState<PackagesTab>("updates");
  const [updates, setUpdates] = useState<UpdatesOverview | null>(null);
  const [updatesLoading, setUpdatesLoading] = useState(false);
  const [installed, setInstalled] = useState<InstalledOverview | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);

  const [job, setJob] = useState<JobView | null>(null);
  const [showOutput, setShowOutput] = useState(true);
  const [pending, setPending] = useState<PendingOperation | null>(null);
  const [starting, setStarting] = useState(false);

  const [search, setSearch] = useState("");
  const [manualOnly, setManualOnly] = useState(false);
  const [sort, setSort] = useState<InstalledSort>("name");
  const [visibleRows, setVisibleRows] = useState(INSTALLED_PAGE);

  const outputRef = useRef<HTMLPreElement>(null);
  const jobPanelRef = useRef<HTMLDivElement>(null);
  /** Identifies the newest plan request, so a slow answer for a closed dialog is ignored. */
  const planRequestRef = useRef(0);

  const loadUpdates = useCallback(async () => {
    setUpdatesLoading(true);
    try {
      setUpdates(await api.getPackageUpdates());
      setLoadError(null);
    } catch (err) {
      setLoadError(String(err));
    } finally {
      setUpdatesLoading(false);
    }
  }, []);

  const loadInstalled = useCallback(async () => {
    try {
      setInstalled(await api.getInstalledPackages());
    } catch (err) {
      setLoadError(String(err));
    }
  }, []);

  // First load, and pick up a job that is already running (started in another tab or before
  // a page reload).
  useEffect(() => {
    let active = true;
    loadInstalled();
    loadUpdates();
    api
      .getLatestJob()
      .then((latest) => {
        if (active && latest) setJob((prev) => prev ?? latest);
      })
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, [loadInstalled, loadUpdates]);

  const jobId = job?.id;
  const jobRunning = job?.status === "running";
  const nextLineRef = useRef(0);
  nextLineRef.current = job?.nextLine ?? 0;

  useEffect(() => {
    if (!jobId || !jobRunning || !isVisible) return;
    let active = true;
    let inFlight = false;
    const poll = async () => {
      if (inFlight) return;
      inFlight = true;
      try {
        const next = await api.getJob(jobId, nextLineRef.current);
        if (!active) return;
        setJob((prev) => {
          if (!prev || prev.id !== next.id) return prev;
          const lines = [...prev.lines, ...next.lines].slice(-MAX_OUTPUT_LINES);
          return { ...next, lines, truncated: prev.truncated || next.truncated };
        });
        if (next.status !== "running") {
          onToast(
            next.status === "succeeded" ? "success" : "error",
            next.status === "succeeded"
              ? en
                ? "Package operation finished."
                : "Operasi paket selesai."
              : en
              ? `Package operation failed (exit code ${next.exitCode ?? "?"}).`
              : `Operasi paket gagal (kode keluar ${next.exitCode ?? "?"}).`
          );
          loadInstalled();
          loadUpdates();
        }
      } catch {
        // Network hiccup or a server restart in the middle of an upgrade: the next poll retries.
      } finally {
        inFlight = false;
      }
    };
    const timer = window.setInterval(poll, JOB_POLL_MS);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, [jobId, jobRunning, isVisible, en, onToast, loadInstalled, loadUpdates]);

  // Follow the output while the administrator has not scrolled up to read something.
  const lineCount = job?.lines.length ?? 0;
  const stickToBottomRef = useRef(true);
  useEffect(() => {
    const el = outputRef.current;
    if (el && stickToBottomRef.current) el.scrollTop = el.scrollHeight;
  }, [lineCount, showOutput]);

  const supported = installed?.supported ?? updates?.supported ?? true;
  const canManage = installed?.canManage ?? updates?.canManage ?? false;
  const actionsDisabled = !canManage || jobRunning || starting;
  const disabledReason = !canManage
    ? en
      ? "The server does not run as root"
      : "Server tidak berjalan sebagai root"
    : jobRunning
    ? en
      ? "Another package operation is running"
      : "Operasi paket lain sedang berjalan"
    : undefined;

  const startJob = async (action: PackageAction, packages: string[], removals: string[]) => {
    setStarting(true);
    try {
      const started = await api.runPackages(action, packages, removals);
      stickToBottomRef.current = true;
      setJob(started);
      setShowOutput(true);
      setPending(null);
      window.setTimeout(
        () => jobPanelRef.current?.scrollIntoView({ behavior: "smooth", block: "nearest" }),
        50
      );
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setStarting(false);
    }
  };

  /** Opens the confirmation dialog and asks the server to simulate the operation. */
  const requestOperation = async (action: PackageAction, packages: string[] = []) => {
    const requestId = ++planRequestRef.current;
    setPending({ action, packages, plan: null, error: null });
    try {
      const plan = await api.planPackages(action, packages);
      if (planRequestRef.current !== requestId) return;
      setPending({ action, packages, plan, error: null });
    } catch (err) {
      if (planRequestRef.current !== requestId) return;
      setPending({ action, packages, plan: null, error: String(err) });
    }
  };

  const closePending = () => {
    planRequestRef.current += 1;
    setPending(null);
  };

  const filteredInstalled = useMemo(() => {
    const list = installed?.packages ?? [];
    const query = search.trim().toLowerCase();
    const rows = list.filter(
      (p) =>
        (!manualOnly || p.isManual) &&
        (!query || p.name.toLowerCase().includes(query) || p.summary.toLowerCase().includes(query))
    );
    if (sort === "size") return [...rows].sort((a, b) => b.sizeBytes - a.sizeBytes);
    return rows;
  }, [installed, search, manualOnly, sort]);

  useEffect(() => setVisibleRows(INSTALLED_PAGE), [search, manualOnly, sort]);

  const upgradeCount = updates?.upgrades.length ?? 0;
  const securityCount = updates?.securityCount ?? 0;

  const tabButton = (id: PackagesTab, label: string, count: number | null) => (
    <button
      onClick={() => setTab(id)}
      aria-pressed={tab === id}
      className={`flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold cursor-pointer ${
        tab === id ? "bg-cyan-500/20 text-cyan-300" : "text-slate-400 hover:text-slate-200"
      }`}
    >
      {label}
      {count !== null && (
        <span className="px-1.5 rounded-md bg-slate-950/70 font-mono text-[10px]">
          {formatCount(count, language)}
        </span>
      )}
    </button>
  );

  // ----- Confirmation dialog content -----
  const pendingTitle = (op: PendingOperation): string => {
    const names = op.packages.join(", ");
    switch (op.action) {
      case "upgradeAll":
        return en ? "Upgrade all packages?" : "Perbarui semua paket?";
      case "upgrade":
        return en ? `Upgrade ${names}?` : `Perbarui ${names}?`;
      case "remove":
        return en ? `Remove ${names}?` : `Hapus ${names}?`;
      case "autoremove":
        return en ? "Remove unused packages?" : "Hapus paket yang tidak terpakai?";
      default:
        return en ? "Download package lists?" : "Unduh daftar paket?";
    }
  };

  const planIsEmpty = (plan: PackagePlan) =>
    plan.upgrades.length === 0 && plan.installs.length === 0 && plan.removals.length === 0;

  const planBody = (op: PendingOperation) => {
    if (op.error) {
      return (
        <div className="rounded-lg bg-rose-500/10 border border-rose-500/30 px-3 py-2.5 text-rose-200">
          {op.error}
        </div>
      );
    }
    const plan = op.plan;
    if (!plan) {
      return (
        <div className="flex items-center gap-2 py-6 justify-center text-slate-400" role="status">
          <Loader2 className="w-4 h-4 animate-spin text-blue-400" />
          {en ? "APT is working out what would change..." : "APT sedang menghitung perubahannya..."}
        </div>
      );
    }
    const extraRemovals =
      op.action === "remove" ? plan.removals.filter((r) => !op.packages.includes(r.name)) : [];
    return (
      <div className="space-y-3">
        <div className="rounded-lg bg-slate-950 border border-slate-800 px-3 py-2 font-mono text-[11px] text-slate-300 break-all">
          {plan.command}
        </div>

        {plan.error && (
          <div className="rounded-lg bg-rose-500/10 border border-rose-500/30 px-3 py-2.5 text-rose-200">
            <strong className="font-semibold">
              {en ? "APT cannot do this:" : "APT tidak dapat melakukannya:"}
            </strong>{" "}
            {plan.error}
          </div>
        )}

        {plan.blocked.length > 0 && (
          <div className="rounded-lg bg-rose-500/10 border border-rose-500/30 px-3 py-2.5 text-rose-200">
            <strong className="font-semibold">
              {en
                ? "Refused: this would remove packages the server needs to boot or stay reachable:"
                : "Ditolak: ini akan menghapus paket yang dibutuhkan server untuk boot atau tetap dapat diakses:"}
            </strong>{" "}
            <span className="font-mono">{plan.blocked.join(", ")}</span>
          </div>
        )}

        {!plan.error && planIsEmpty(plan) && (
          <p className="text-slate-300">{en ? "There is nothing to do." : "Tidak ada yang perlu dilakukan."}</p>
        )}

        {plan.removals.length > 0 && (
          <section>
            <h4 className="text-[11px] font-bold uppercase tracking-wider text-rose-300">
              {en ? "Will be removed" : "Akan dihapus"} ({plan.removals.length}) ·{" "}
              {en ? "frees" : "membebaskan"} {formatBytes(plan.freedBytes)}
            </h4>
            {extraRemovals.length > 0 && (
              <p className="mt-1 text-amber-200">
                {en
                  ? `${
                      extraRemovals.length === 1
                        ? "1 more package depends"
                        : `${extraRemovals.length} more packages depend`
                    } on it and will be removed too.`
                  : `${extraRemovals.length} paket lain bergantung padanya dan ikut dihapus.`}
              </p>
            )}
            <ul className="mt-1.5 max-h-44 overflow-y-auto rounded-lg bg-slate-950 border border-slate-800 divide-y divide-slate-800/60">
              {plan.removals.map((r) => (
                <li key={r.name} className="flex items-center justify-between gap-3 px-3 py-1.5">
                  <span className="font-mono text-slate-100 truncate">
                    {r.name}
                    {r.isProtected && <Lock className="inline w-3 h-3 ml-1.5 text-rose-400" />}
                  </span>
                  <span className="shrink-0 font-mono text-[11px] text-slate-500">
                    {r.version} · {formatBytes(r.sizeBytes)}
                  </span>
                </li>
              ))}
            </ul>
          </section>
        )}

        {plan.upgrades.length > 0 && (
          <section>
            <h4 className="text-[11px] font-bold uppercase tracking-wider text-slate-300">
              {en ? "Will be upgraded" : "Akan diperbarui"} ({plan.upgrades.length})
            </h4>
            <ul className="mt-1.5 max-h-44 overflow-y-auto rounded-lg bg-slate-950 border border-slate-800 divide-y divide-slate-800/60">
              {plan.upgrades.map((u) => (
                <li key={u.name} className="flex items-center justify-between gap-3 px-3 py-1.5">
                  <span className="font-mono text-slate-100 truncate">{u.name}</span>
                  <span className="shrink-0 font-mono text-[11px] text-slate-500 truncate max-w-[60%]">
                    {u.fromVersion} → <span className="text-emerald-300">{u.toVersion}</span>
                  </span>
                </li>
              ))}
            </ul>
          </section>
        )}

        {plan.installs.length > 0 && (
          <section>
            <h4 className="text-[11px] font-bold uppercase tracking-wider text-slate-300">
              {en ? "Will be newly installed" : "Akan dipasang baru"} ({plan.installs.length})
            </h4>
            <ul className="mt-1.5 max-h-32 overflow-y-auto rounded-lg bg-slate-950 border border-slate-800 divide-y divide-slate-800/60">
              {plan.installs.map((u) => (
                <li key={u.name} className="flex items-center justify-between gap-3 px-3 py-1.5">
                  <span className="font-mono text-slate-100 truncate">{u.name}</span>
                  <span className="shrink-0 font-mono text-[11px] text-emerald-300">
                    {u.toVersion}
                  </span>
                </li>
              ))}
            </ul>
          </section>
        )}

        {(op.action === "upgradeAll" || op.action === "upgrade") && !planIsEmpty(plan) && (
          <p className="text-slate-500">
            {en
              ? "Services can restart while their package is upgraded. Configuration files you changed are kept."
              : "Layanan dapat dimulai ulang saat paketnya diperbarui. Berkas konfigurasi yang Anda ubah tetap dipertahankan."}
          </p>
        )}
        {op.action === "remove" && plan.removals.length > 0 && (
          <p className="text-slate-500">
            {en
              ? "Configuration files stay on disk (apt-get remove, not purge), so installing the package again restores the setup."
              : "Berkas konfigurasi tetap di disk (apt-get remove, bukan purge), sehingga memasang ulang paket akan memulihkan pengaturannya."}
          </p>
        )}
      </div>
    );
  };

  const pendingCanRun =
    !!pending?.plan &&
    !pending.plan.error &&
    pending.plan.blocked.length === 0 &&
    !planIsEmpty(pending.plan);
  const pendingIsRemoval = (pending?.plan?.removals.length ?? 0) > 0;

  // ----- Render -----
  if (!supported) {
    return (
      <div className="space-y-3.5 pb-6">
        <h2 className="text-lg font-bold text-slate-50 tracking-tight">{en ? "Packages" : "Paket"}</h2>
        <div className={`${CARD} px-4 py-10 text-center`}>
          <Package className="w-8 h-8 mx-auto text-slate-600" />
          <p className="mt-3 text-sm font-semibold text-slate-200">
            {en ? "APT was not found on this server" : "APT tidak ditemukan di server ini"}
          </p>
          <p className="mt-1 text-xs text-slate-500">
            {en
              ? "Package management works on Debian and Ubuntu."
              : "Manajemen paket berfungsi di Debian dan Ubuntu."}
          </p>
        </div>
      </div>
    );
  }

  return (
    <div className="space-y-3.5 pb-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="min-w-0">
          <h2 className="text-lg font-bold text-slate-50 tracking-tight">{en ? "Packages" : "Paket"}</h2>
          <p className="text-xs text-slate-400 mt-0.5">
            {installed
              ? en
                ? `${formatCount(installed.packages.length, language)} installed · ${formatBytes(installed.totalBytes)}`
                : `${formatCount(installed.packages.length, language)} terpasang · ${formatBytes(installed.totalBytes)}`
              : en
              ? "Loading packages..."
              : "Memuat paket..."}
            {updates && (
              <>
                {" · "}
                {updates.lastRefresh
                  ? `${en ? "lists checked" : "daftar diperiksa"} ${formatTimeAgo(updates.lastRefresh, language)}`
                  : en
                  ? "lists never downloaded"
                  : "daftar belum pernah diunduh"}
              </>
            )}
          </p>
        </div>
        <button
          onClick={() => startJob("refresh", [], [])}
          disabled={actionsDisabled}
          title={disabledReason ?? "apt-get update"}
          className={BUTTON_NEUTRAL}
        >
          <RefreshCw className="w-3.5 h-3.5" />
          {en ? "Check for updates" : "Periksa pembaruan"}
        </button>
      </div>

      {(installed || updates) && !canManage && (
        <div className="flex items-start gap-2 rounded-xl bg-amber-500/10 border border-amber-500/30 px-3.5 py-2.5 text-xs text-amber-200">
          <ShieldAlert className="w-4 h-4 shrink-0 mt-0.5 text-amber-400" />
          <span>
            {en
              ? "The server does not run as root: packages are listed, but cannot be upgraded or removed."
              : "Server tidak berjalan sebagai root: paket ditampilkan, tetapi tidak dapat diperbarui atau dihapus."}
          </span>
        </div>
      )}

      {updates?.rebootRequired && (
        <div className="flex items-start gap-2 rounded-xl bg-amber-500/10 border border-amber-500/30 px-3.5 py-2.5 text-xs text-amber-200">
          <RotateCw className="w-4 h-4 shrink-0 mt-0.5 text-amber-400" />
          <span>
            <strong className="font-semibold">
              {en ? "Restart required." : "Perlu restart."}
            </strong>{" "}
            {en
              ? "Installed updates take effect after the server is restarted"
              : "Pembaruan yang terpasang baru berlaku setelah server di-restart"}
            {updates.rebootPackages.length > 0 && (
              <span className="font-mono"> ({updates.rebootPackages.slice(0, 4).join(", ")}
                {updates.rebootPackages.length > 4 ? ", …" : ""})</span>
            )}
            .
          </span>
        </div>
      )}

      {(loadError || updates?.error) && (
        <div className="flex items-start gap-2 rounded-xl bg-rose-500/10 border border-rose-500/30 px-3.5 py-2.5 text-xs text-rose-200">
          <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5 text-rose-400" />
          <span className="break-words min-w-0">{loadError || updates?.error}</span>
        </div>
      )}

      {job && (
        <div ref={jobPanelRef} className={`${CARD} overflow-hidden`}>
          <div className="px-4 py-2.5 flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2.5 min-w-0" role="status">
              {job.status === "running" ? (
                <Loader2 className="w-4 h-4 shrink-0 animate-spin text-blue-400" />
              ) : job.status === "succeeded" ? (
                <CheckCircle2 className="w-4 h-4 shrink-0 text-emerald-400" />
              ) : (
                <XCircle className="w-4 h-4 shrink-0 text-rose-400" />
              )}
              <div className="min-w-0">
                <div className="text-xs font-semibold text-slate-100">
                  {job.status === "running"
                    ? en
                      ? "Running"
                      : "Berjalan"
                    : job.status === "succeeded"
                    ? en
                      ? "Finished"
                      : "Selesai"
                    : en
                    ? `Failed (exit code ${job.exitCode ?? "?"})`
                    : `Gagal (kode keluar ${job.exitCode ?? "?"})`}
                  <span className="font-normal text-slate-500">
                    {" · "}
                    {formatDateTime(job.startedAt, language)} · {job.startedBy}
                  </span>
                </div>
                <div className="font-mono text-[11px] text-slate-400 truncate" title={job.title}>
                  <Terminal className="inline w-3 h-3 mr-1 -mt-0.5" />
                  {job.title}
                </div>
              </div>
            </div>
            <button
              onClick={() => setShowOutput((prev) => !prev)}
              aria-expanded={showOutput}
              className="inline-flex items-center gap-1 px-2 py-1 rounded-lg text-[11px] font-medium text-slate-400 hover:text-slate-100 hover:bg-slate-800 cursor-pointer"
            >
              {showOutput ? <ChevronUp className="w-3.5 h-3.5" /> : <ChevronDown className="w-3.5 h-3.5" />}
              {en ? "Output" : "Keluaran"}
            </button>
          </div>
          {showOutput && (
            <pre
              ref={outputRef}
              onScroll={(e) => {
                const el = e.currentTarget;
                stickToBottomRef.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
              }}
              tabIndex={0}
              aria-label={en ? "Command output" : "Keluaran perintah"}
              className="max-h-64 overflow-auto border-t border-slate-800 bg-slate-950 px-4 py-3 font-mono text-[11px] leading-relaxed text-slate-300 whitespace-pre-wrap break-words"
            >
              {job.truncated && (en ? "[earlier output was dropped]\n" : "[keluaran awal dibuang]\n")}
              {job.lines.length > 0
                ? job.lines.join("\n")
                : job.status === "running"
                ? en
                  ? "Waiting for output..."
                  : "Menunggu keluaran..."
                : en
                ? "(no output)"
                : "(tanpa keluaran)"}
            </pre>
          )}
        </div>
      )}

      <div className="flex flex-wrap items-center justify-between gap-2.5">
        <div className="inline-flex rounded-xl bg-slate-900 border border-slate-800 p-0.5">
          {tabButton("updates", en ? "Updates" : "Pembaruan", updates ? upgradeCount : null)}
          {tabButton(
            "installed",
            en ? "Installed" : "Terpasang",
            installed ? installed.packages.length : null
          )}
        </div>
        {tab === "updates" && upgradeCount > 0 && (
          <div className="flex flex-wrap items-center gap-2.5">
            {securityCount > 0 && (
              <span className="inline-flex items-center gap-1 px-2 py-1 rounded-lg bg-rose-500/10 border border-rose-500/30 text-[11px] font-semibold text-rose-300">
                <ShieldAlert className="w-3.5 h-3.5" />
                {formatCount(securityCount, language)} {en ? "security" : "keamanan"}
              </span>
            )}
            <button
              onClick={() => requestOperation("upgradeAll")}
              disabled={actionsDisabled}
              title={disabledReason}
              className={BUTTON_PRIMARY}
            >
              <Download className="w-3.5 h-3.5" />
              {en ? `Upgrade all (${upgradeCount})` : `Perbarui semua (${upgradeCount})`}
            </button>
          </div>
        )}
        {tab === "installed" && (
          <div className="flex flex-wrap items-center gap-2">
            <div className="relative">
              <Search className="w-3.5 h-3.5 text-slate-500 absolute left-2.5 top-1/2 -translate-y-1/2" />
              <input
                type="search"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder={en ? "Search packages" : "Cari paket"}
                aria-label={en ? "Search packages" : "Cari paket"}
                className="w-52 bg-slate-900 border border-slate-800 focus:border-blue-500 rounded-xl pl-8 pr-3 py-1.5 text-xs text-slate-100 placeholder-slate-600 outline-none"
              />
            </div>
            <label className="inline-flex items-center gap-1.5 text-[11px] text-slate-300 cursor-pointer">
              <input
                type="checkbox"
                checked={manualOnly}
                onChange={(e) => setManualOnly(e.target.checked)}
                className="accent-cyan-500"
              />
              {en ? "Hide dependencies" : "Sembunyikan dependensi"}
            </label>
            <select
              value={sort}
              onChange={(e) => setSort(e.target.value as InstalledSort)}
              aria-label={en ? "Sort by" : "Urutkan"}
              className="bg-slate-900 border border-slate-800 rounded-xl px-2.5 py-1.5 text-xs text-slate-200 outline-none cursor-pointer"
            >
              <option value="name">{en ? "Sort: name" : "Urut: nama"}</option>
              <option value="size">{en ? "Sort: size" : "Urut: ukuran"}</option>
            </select>
          </div>
        )}
      </div>

      {tab === "updates" && (
        <>
          <div className={`${CARD} overflow-hidden`}>
            {!updates ? (
              <div className="px-4 py-10 flex items-center justify-center gap-2 text-xs text-slate-500">
                <Loader2 className="w-4 h-4 animate-spin" />
                {en ? "Checking for available updates..." : "Memeriksa pembaruan yang tersedia..."}
              </div>
            ) : upgradeCount === 0 ? (
              <div className="px-4 py-10 text-center">
                <PackageCheck className="w-8 h-8 mx-auto text-emerald-400" />
                <p className="mt-3 text-sm font-semibold text-slate-200">
                  {en ? "All packages are up to date" : "Semua paket sudah terbaru"}
                </p>
                <p className="mt-1 text-xs text-slate-500">
                  {updates.lastRefresh
                    ? en
                      ? `Package lists were downloaded ${formatTimeAgo(updates.lastRefresh, language)}. "Check for updates" downloads them again.`
                      : `Daftar paket diunduh ${formatTimeAgo(updates.lastRefresh, language)}. "Periksa pembaruan" mengunduhnya lagi.`
                    : en
                    ? 'The package lists were never downloaded. Run "Check for updates" first.'
                    : 'Daftar paket belum pernah diunduh. Jalankan "Periksa pembaruan" terlebih dahulu.'}
                </p>
              </div>
            ) : (
              <div className={`overflow-x-auto ${updatesLoading ? "opacity-60" : ""}`}>
                <table className="w-full min-w-[640px] text-left border-collapse text-xs">
                  <thead className="bg-slate-950/95 border-b border-slate-800 text-slate-400 uppercase tracking-wider text-[11px]">
                    <tr>
                      <th className={`${TH} pl-4`}>{en ? "Package" : "Paket"}</th>
                      <th className={TH}>{en ? "Installed" : "Terpasang"}</th>
                      <th className={TH}>{en ? "Available" : "Tersedia"}</th>
                      <th className={`${TH} pr-4 text-right`}>{en ? "Action" : "Aksi"}</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-slate-800/60">
                    {updates.upgrades.map((u) => (
                      <tr key={u.name} className="hover:bg-slate-800/45">
                        <td className="py-2 px-3 pl-4">
                          <span className="font-mono font-semibold text-slate-100">{u.name}</span>
                          {u.isSecurity && (
                            <span className="ml-2 inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-rose-500/15 text-rose-300 text-[10px] font-semibold align-middle">
                              <ShieldAlert className="w-3 h-3" />
                              {en ? "security" : "keamanan"}
                            </span>
                          )}
                        </td>
                        <td className="py-2 px-3 font-mono text-slate-400">{u.fromVersion ?? "—"}</td>
                        <td className="py-2 px-3 font-mono text-emerald-300">
                          <ArrowRight className="inline w-3 h-3 mr-1 text-slate-600" />
                          {u.toVersion}
                        </td>
                        <td className="py-2 px-3 pr-4 text-right">
                          <button
                            onClick={() => requestOperation("upgrade", [u.name])}
                            disabled={actionsDisabled}
                            title={disabledReason}
                            aria-label={en ? `Upgrade ${u.name}` : `Perbarui ${u.name}`}
                            className={`${ROW_BUTTON} bg-blue-500/10 hover:bg-blue-500/20 text-blue-300 border-blue-500/30`}
                          >
                            <Download className="w-3 h-3" />
                            {en ? "Upgrade" : "Perbarui"}
                          </button>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </div>

          {updates && updates.autoremovable.length > 0 && (
            <div className={`${CARD} px-4 py-3 flex flex-wrap items-center justify-between gap-3`}>
              <div className="min-w-0 flex-1">
                <div className="text-xs font-semibold text-slate-100">
                  {en
                    ? `${
                        updates.autoremovable.length === 1
                          ? "1 package is"
                          : `${updates.autoremovable.length} packages are`
                      } no longer needed · ${formatBytes(updates.autoremovableBytes)}`
                    : `${updates.autoremovable.length} paket tidak lagi diperlukan · ${formatBytes(updates.autoremovableBytes)}`}
                </div>
                <p
                  className="text-[11px] font-mono text-slate-500 mt-0.5 truncate"
                  title={updates.autoremovable.map((p) => p.name).join(", ")}
                >
                  {updates.autoremovable
                    .slice(0, 8)
                    .map((p) => p.name)
                    .join(", ")}
                  {updates.autoremovable.length > 8 ? ", …" : ""}
                </p>
              </div>
              <button
                onClick={() => requestOperation("autoremove")}
                disabled={actionsDisabled}
                title={disabledReason ?? "apt-get autoremove"}
                className={BUTTON_NEUTRAL}
              >
                <Trash2 className="w-3.5 h-3.5" />
                {en ? "Remove unused" : "Hapus yang tidak terpakai"}
              </button>
            </div>
          )}
        </>
      )}

      {tab === "installed" && (
        <div className={`${CARD} overflow-hidden`}>
          {!installed ? (
            <div className="px-4 py-10 flex items-center justify-center gap-2 text-xs text-slate-500">
              <Loader2 className="w-4 h-4 animate-spin" />
              {en ? "Loading packages..." : "Memuat paket..."}
            </div>
          ) : filteredInstalled.length === 0 ? (
            <div className="px-4 py-10 text-center text-xs text-slate-500">
              {en ? "No package matches the filter." : "Tidak ada paket yang cocok dengan filter."}
            </div>
          ) : (
            <>
              <div className="overflow-x-auto">
                <table className="w-full min-w-[760px] text-left border-collapse text-xs">
                  <thead className="bg-slate-950/95 border-b border-slate-800 text-slate-400 uppercase tracking-wider text-[11px]">
                    <tr>
                      <th className={`${TH} pl-4`}>{en ? "Package" : "Paket"}</th>
                      <th className={TH}>{en ? "Version" : "Versi"}</th>
                      <th className={`${TH} text-right`}>{en ? "Size" : "Ukuran"}</th>
                      <th className={TH}>{en ? "Installed as" : "Dipasang sebagai"}</th>
                      <th className={`${TH} pr-4 text-right`}>{en ? "Action" : "Aksi"}</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-slate-800/60">
                    {filteredInstalled.slice(0, visibleRows).map((p) => (
                      <tr key={p.name} className="hover:bg-slate-800/45">
                        <td className="py-2 px-3 pl-4 max-w-[340px]">
                          <div className="font-mono font-semibold text-slate-100 truncate">
                            {p.name}
                          </div>
                          <div className="text-[11px] text-slate-500 truncate" title={p.summary}>
                            {p.summary}
                          </div>
                        </td>
                        <td className="py-2 px-3 font-mono text-slate-400 max-w-[200px] truncate" title={p.version}>
                          {p.version}
                        </td>
                        <td className="py-2 px-3 font-mono text-slate-300 text-right whitespace-nowrap">
                          {formatBytes(p.sizeBytes)}
                        </td>
                        <td className="py-2 px-3 text-slate-400">
                          {p.isManual
                            ? en
                              ? "on request"
                              : "atas permintaan"
                            : en
                            ? "dependency"
                            : "dependensi"}
                        </td>
                        <td className="py-2 px-3 pr-4 text-right">
                          {p.isProtected ? (
                            <span
                              title={
                                en
                                  ? "Protected: the server needs it to boot or stay reachable"
                                  : "Dilindungi: server membutuhkannya untuk boot atau tetap dapat diakses"
                              }
                              className="inline-flex items-center gap-1 px-2.5 py-1 text-[11px] font-semibold text-slate-500"
                            >
                              <ShieldCheck className="w-3 h-3" />
                              {en ? "protected" : "dilindungi"}
                            </span>
                          ) : (
                            <button
                              onClick={() => requestOperation("remove", [p.name])}
                              disabled={actionsDisabled}
                              title={disabledReason}
                              aria-label={en ? `Remove ${p.name}` : `Hapus ${p.name}`}
                              className={`${ROW_BUTTON} bg-rose-500/10 hover:bg-rose-500/20 text-rose-300 border-rose-500/30`}
                            >
                              <Trash2 className="w-3 h-3" />
                              {en ? "Remove" : "Hapus"}
                            </button>
                          )}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
              <div className="px-4 py-2.5 border-t border-slate-800 flex items-center justify-between gap-3 text-[11px] text-slate-500">
                <span>
                  {en
                    ? `Showing ${formatCount(Math.min(visibleRows, filteredInstalled.length), language)} of ${formatCount(filteredInstalled.length, language)}`
                    : `Menampilkan ${formatCount(Math.min(visibleRows, filteredInstalled.length), language)} dari ${formatCount(filteredInstalled.length, language)}`}
                </span>
                {filteredInstalled.length > visibleRows && (
                  <button
                    onClick={() => setVisibleRows((prev) => prev + INSTALLED_PAGE)}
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

      {pending && (
        <Modal
          title={pendingTitle(pending)}
          onClose={closePending}
          busy={starting}
          wide
          footer={
            <>
              <button disabled={starting} onClick={closePending} className={MODAL_CANCEL_BUTTON}>
                {pendingCanRun ? (en ? "Cancel" : "Batal") : en ? "Close" : "Tutup"}
              </button>
              {pendingCanRun && pending.plan && (
                <button
                  disabled={starting || jobRunning}
                  onClick={() =>
                    startJob(
                      pending.action,
                      pending.packages,
                      (pending.plan as PackagePlan).removals.map((r) => r.name)
                    )
                  }
                  className={pendingIsRemoval ? MODAL_DANGER_BUTTON : MODAL_PRIMARY_BUTTON}
                >
                  {pending.action === "remove" || pending.action === "autoremove"
                    ? en
                      ? `Remove ${pending.plan.removals.length} package${pending.plan.removals.length === 1 ? "" : "s"}`
                      : `Hapus ${pending.plan.removals.length} paket`
                    : en
                    ? "Start upgrade"
                    : "Mulai pembaruan"}
                </button>
              )}
            </>
          }
        >
          {planBody(pending)}
        </Modal>
      )}
    </div>
  );
};
