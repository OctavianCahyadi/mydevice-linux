import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Brush,
  CheckCircle2,
  ChevronRight,
  CornerLeftUp,
  File as FileIcon,
  Folder,
  HardDrive,
  Link2,
  Loader2,
  Lock,
  PieChart,
  RefreshCw,
  Search,
  ShieldAlert,
  Trash2,
  X,
} from "lucide-react";
import { api } from "../api";
import { Modal, MODAL_CANCEL_BUTTON, MODAL_DANGER_BUTTON } from "../components/Modal";
import type {
  AppLanguage,
  CleanResult,
  CleanerCategory,
  CleanerCategoryId,
  CleanerScan,
  DiskEntry,
  LargeFile,
  ScanView,
  StorageAnalysis,
  StorageEntry,
  ToastFn,
} from "../types";
import { formatBytes, formatCount, formatDateTime, formatQuantity } from "../utils/format";

interface StoragePageProps {
  language: AppLanguage;
  /** Mounted partitions from the live snapshot, offered as scan shortcuts. */
  disks: DiskEntry[];
  isRoot: boolean;
  onToast: ToastFn;
}

type StorageTab = "analyzer" | "cleaner";

const SCAN_POLL_MS = 400;
const COMMON_DIRS = ["/var", "/var/log", "/home", "/opt", "/srv", "/tmp"];

const CARD = "rounded-xl bg-slate-900 border border-slate-800";
const BUTTON =
  "inline-flex items-center justify-center gap-1.5 px-3 py-2 rounded-xl text-xs font-semibold border transition cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed";
const BUTTON_NEUTRAL = `${BUTTON} bg-slate-900 hover:bg-slate-800 text-slate-200 border-slate-800`;
const BUTTON_PRIMARY = `${BUTTON} bg-blue-600 hover:bg-blue-500 text-white border-blue-500`;

interface CategoryText {
  title: string;
  description: string;
}

function categoryText(id: CleanerCategoryId, en: boolean, days: number): CategoryText {
  switch (id) {
    case "apt-cache":
      return en
        ? {
            title: "APT package cache",
            description:
              "Downloaded .deb files of packages that are already installed. APT downloads them again if it ever needs them.",
          }
        : {
            title: "Cache paket APT",
            description:
              "Berkas .deb unduhan dari paket yang sudah terpasang. APT akan mengunduhnya lagi jika diperlukan.",
          };
    case "journal":
      return en
        ? {
            title: "Old system journal",
            description: `systemd journal entries older than ${days} days (journalctl --vacuum-time). Recent entries are kept.`,
          }
        : {
            title: "Jurnal sistem lama",
            description: `Entri jurnal systemd yang lebih tua dari ${days} hari (journalctl --vacuum-time). Entri terbaru tetap disimpan.`,
          };
    case "tmp":
      return en
        ? {
            title: "Stale temporary files",
            description: `Files in /tmp and /var/tmp that nothing has touched for ${days} days. Sockets and directories of running services are kept.`,
          }
        : {
            title: "Berkas sementara usang",
            description: `Berkas di /tmp dan /var/tmp yang tidak disentuh selama ${days} hari. Socket dan direktori layanan yang berjalan tetap disimpan.`,
          };
    case "rotated-logs":
      return en
        ? {
            title: "Old rotated logs",
            description: `Compressed or numbered log copies in /var/log older than ${days} days (syslog.2.gz, access.log.5). Current logs are kept.`,
          }
        : {
            title: "Log rotasi lama",
            description: `Salinan log terkompresi atau bernomor di /var/log yang lebih tua dari ${days} hari (syslog.2.gz, access.log.5). Log aktif tetap disimpan.`,
          };
    case "crash":
      return en
        ? {
            title: "Crash reports and core dumps",
            description:
              "Files written when a program crashed. Only useful if you still want to debug that crash.",
          }
        : {
            title: "Laporan crash dan core dump",
            description:
              "Berkas yang ditulis saat sebuah program crash. Hanya berguna jika Anda masih ingin men-debug crash tersebut.",
          };
    case "dev-caches":
      return en
        ? {
            title: "Developer package caches",
            description:
              "Download and build caches of pip, uv, Poetry, npm, yarn, pnpm, Go and Composer in home directories. Rebuilt on demand; the next install is slower.",
          }
        : {
            title: "Cache paket developer",
            description:
              "Cache unduhan dan build dari pip, uv, Poetry, npm, yarn, pnpm, Go dan Composer di direktori home. Dibuat ulang saat diperlukan; instalasi berikutnya lebih lambat.",
          };
  }
}

function entryIcon(kind: StorageEntry["kind"]) {
  switch (kind) {
    case "dir":
      return <Folder className="w-3.5 h-3.5 text-blue-400 shrink-0" />;
    case "mount":
      return <HardDrive className="w-3.5 h-3.5 text-violet-400 shrink-0" />;
    case "symlink":
      return <Link2 className="w-3.5 h-3.5 text-slate-500 shrink-0" />;
    default:
      return <FileIcon className="w-3.5 h-3.5 text-slate-500 shrink-0" />;
  }
}

/** "/var/log/nginx" → [["/", "/"], ["var", "/var"], ["log", "/var/log"], ["nginx", "/var/log/nginx"]] */
function breadcrumb(path: string): [string, string][] {
  const parts = path.split("/").filter(Boolean);
  const crumbs: [string, string][] = [["/", "/"]];
  let current = "";
  for (const part of parts) {
    current += `/${part}`;
    crumbs.push([part, current]);
  }
  return crumbs;
}

export const StoragePage: React.FC<StoragePageProps> = ({ language, disks, isRoot, onToast }) => {
  const en = language === "en";
  const files = (n: number) => formatQuantity(n, language, "file", "files", "berkas");
  const folders = (n: number) => formatQuantity(n, language, "folder", "folders", "folder");
  const items = (n: number) => formatQuantity(n, language, "item", "items", "item");
  const [tab, setTab] = useState<StorageTab>("analyzer");

  // ----- Disk usage analyzer -----
  const [pathInput, setPathInput] = useState("/");
  const [scan, setScan] = useState<ScanView | null>(null);
  // The last finished scan stays on screen (dimmed) while the next one runs, so moving
  // between folders does not blank the page.
  const [analysis, setAnalysis] = useState<StorageAnalysis | null>(null);
  const [elapsedMs, setElapsedMs] = useState(0);
  const [starting, setStarting] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState<LargeFile | null>(null);
  const [deleting, setDeleting] = useState(false);

  const startScan = useCallback(
    async (path: string) => {
      const target = path.trim();
      if (!target) return;
      setStarting(true);
      setPathInput(target);
      try {
        setScan(await api.startStorageScan(target));
      } catch (err) {
        onToast("error", String(err));
      } finally {
        setStarting(false);
      }
    },
    [onToast]
  );

  const scanId = scan?.id;
  const scanRunning = scan?.status === "running";
  useEffect(() => {
    if (!scan) return;
    if (scan.status === "done" && scan.result) {
      setAnalysis(scan.result);
      setElapsedMs(scan.elapsedMs);
    } else if (scan.status !== "running") {
      setAnalysis(null);
    }
  }, [scan]);
  useEffect(() => {
    if (!scanId || !scanRunning) return;
    let active = true;
    const timer = window.setInterval(async () => {
      try {
        const next = await api.getStorageScan(scanId);
        if (active) setScan(next);
      } catch (err) {
        if (!active) return;
        // The scan was replaced (another tab) or the server restarted.
        setScan(null);
        onToast("error", String(err));
      }
    }, SCAN_POLL_MS);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, [scanId, scanRunning, onToast]);

  const cancelScan = async () => {
    if (!scan) return;
    try {
      setScan(await api.cancelStorageScan(scan.id));
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const handleDelete = async (file: LargeFile) => {
    setDeleting(true);
    try {
      const res = await api.deleteFile(file);
      onToast(
        "success",
        en
          ? `Deleted ${file.path} (${formatBytes(res.freedBytes)} freed)`
          : `${file.path} dihapus (${formatBytes(res.freedBytes)} dibebaskan)`
      );
    } catch (err) {
      // Refused: the file changed, is in use now, or is gone. The list on screen is stale.
      onToast("error", String(err));
    } finally {
      setDeleting(false);
      setConfirmDelete(null);
      // Sizes changed (or the list was stale): read the current folder again.
      if (analysis) startScan(analysis.path);
    }
  };

  const shortcuts = useMemo(() => {
    const mounts = disks.map((d) => d.mountPoint);
    return [...new Set([...mounts, ...COMMON_DIRS])];
  }, [disks]);

  // ----- Cleaner -----
  const [cleanerScan, setCleanerScan] = useState<CleanerScan | null>(null);
  const [cleanerLoading, setCleanerLoading] = useState(false);
  const [selected, setSelected] = useState<Set<CleanerCategoryId>>(new Set());
  const [confirmClean, setConfirmClean] = useState(false);
  const [cleaning, setCleaning] = useState(false);
  const [cleanResult, setCleanResult] = useState<CleanResult | null>(null);
  const cleanerLoadedRef = useRef(false);

  const isSelectable = (c: CleanerCategory) => c.available && c.canClean && c.sizeBytes > 0;

  const loadCleaner = useCallback(
    async (preselect: boolean) => {
      setCleanerLoading(true);
      try {
        const data = await api.scanCleaner();
        setCleanerScan(data);
        setSelected((prev) => {
          const usable = data.categories.filter(
            (c) => c.available && c.canClean && c.sizeBytes > 0
          );
          if (preselect) return new Set(usable.filter((c) => c.recommended).map((c) => c.id));
          return new Set(usable.filter((c) => prev.has(c.id)).map((c) => c.id));
        });
      } catch (err) {
        onToast("error", String(err));
      } finally {
        setCleanerLoading(false);
      }
    },
    [onToast]
  );

  useEffect(() => {
    if (tab !== "cleaner" || cleanerLoadedRef.current) return;
    cleanerLoadedRef.current = true;
    loadCleaner(true);
  }, [tab, loadCleaner]);

  const toggleCategory = (id: CleanerCategoryId) =>
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  const selectedCategories = (cleanerScan?.categories ?? []).filter((c) => selected.has(c.id));
  const selectedBytes = selectedCategories.reduce((sum, c) => sum + c.sizeBytes, 0);
  const selectedItems = selectedCategories.reduce((sum, c) => sum + c.itemCount, 0);
  const days = cleanerScan?.minAgeDays ?? 7;

  const handleClean = async () => {
    setCleaning(true);
    try {
      const res = await api.runCleaner(selectedCategories.map((c) => c.id));
      setCleanResult(res);
      setConfirmClean(false);
      const failed = res.categories.filter((c) => c.error).length;
      onToast(
        failed > 0 ? "error" : "success",
        en
          ? `Freed ${formatBytes(res.freedBytes)} (${items(res.removedItems)})${
              failed > 0 ? ` · ${failed} failed` : ""
            }`
          : `${formatBytes(res.freedBytes)} dibebaskan (${items(res.removedItems)})${
              failed > 0 ? ` · ${failed} gagal` : ""
            }`
      );
      await loadCleaner(false);
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setCleaning(false);
    }
  };

  const tabButton = (id: StorageTab, label: string, Icon: typeof PieChart) => (
    <button
      onClick={() => setTab(id)}
      aria-pressed={tab === id}
      className={`flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold cursor-pointer ${
        tab === id ? "bg-cyan-500/20 text-cyan-300" : "text-slate-400 hover:text-slate-200"
      }`}
    >
      <Icon className="w-3.5 h-3.5" /> {label}
    </button>
  );

  return (
    <div className="space-y-3.5 pb-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="min-w-0">
          <h2 className="text-lg font-bold text-slate-50 tracking-tight">
            {tab === "analyzer"
              ? en
                ? "Disk Usage"
                : "Penggunaan Disk"
              : en
              ? "Disk Cleaner"
              : "Pembersih Disk"}
          </h2>
          <p className="text-xs text-slate-400 mt-0.5">
            {tab === "analyzer"
              ? en
                ? "Find the folders and files that fill a disk. Scans stay on one file system."
                : "Temukan folder dan berkas yang memenuhi disk. Pemindaian tetap di satu sistem berkas."
              : en
              ? "Free space from caches, old logs and stale temporary files."
              : "Bebaskan ruang dari cache, log lama dan berkas sementara yang usang."}
          </p>
        </div>
        <div className="inline-flex rounded-xl bg-slate-900 border border-slate-800 p-0.5">
          {tabButton("analyzer", en ? "Disk Usage" : "Penggunaan Disk", PieChart)}
          {tabButton("cleaner", en ? "Cleaner" : "Pembersih", Brush)}
        </div>
      </div>

      {!isRoot && (
        <div className="flex items-start gap-2 rounded-xl bg-amber-500/10 border border-amber-500/30 px-3.5 py-2.5 text-xs text-amber-200">
          <ShieldAlert className="w-4 h-4 shrink-0 mt-0.5 text-amber-400" />
          <span>
            {en
              ? "The server does not run as root: folders of other accounts cannot be read and system categories cannot be cleaned."
              : "Server tidak berjalan sebagai root: folder milik akun lain tidak dapat dibaca dan kategori sistem tidak dapat dibersihkan."}
          </span>
        </div>
      )}

      {tab === "analyzer" && (
        <>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              startScan(pathInput);
            }}
            className={`${CARD} p-3 space-y-2.5`}
          >
            <div className="flex flex-wrap gap-2">
              <div className="relative flex-1 min-w-[200px]">
                <Folder className="w-4 h-4 text-slate-500 absolute left-3 top-1/2 -translate-y-1/2" />
                <input
                  type="text"
                  value={pathInput}
                  onChange={(e) => setPathInput(e.target.value)}
                  aria-label={en ? "Folder to scan" : "Folder yang dipindai"}
                  placeholder="/var/log"
                  spellCheck={false}
                  autoCapitalize="off"
                  autoCorrect="off"
                  className="w-full bg-slate-950 border border-slate-800 focus:border-blue-500 rounded-xl pl-9 pr-3 py-2 text-xs font-mono text-slate-100 placeholder-slate-600 outline-none"
                />
              </div>
              <button
                type="submit"
                disabled={starting || scanRunning || !pathInput.trim()}
                className={BUTTON_PRIMARY}
              >
                <Search className="w-3.5 h-3.5" />
                {en ? "Scan" : "Pindai"}
              </button>
            </div>
            <div className="flex flex-wrap items-center gap-1.5">
              <span className="text-[11px] text-slate-500">{en ? "Shortcuts:" : "Pintasan:"}</span>
              {shortcuts.map((path) => (
                <button
                  key={path}
                  type="button"
                  disabled={starting || scanRunning}
                  onClick={() => startScan(path)}
                  className="px-2 py-0.5 rounded-md bg-slate-950 hover:bg-slate-800 border border-slate-800 text-[11px] font-mono text-slate-300 cursor-pointer disabled:opacity-50"
                >
                  {path}
                </button>
              ))}
            </div>
          </form>

          {scan?.status === "running" && (
            <div
              className={`${CARD} px-4 py-3 flex flex-wrap items-center justify-between gap-3`}
              role="status"
            >
              <div className="flex items-center gap-2.5 min-w-0 text-xs text-slate-300">
                <Loader2 className="w-4 h-4 animate-spin text-blue-400 shrink-0" />
                <span className="truncate">
                  {en ? "Scanning" : "Memindai"}{" "}
                  <span className="font-mono text-slate-100">{scan.path}</span> ·{" "}
                  {files(scan.filesScanned)} · {formatBytes(scan.bytesScanned)}
                </span>
              </div>
              <button onClick={cancelScan} className={BUTTON_NEUTRAL}>
                <X className="w-3.5 h-3.5" />
                {en ? "Cancel" : "Batal"}
              </button>
            </div>
          )}

          {scan?.status === "cancelled" && (
            <div className={`${CARD} px-4 py-3 text-xs text-slate-400`}>
              {en ? "Scan cancelled." : "Pemindaian dibatalkan."}
            </div>
          )}
          {scan?.status === "failed" && (
            <div className="rounded-xl bg-rose-500/10 border border-rose-500/30 px-4 py-3 text-xs text-rose-200">
              {scan.error || (en ? "The scan failed." : "Pemindaian gagal.")}
            </div>
          )}

          {!scan && !analysis && (
            <div className={`${CARD} px-4 py-10 text-center`}>
              <PieChart className="w-8 h-8 mx-auto text-slate-600" />
              <p className="mt-3 text-sm font-semibold text-slate-200">
                {en ? "Pick a folder to see what uses the space" : "Pilih folder untuk melihat pemakai ruangnya"}
              </p>
              <p className="mt-1 text-xs text-slate-500 max-w-md mx-auto">
                {en
                  ? "A scan of / reads every file name once. On a large disk this takes a while and causes disk activity."
                  : "Pemindaian / membaca setiap nama berkas satu kali. Pada disk besar ini memakan waktu dan menimbulkan aktivitas disk."}
              </p>
            </div>
          )}

          {analysis && (
            <div
              className={`space-y-3.5 transition-opacity ${
                scanRunning || starting ? "opacity-50 pointer-events-none" : ""
              }`}
              aria-busy={scanRunning || starting}
            >
              <div className={`${CARD} px-4 py-3 flex flex-wrap items-center justify-between gap-3`}>
                <nav
                  aria-label={en ? "Scanned folder" : "Folder yang dipindai"}
                  className="flex flex-wrap items-center gap-0.5 min-w-0 text-xs font-mono"
                >
                  {analysis.parent !== null && (
                    <button
                      onClick={() => startScan(analysis.parent as string)}
                      title={en ? "Parent folder" : "Folder induk"}
                      aria-label={en ? "Parent folder" : "Folder induk"}
                      className="p-1 mr-1 rounded-md bg-slate-950 hover:bg-slate-800 border border-slate-800 text-slate-300 cursor-pointer"
                    >
                      <CornerLeftUp className="w-3.5 h-3.5" />
                    </button>
                  )}
                  {breadcrumb(analysis.path).map(([label, path], idx, all) => (
                    <React.Fragment key={path}>
                      {idx > 1 && <ChevronRight className="w-3 h-3 text-slate-600" />}
                      {idx === all.length - 1 ? (
                        <span className="px-1 py-0.5 font-bold text-slate-50">{label}</span>
                      ) : (
                        <button
                          onClick={() => startScan(path)}
                          className="px-1 py-0.5 rounded text-slate-400 hover:text-slate-100 hover:bg-slate-800 cursor-pointer"
                        >
                          {label}
                        </button>
                      )}
                    </React.Fragment>
                  ))}
                </nav>
                <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-[11px] text-slate-400">
                  <span>
                    <strong className="text-sm font-bold text-slate-50 font-mono">
                      {formatBytes(analysis.totalBytes)}
                    </strong>{" "}
                    {en ? "on disk" : "di disk"}
                  </span>
                  <span>
                    {files(analysis.fileCount)} · {folders(analysis.dirCount)}
                  </span>
                  <span className="font-mono text-slate-500">
                    {(elapsedMs / 1000).toFixed(1)} s
                  </span>
                  <button
                    onClick={() => startScan(analysis.path)}
                    title={en ? "Scan again" : "Pindai ulang"}
                    aria-label={en ? "Scan again" : "Pindai ulang"}
                    className="p-1 rounded-md hover:bg-slate-800 text-slate-400 cursor-pointer"
                  >
                    <RefreshCw className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>

              {analysis.unreadableDirs > 0 && (
                <div className="flex items-start gap-2 rounded-xl bg-amber-500/10 border border-amber-500/30 px-3.5 py-2.5 text-xs text-amber-200">
                  <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5 text-amber-400" />
                  <span>
                    {en
                      ? `${folders(analysis.unreadableDirs)} could not be read, so the real size is larger.`
                      : `${folders(analysis.unreadableDirs)} tidak dapat dibaca, sehingga ukuran sebenarnya lebih besar.`}
                  </span>
                </div>
              )}

              <div className="grid grid-cols-1 xl:grid-cols-5 gap-3.5">
                {/* Direct children */}
                <div className={`${CARD} xl:col-span-3 overflow-hidden`}>
                  <div className="px-4 py-2.5 border-b border-slate-800 text-xs font-semibold text-slate-100">
                    {en ? "Contents by size" : "Isi menurut ukuran"}
                  </div>
                  <ul className="divide-y divide-slate-800/60">
                    {analysis.entries.length === 0 && (
                      <li className="px-4 py-8 text-center text-xs text-slate-500">
                        {en ? "This folder is empty." : "Folder ini kosong."}
                      </li>
                    )}
                    {analysis.entries.map((entry) => {
                      const canOpen = entry.kind === "dir" || entry.kind === "mount";
                      const share =
                        analysis.totalBytes > 0 ? (entry.bytes / analysis.totalBytes) * 100 : 0;
                      const row = (
                        <>
                          <div className="flex items-center justify-between gap-3">
                            <div className="flex items-center gap-2 min-w-0">
                              {entryIcon(entry.kind)}
                              <span
                                className={`truncate text-xs ${
                                  canOpen ? "font-semibold text-slate-100" : "text-slate-300"
                                }`}
                                title={entry.path}
                              >
                                {entry.name}
                              </span>
                              {entry.kind === "mount" && (
                                <span className="shrink-0 px-1.5 py-0.5 rounded bg-violet-500/15 text-violet-300 text-[10px] font-semibold">
                                  {en ? "other disk" : "disk lain"}
                                </span>
                              )}
                              {entry.unreadable && (
                                <span
                                  className="shrink-0 px-1.5 py-0.5 rounded bg-amber-500/15 text-amber-300 text-[10px] font-semibold"
                                  title={
                                    en
                                      ? "Part of this folder could not be read"
                                      : "Sebagian folder ini tidak dapat dibaca"
                                  }
                                >
                                  {en ? "partial" : "sebagian"}
                                </span>
                              )}
                            </div>
                            <div className="flex items-center gap-3 shrink-0 font-mono text-[11px]">
                              {entry.kind === "dir" && (
                                <span className="hidden sm:inline text-slate-500">
                                  {files(entry.fileCount)}
                                </span>
                              )}
                              <span className="w-16 text-right font-semibold text-slate-100">
                                {entry.kind === "mount" ? "—" : formatBytes(entry.bytes)}
                              </span>
                              <span className="w-10 text-right text-slate-500">
                                {entry.kind === "mount" ? "" : `${share.toFixed(share >= 10 ? 0 : 1)}%`}
                              </span>
                            </div>
                          </div>
                          <div className="mt-1.5 h-1 bg-slate-950 rounded-full overflow-hidden">
                            <div
                              className="h-full rounded-full bg-blue-500"
                              style={{ width: `${Math.min(100, share)}%` }}
                            />
                          </div>
                        </>
                      );
                      return (
                        <li key={entry.path}>
                          {canOpen ? (
                            <button
                              onClick={() => startScan(entry.path)}
                              className="w-full text-left px-4 py-2 hover:bg-slate-800/45 transition-colors cursor-pointer"
                            >
                              {row}
                            </button>
                          ) : (
                            <div className="px-4 py-2">{row}</div>
                          )}
                        </li>
                      );
                    })}
                    {analysis.otherEntries > 0 && (
                      <li className="px-4 py-2 flex items-center justify-between text-[11px] text-slate-500">
                        <span>
                          {en
                            ? `${formatCount(analysis.otherEntries, language)} smaller ${
                                analysis.otherEntries === 1 ? "item" : "items"
                              }`
                            : `${formatCount(analysis.otherEntries, language)} item lebih kecil`}
                        </span>
                        <span className="font-mono">{formatBytes(analysis.otherBytes)}</span>
                      </li>
                    )}
                  </ul>
                </div>

                {/* Largest files below this folder */}
                <div className={`${CARD} xl:col-span-2 overflow-hidden self-start`}>
                  <div className="px-4 py-2.5 border-b border-slate-800 text-xs font-semibold text-slate-100">
                    {en ? "Largest files" : "Berkas terbesar"}
                  </div>
                  <ul className="divide-y divide-slate-800/60">
                    {analysis.largestFiles.length === 0 && (
                      <li className="px-4 py-8 text-center text-xs text-slate-500">
                        {en ? "No files found." : "Tidak ada berkas."}
                      </li>
                    )}
                    {analysis.largestFiles.map((file) => {
                      const prefix = analysis.path === "/" ? "/" : `${analysis.path}/`;
                      const shown = file.path.startsWith(prefix)
                        ? file.path.slice(prefix.length)
                        : file.path;
                      const blockedReason = file.inUseBy
                        ? en
                          ? `In use by ${file.inUseBy}`
                          : `Dipakai oleh ${file.inUseBy}`
                        : en
                        ? "Protected location: system or service data"
                        : "Lokasi dilindungi: data sistem atau layanan";
                      return (
                        <li key={file.path} className="px-4 py-2 flex items-center gap-3">
                          <div className="min-w-0 flex-1">
                            <div
                              className="text-xs font-mono text-slate-200 truncate"
                              title={file.path}
                            >
                              {shown}
                            </div>
                            <div className="text-[10px] text-slate-500 truncate">
                              {formatDateTime(file.modified, language)}
                              {file.inUseBy && (
                                <span className="text-amber-400"> · {blockedReason}</span>
                              )}
                            </div>
                          </div>
                          <span className="shrink-0 font-mono text-[11px] font-semibold text-slate-100">
                            {formatBytes(file.bytes)}
                          </span>
                          {file.deletable && !file.inUseBy ? (
                            <button
                              onClick={() => setConfirmDelete(file)}
                              title={en ? "Delete this file" : "Hapus berkas ini"}
                              aria-label={en ? `Delete ${file.path}` : `Hapus ${file.path}`}
                              className="shrink-0 p-1.5 rounded-lg bg-rose-500/10 hover:bg-rose-500/20 text-rose-300 border border-rose-500/30 cursor-pointer"
                            >
                              <Trash2 className="w-3.5 h-3.5" />
                            </button>
                          ) : (
                            <span
                              title={blockedReason}
                              aria-label={blockedReason}
                              className="shrink-0 p-1.5 rounded-lg bg-slate-950 text-slate-600 border border-slate-800"
                            >
                              <Lock className="w-3.5 h-3.5" />
                            </span>
                          )}
                        </li>
                      );
                    })}
                  </ul>
                </div>
              </div>
            </div>
          )}
        </>
      )}

      {tab === "cleaner" && (
        <>
          {cleanResult && (
            <div
              className="rounded-xl bg-emerald-500/10 border border-emerald-500/30 px-4 py-3 text-xs text-emerald-100"
              role="status"
            >
              <div className="flex items-center gap-2 font-semibold">
                <CheckCircle2 className="w-4 h-4 text-emerald-400" />
                {en
                  ? `Last run freed ${formatBytes(cleanResult.freedBytes)} in ${items(cleanResult.removedItems)}`
                  : `Pembersihan terakhir membebaskan ${formatBytes(cleanResult.freedBytes)} dari ${items(cleanResult.removedItems)}`}
              </div>
              {cleanResult.categories
                .filter((c) => c.error || c.failedItems > 0)
                .map((c) => (
                  <div key={c.id} className="mt-1 text-amber-200">
                    {categoryText(c.id as CleanerCategoryId, en, days).title}:{" "}
                    {c.error ||
                      (en
                        ? `${items(c.failedItems)} could not be removed`
                        : `${items(c.failedItems)} tidak dapat dihapus`)}
                  </div>
                ))}
            </div>
          )}

          <div className={`${CARD} overflow-hidden`}>
            <div className="px-4 py-2.5 border-b border-slate-800 flex items-center justify-between gap-3">
              <span className="text-xs font-semibold text-slate-100">
                {en ? "What can be cleaned" : "Yang dapat dibersihkan"}
              </span>
              <button
                onClick={() => loadCleaner(false)}
                disabled={cleanerLoading || cleaning}
                className={`${BUTTON_NEUTRAL} py-1.5`}
              >
                <RefreshCw className={`w-3.5 h-3.5 ${cleanerLoading ? "animate-spin" : ""}`} />
                {en ? "Scan again" : "Pindai ulang"}
              </button>
            </div>

            {!cleanerScan ? (
              <div className="px-4 py-10 text-center text-xs text-slate-500">
                {en ? "Scanning..." : "Memindai..."}
              </div>
            ) : (
              <ul className="divide-y divide-slate-800/60">
                {cleanerScan.categories.map((category) => {
                  const text = categoryText(category.id, en, cleanerScan.minAgeDays);
                  const selectable = isSelectable(category);
                  const note = !category.available
                    ? en
                      ? "Not present on this system"
                      : "Tidak ada di sistem ini"
                    : !category.canClean
                    ? en
                      ? "Needs root"
                      : "Butuh root"
                    : category.sizeBytes === 0
                    ? en
                      ? "Nothing to clean"
                      : "Tidak ada yang dibersihkan"
                    : null;
                  return (
                    <li key={category.id}>
                      <label
                        className={`flex items-start gap-3 px-4 py-3 ${
                          selectable ? "cursor-pointer hover:bg-slate-800/35" : "opacity-60"
                        }`}
                      >
                        <input
                          type="checkbox"
                          checked={selected.has(category.id)}
                          disabled={!selectable || cleaning}
                          onChange={() => toggleCategory(category.id)}
                          className="mt-0.5 accent-cyan-500"
                        />
                        <div className="min-w-0 flex-1">
                          <div className="flex flex-wrap items-center gap-2">
                            <span className="text-xs font-semibold text-slate-100">
                              {text.title}
                            </span>
                            {category.recommended && (
                              <span className="px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-300 text-[10px] font-semibold">
                                {en ? "safe" : "aman"}
                              </span>
                            )}
                          </div>
                          <p className="text-[11px] text-slate-400 mt-0.5 leading-relaxed">
                            {text.description}
                          </p>
                          {category.locations.length > 0 && (
                            <p
                              className="text-[10px] font-mono text-slate-600 mt-1 truncate"
                              title={category.locations.join("\n")}
                            >
                              {category.locations.slice(0, 3).join("  ·  ")}
                              {category.locations.length > 3
                                ? `  ·  +${category.locations.length - 3}`
                                : ""}
                            </p>
                          )}
                        </div>
                        <div className="shrink-0 text-right">
                          <div className="font-mono text-xs font-bold text-slate-100">
                            {formatBytes(category.sizeBytes)}
                          </div>
                          <div className="text-[10px] text-slate-500">
                            {note || items(category.itemCount)}
                          </div>
                        </div>
                      </label>
                    </li>
                  );
                })}
              </ul>
            )}

            <div className="px-4 py-3 border-t border-slate-800 flex flex-wrap items-center justify-between gap-3">
              <span className="text-xs text-slate-400">
                {en ? "Selected:" : "Dipilih:"}{" "}
                <strong className="font-mono text-slate-100">{formatBytes(selectedBytes)}</strong>{" "}
                · {items(selectedItems)}
              </span>
              <button
                onClick={() => setConfirmClean(true)}
                disabled={selectedCategories.length === 0 || cleaning || cleanerLoading}
                className={`${BUTTON} bg-rose-600 hover:bg-rose-500 text-white border-rose-500`}
              >
                <Brush className="w-3.5 h-3.5" />
                {en ? "Clean selected" : "Bersihkan pilihan"}
              </button>
            </div>
          </div>

          <p className="text-[11px] text-slate-500 leading-relaxed">
            {en
              ? "Cleaning deletes files permanently; a server has no recycle bin. The cleaner never follows symbolic links and never leaves the listed folders."
              : "Pembersihan menghapus berkas secara permanen; server tidak memiliki tempat sampah. Pembersih tidak pernah mengikuti symbolic link dan tidak pernah keluar dari folder yang tercantum."}
          </p>
        </>
      )}

      {confirmDelete && (
        <Modal
          title={en ? "Delete this file?" : "Hapus berkas ini?"}
          onClose={() => setConfirmDelete(null)}
          busy={deleting}
          footer={
            <>
              <button
                disabled={deleting}
                onClick={() => setConfirmDelete(null)}
                className={MODAL_CANCEL_BUTTON}
              >
                {en ? "Cancel" : "Batal"}
              </button>
              <button
                disabled={deleting}
                onClick={() => handleDelete(confirmDelete)}
                className={MODAL_DANGER_BUTTON}
              >
                {en ? "Delete permanently" : "Hapus permanen"}
              </button>
            </>
          }
        >
          <p className="font-mono text-slate-100 break-all">{confirmDelete.path}</p>
          <p className="mt-2">
            {formatBytes(confirmDelete.bytes)} ·{" "}
            {en ? "last changed" : "terakhir diubah"}{" "}
            {formatDateTime(confirmDelete.modified, language)}
          </p>
          <p className="mt-2 text-rose-300">
            {en
              ? "The file is removed from the server for good. There is no recycle bin and no undo."
              : "Berkas dihapus dari server untuk selamanya. Tidak ada tempat sampah dan tidak dapat dibatalkan."}
          </p>
        </Modal>
      )}

      {confirmClean && (
        <Modal
          title={
            en
              ? `Clean ${formatBytes(selectedBytes)}?`
              : `Bersihkan ${formatBytes(selectedBytes)}?`
          }
          onClose={() => setConfirmClean(false)}
          busy={cleaning}
          footer={
            <>
              <button
                disabled={cleaning}
                onClick={() => setConfirmClean(false)}
                className={MODAL_CANCEL_BUTTON}
              >
                {en ? "Cancel" : "Batal"}
              </button>
              <button disabled={cleaning} onClick={handleClean} className={MODAL_DANGER_BUTTON}>
                {cleaning ? (en ? "Cleaning..." : "Membersihkan...") : en ? "Clean now" : "Bersihkan"}
              </button>
            </>
          }
        >
          <p>
            {en
              ? "These categories will be deleted permanently:"
              : "Kategori berikut akan dihapus secara permanen:"}
          </p>
          <ul className="mt-2 space-y-1">
            {selectedCategories.map((c) => (
              <li key={c.id} className="flex items-center justify-between gap-3 text-slate-200">
                <span>{categoryText(c.id, en, days).title}</span>
                <span className="font-mono text-slate-400">{formatBytes(c.sizeBytes)}</span>
              </li>
            ))}
          </ul>
        </Modal>
      )}
    </div>
  );
};
