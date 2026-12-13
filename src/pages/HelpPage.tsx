import React, { useEffect, useState } from "react";
import {
  BookOpen,
  Keyboard,
  ShieldCheck,
  HardDrive,
  Cpu,
  Wrench,
  ExternalLink,
  Bug,
  Sparkles,
  RefreshCw,
  HelpCircle,
  CheckCircle2,
  Download,
  Star,
  Coffee,
  Copy,
  X,
} from "lucide-react";
import { api } from "../api";
import type { AppLanguage, GithubCommunityStats, UpdateCheckResult } from "../types";

interface HelpPageProps {
  language: AppLanguage;
  onToast: (type: "success" | "error" | "info", text: string) => void;
}

export const HelpPage: React.FC<HelpPageProps> = ({ language, onToast }) => {
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResult | null>(null);
  const [communityStats, setCommunityStats] = useState<GithubCommunityStats | null>(null);
  const [showSupportModal, setShowSupportModal] = useState(false);
  const isEn = language === "en";
  const saweriaUrl = "https://saweria.co/mosyahi";

  useEffect(() => {
    if (!showSupportModal) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setShowSupportModal(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [showSupportModal]);

  useEffect(() => {
    let active = true;
    api
      .getGithubCommunityStats()
      .then((stats) => {
        if (active && stats.totalDownloads > 0) {
          setCommunityStats(stats);
        }
      })
      .catch(() => {
        // Offline or rate-limited — degrade silently without bothering the user
      });
    return () => {
      active = false;
    };
  }, []);

  const handleCheckUpdate = async () => {
    setCheckingUpdate(true);
    try {
      const res = await api.checkGithubUpdates();
      setUpdateInfo(res);
      onToast(res.hasUpdate ? "info" : "success", res.message);
    } catch (e) {
      onToast("error", String(e));
    } finally {
      setCheckingUpdate(false);
    }
  };

  const modules = isEn
    ? [
        {
          icon: Cpu,
          title: "Overview, Quick Diagnose & Process Manager",
          desc: "Monitor real-time CPU, RAM, 64-bit GPU VRAM, Physical Disk I/O, and Network speed. Click 'Quick Diagnose' to pinpoint why your laptop is slow or hot in < 50 ms with 1-click fixes. Multi-process apps (Chrome/Brave) are grouped automatically in Processes.",
        },
        {
          icon: HardDrive,
          title: "Storage, File Lock Hunter & Winget Updater",
          desc: "Safely preview and clean Temp (>24h grace period), browser caches, and developer caches. Use Visual Treemap, BLAKE3 Duplicate Finder, Dev Projects scanner, native Win32 File Lock Hunter (< 5 ms), and 1-Click Winget App Updater in Installed Apps.",
        },
        {
          icon: ShieldCheck,
          title: "Security Center, DNS Switcher & Hosts Shield",
          desc: "Run a full Windows security audit (Defender/3rd-party AV, Firewall, UAC, BitLocker, SmartScreen, RDP), monitor Camera/Mic privacy (Watchdog), block apps via Firewall, benchmark & switch DNS (Cloudflare/AdGuard/Quad9), and guard Windows hosts against hijacks.",
        },
        {
          icon: Wrench,
          title: "Auto-Booster, Battery Wattage & Wake-Lock Detective",
          desc: "Set Auto-Booster rules for games or heavy apps (auto High Performance, RAM Trim & Mini HUD, restored on exit), monitor real-time Battery Wattage & S.M.A.R.T. NVMe health, detect sleep blockers (powercfg /requests), toggle Privacy Tweaks, and export HTML Health Reports.",
        },
      ]
    : [
        {
          icon: Cpu,
          title: "Overview, Diagnosa Cepat & Process Manager",
          desc: "Pantau CPU, RAM, GPU VRAM 64-bit, Disk I/O fisik, dan Network live. Klik 'Diagnosa Cepat' untuk cari tahu kenapa laptop lemot/panas (< 50 ms) beserta tombol perbaikan 1-klik. Aplikasi multi-proses (Chrome/Brave) otomatis dikelompokkan di Processes.",
        },
        {
          icon: HardDrive,
          title: "Storage, File Lock Hunter & Winget Updater",
          desc: "Pindai & bersihkan Temp (>24 jam), cache browser (login/cookies aman), dan cache developer. Dilengkapi Visual Treemap, Duplikat BLAKE3, Dev Projects, File Lock Hunter native Win32 (< 5 ms), dan 1-Klik Winget App Updater di Installed Apps.",
        },
        {
          icon: ShieldCheck,
          title: "Security Center, DNS Switcher & Hosts Shield",
          desc: "Audit keamanan Windows (Defender/AV pihak ketiga, Firewall, UAC, BitLocker, SmartScreen, RDP), pantau privasi Kamera/Mikrofon (Watchdog), blokir internet aplikasi, benchmark & ganti DNS 1-klik (Cloudflare/AdGuard/Quad9), serta lindungi file hosts dari pembajakan.",
        },
        {
          icon: Wrench,
          title: "Auto-Booster, Daya Baterai & Detektif Insomnia",
          desc: "Atur aturan Auto-Booster untuk game/app berat (otomatis High Performance, Trim RAM & Mini HUD, kembali normal saat ditutup), pantau Wattage baterai & kesehatan SSD NVMe, cek aplikasi penghalang tidur (powercfg /requests), Privacy Tweaker, dan export Laporan HTML.",
        },
      ];

  const glossary = isEn
    ? [
        ["Grouped App vs PID", "Modern browsers run 15–30 PIDs at once. Grouped mode lets you end the entire app cleanly instead of killing only one background tab."],
        ["File Lock Hunter (Restart Manager)", "Uses native Windows rstrtmgr.dll to find which process is locking a file or folder so you can unlock it safely without rebooting."],
        ["DNS Speed Switcher & Hosts Shield", "Parallel UDP DNS benchmark finds the lowest-latency DNS (Cloudflare/AdGuard/Quad9) while Hosts Shield flags suspicious domain redirects or antivirus blocks."],
        ["Insomnia / Wake-Lock Detective", "Inspects active Windows powercfg /requests entries to show which app or audio/network driver is preventing your laptop from sleeping."],
        ["Administrator Mode", "Required only for system-wide actions like C:\\Windows\\Temp, BitLocker, NVMe raw SMART, DNS switching, hosts cleaning, wake-locks, and Firewall rules."],
      ]
    : [
        ["Grup Aplikasi vs PID", "Browser modern (Brave/Chrome) menjalankan 15–30 PID sekaligus. Mode Grup menutup seluruh jendela aplikasi sekaligus, bukan cuma 1 tab."],
        ["File Lock Hunter (Restart Manager)", "Memakai Win32 rstrtmgr.dll native untuk mencari proses yang mengunci file/folder agar bisa dibuka kuncinya tanpa perlu restart."],
        ["DNS Switcher & Hosts Shield", "Menguji ping DNS paralel (Cloudflare/AdGuard/Quad9) dan mendeteksi pembajakan domain atau blokir antivirus di file hosts Windows."],
        ["Detektif Insomnia (Wake-Lock)", "Memeriksa daftar powercfg /requests Windows untuk mengetahui aplikasi atau driver yang menahan layar nyala / laptop gagal tidur."],
        ["Mode Administrator", "Hanya dibutuhkan untuk aksi sistem seperti C:\\Windows\\Temp, BitLocker, Jam Nyala NVMe, ganti DNS, bersih hosts, wake-lock, dan aturan Firewall."],
      ];

  const shortcuts = [
    ["Ctrl + K", isEn ? "Open Command Palette (jump to any page or run quick action)" : "Buka Command Palette (cari halaman atau jalankan aksi cepat)"],
    ["Ctrl + Shift + M", isEn ? "Global hotkey to show / hide MyDevice from anywhere" : "Shortcut global untuk menampilkan / menyembunyikan MyDevice dari mana saja"],
    ["Esc", isEn ? "Close modal or Command Palette" : "Tutup modal atau Command Palette"],
  ];

  return (
    <div className="space-y-5 pb-6">
      {/* Header */}
      <div className="flex flex-wrap items-center justify-between gap-3 pb-3 border-b border-slate-800">
        <div>
          <h2 className="text-lg font-bold text-slate-50 tracking-tight flex items-center gap-2">
            <BookOpen className="w-5 h-5 text-cyan-400" />
            {isEn ? "Help, Guide & About MyDevice" : "Bantuan, Panduan & Tentang MyDevice"}
          </h2>
          <p className="text-xs text-slate-400 mt-0.5">
            {isEn
              ? "Quick tutorial, keyboard shortcuts, glossary, and open-source project links"
              : "Tutorial singkat, daftar shortcut, kamus istilah, dan tautan open-source resmi"}
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <button
            onClick={handleCheckUpdate}
            disabled={checkingUpdate}
            className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-blue-600 hover:bg-blue-500 disabled:opacity-50 text-xs font-semibold text-white cursor-pointer"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${checkingUpdate ? "animate-spin" : ""}`} />
            {isEn ? "Check for Updates" : "Cek Pembaruan (GitHub)"}
          </button>
          <button
            onClick={() =>
              api
                .openExternalUrl("https://github.com/mosyahi/mydevice")
                .catch((e) => onToast("error", String(e)))
            }
            className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-slate-900 hover:bg-slate-800 border border-slate-700 text-xs font-medium text-slate-200 cursor-pointer"
          >
            <ExternalLink className="w-3.5 h-3.5" /> GitHub Repo
          </button>
        </div>
      </div>

      {updateInfo && (
        <div className="rounded-xl bg-slate-900 border border-slate-700 p-4 flex flex-wrap items-center justify-between gap-3 text-xs">
          <div className="flex items-center gap-2.5">
            <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
            <div>
              <div className="font-semibold text-slate-100">{updateInfo.message}</div>
              <div className="text-slate-400 text-[11px]">
                {isEn ? "Installed" : "Terpasang"}: v{updateInfo.currentVersion} &middot;{" "}
                {isEn ? "Latest" : "Terbaru"}: v{updateInfo.latestVersion}
              </div>
            </div>
          </div>
          <button
            onClick={() =>
              api.openExternalUrl(updateInfo.releaseUrl).catch((e) => onToast("error", String(e)))
            }
            className="px-3 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-cyan-300 font-semibold cursor-pointer"
          >
            {isEn ? "Open Releases" : "Buka Releases"} &rarr;
          </button>
        </div>
      )}

      {/* Module Guide Cards */}
      <div className="grid grid-cols-1 md:grid-cols-2 gap-3.5">
        {modules.map((m) => {
          const Icon = m.icon;
          return (
            <div key={m.title} className="rounded-xl bg-slate-900 border border-slate-800 p-4 space-y-2">
              <div className="flex items-center gap-2 text-sm font-semibold text-slate-100">
                <Icon className="w-4 h-4 text-cyan-400 shrink-0" />
                {m.title}
              </div>
              <p className="text-xs text-slate-400 leading-relaxed">{m.desc}</p>
            </div>
          );
        })}
      </div>

      {/* Shortcuts & Glossary */}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
        <div className="rounded-xl bg-slate-900 border border-slate-800 p-4 space-y-3">
          <div className="flex items-center gap-2 text-xs font-semibold text-slate-100 uppercase tracking-wider">
            <Keyboard className="w-4 h-4 text-cyan-400" />
            {isEn ? "Keyboard Shortcuts" : "Shortcut Keyboard"}
          </div>
          <div className="divide-y divide-slate-800 rounded-lg bg-slate-950 border border-slate-800 px-3 text-xs">
            {shortcuts.map(([key, desc]) => (
              <div key={key} className="py-2.5 flex items-center justify-between gap-3">
                <span className="text-slate-300">{desc}</span>
                <kbd className="px-2 py-0.5 rounded bg-slate-800 border border-slate-700 font-mono text-[11px] text-cyan-300 shrink-0">
                  {key}
                </kbd>
              </div>
            ))}
          </div>
        </div>

        <div className="rounded-xl bg-slate-900 border border-slate-800 p-4 space-y-3">
          <div className="flex items-center gap-2 text-xs font-semibold text-slate-100 uppercase tracking-wider">
            <HelpCircle className="w-4 h-4 text-cyan-400" />
            {isEn ? "Key Concepts & FAQ" : "Kamus Istilah & FAQ"}
          </div>
          <div className="space-y-2.5">
            {glossary.map(([term, exp]) => (
              <div key={term} className="rounded-lg bg-slate-950 border border-slate-800 p-3 text-xs">
                <div className="font-semibold text-slate-100">{term}</div>
                <div className="text-[11px] text-slate-400 mt-0.5 leading-relaxed">{exp}</div>
              </div>
            ))}
          </div>
        </div>
      </div>

      {/* Open Source Links & Community Downloads Footer */}
      <div className="rounded-xl bg-slate-900 border border-slate-800 p-4 flex flex-wrap items-center justify-between gap-3 text-xs">
        <div className="flex items-center gap-3">
          <img src="/logo.png" alt="MyDevice" className="w-8 h-8 object-contain" />
          <div>
            <div className="font-bold text-slate-100 flex flex-wrap items-center gap-2">
              <span>MyDevice v3.0.1 — Open Source (MIT License)</span>
              {communityStats && (
                <>
                  <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-cyan-500/15 border border-cyan-500/30 text-cyan-300 text-[10px] font-semibold">
                    <Download className="w-3 h-3" />
                    {communityStats.totalDownloads.toLocaleString()}{" "}
                    {isEn ? "GitHub Downloads" : "Unduhan GitHub"}
                  </span>
                  {communityStats.stars > 0 && (
                    <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-amber-500/15 border border-amber-500/30 text-amber-300 text-[10px] font-semibold">
                      <Star className="w-3 h-3" />
                      {communityStats.stars.toLocaleString()} Stars
                    </span>
                  )}
                </>
              )}
            </div>
            <div className="text-[11px] text-slate-400">
              Built with Rust &amp; Tauri v2 by Mosyahi &middot; 100% local, zero telemetry
              {communityStats && communityStats.releasesCount > 0
                ? isEn
                  ? ` · ${communityStats.releasesCount} public releases`
                  : ` · ${communityStats.releasesCount} rilis publik`
                : ""}
            </div>
          </div>
        </div>
        <div className="flex flex-wrap gap-2">
          <button
            onClick={() => setShowSupportModal(true)}
            className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-amber-500/15 hover:bg-amber-500/25 border border-amber-500/40 text-amber-300 font-semibold transition cursor-pointer"
          >
            <Coffee className="w-3.5 h-3.5 text-amber-400" />
            {isEn ? "Support (Saweria)" : "Dukung (Saweria)"}
          </button>
          <button
            onClick={() =>
              api
                .openExternalUrl(
                  "https://github.com/mosyahi/mydevice/issues/new?template=bug_report.md"
                )
                .catch((e) => onToast("error", String(e)))
            }
            className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-slate-950 hover:bg-slate-800 border border-slate-800 text-slate-200 cursor-pointer"
          >
            <Bug className="w-3.5 h-3.5 text-rose-400" />
            {isEn ? "Report Bug" : "Laporkan Bug"}
          </button>
          <button
            onClick={() =>
              api
                .openExternalUrl(
                  "https://github.com/mosyahi/mydevice/issues/new?template=feature_request.md"
                )
                .catch((e) => onToast("error", String(e)))
            }
            className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-slate-950 hover:bg-slate-800 border border-slate-800 text-slate-200 cursor-pointer"
          >
            <Sparkles className="w-3.5 h-3.5 text-amber-400" />
            {isEn ? "Request Feature" : "Usulkan Fitur"}
          </button>
        </div>
      </div>

      {/* Optional Saweria Support Modal */}
      {showSupportModal && (
        <div
          onClick={() => setShowSupportModal(false)}
          className="fixed inset-0 z-50 bg-black/60 backdrop-blur-xs flex items-center justify-center p-4"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md rounded-2xl bg-slate-900 border border-slate-700 p-5 shadow-2xl space-y-4"
          >
            <div className="flex items-start justify-between gap-3">
              <div className="flex items-center gap-2.5">
                <div className="w-9 h-9 rounded-xl bg-amber-500/15 border border-amber-500/35 flex items-center justify-center shrink-0">
                  <Coffee className="w-4.5 h-4.5 text-amber-400" />
                </div>
                <div>
                  <h3 className="text-sm font-bold text-slate-50">
                    {isEn ? "Support MyDevice Development" : "Dukung Pengembangan MyDevice"}
                  </h3>
                  <p className="text-[11px] text-slate-400">
                    {isEn ? "100% optional · Zero ads, always open source" : "100% opsional · Tanpa iklan, selamanya open source"}
                  </p>
                </div>
              </div>
              <button
                onClick={() => setShowSupportModal(false)}
                className="p-1.5 rounded-lg hover:bg-slate-800 text-slate-400 hover:text-slate-100 cursor-pointer"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <p className="text-xs text-slate-300 leading-relaxed">
              {isEn
                ? "MyDevice will always remain free, local, and telemetry-free. If this app helps your daily workflow, your support via Saweria goes toward:"
                : "MyDevice akan selalu gratis, lokal, dan tanpa telemetri. Jika aplikasi ini membantu aktivitas harianmu, dukunganmu lewat Saweria membantu:"}
            </p>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5 text-xs">
              <div className="rounded-xl bg-slate-950 border border-slate-800 p-3">
                <div className="font-semibold text-slate-100">
                  {isEn ? "Windows Code Signing" : "Sertifikat Code Signing"}
                </div>
                <div className="text-[11px] text-slate-400 mt-0.5 leading-relaxed">
                  {isEn
                    ? "So future installers open cleanly without SmartScreen warnings."
                    : "Agar installer berikutnya bebas peringatan SmartScreen Windows."}
                </div>
              </div>
              <div className="rounded-xl bg-slate-950 border border-slate-800 p-3">
                <div className="font-semibold text-slate-100">
                  {isEn ? "Ongoing Maintenance" : "Pembaruan Rutin"}
                </div>
                <div className="text-[11px] text-slate-400 mt-0.5 leading-relaxed">
                  {isEn
                    ? "Hardware sensor improvements, new utilities, and bug fixes."
                    : "Riset sensor hardware baru, fitur utilitas, dan perbaikan bug."}
                </div>
              </div>
            </div>

            <div className="rounded-lg bg-slate-950 border border-slate-800 px-3 py-2 flex items-center justify-between gap-2 text-xs">
              <span className="font-mono text-amber-300 truncate">{saweriaUrl}</span>
              <button
                onClick={() => {
                  navigator.clipboard
                    .writeText(saweriaUrl)
                    .then(() =>
                      onToast(
                        "success",
                        isEn ? "Saweria link copied!" : "Link Saweria berhasil disalin!"
                      )
                    )
                    .catch(() => {});
                }}
                className="flex items-center gap-1 px-2 py-1 rounded bg-slate-800 hover:bg-slate-700 text-[11px] text-slate-200 cursor-pointer shrink-0"
              >
                <Copy className="w-3 h-3" />
                {isEn ? "Copy" : "Salin"}
              </button>
            </div>

            <div className="flex justify-end gap-2 pt-1">
              <button
                onClick={() => setShowSupportModal(false)}
                className="px-3.5 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 text-xs font-medium text-slate-200 cursor-pointer"
              >
                {isEn ? "Maybe Later" : "Nanti Saja"}
              </button>
              <button
                onClick={() => {
                  api.openExternalUrl(saweriaUrl).catch((e) => onToast("error", String(e)));
                  setShowSupportModal(false);
                }}
                className="flex items-center gap-1.5 px-4 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 text-slate-950 text-xs font-bold cursor-pointer"
              >
                <ExternalLink className="w-3.5 h-3.5" />
                {isEn ? "Open Saweria" : "Buka Saweria"}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
