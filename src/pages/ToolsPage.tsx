import React, { useEffect, useRef, useState } from "react";
import {
  BatteryCharging,
  Cpu,
  Globe,
  RefreshCw,
  Shield,
  Terminal,
  FileBarChart,
  Activity,
  Download,
  ShieldAlert,
  HardDrive,
  Zap,
  FileDown,
  Power,
  PictureInPicture2,
  Lock,
  RotateCcw,
  Rocket,
  Plus,
  Trash2,
  Moon,
  Flame,
  CheckCircle2,
  AlertTriangle,
  Loader2,
} from "lucide-react";
import { api } from "../api";
import type {
  AppLanguage,
  AutoBoosterConfig,
  BatteryHealthReport,
  DiskHealthInfo,
  HardwareSpec,
  PowerPlanInfo,
  PrivacyTweakItem,
  WakeLockReport,
} from "../types";

interface ToolsPageProps {
  language?: AppLanguage;
  boosterConfig: AutoBoosterConfig;
  activeBoostApp: string | null;
  onUpdateBooster: (
    updater: AutoBoosterConfig | ((prev: AutoBoosterConfig) => AutoBoosterConfig)
  ) => void;
  onToast: (type: "success" | "error" | "info", text: string) => void;
}

export const ToolsPage: React.FC<ToolsPageProps> = ({
  language = "id",
  boosterConfig,
  activeBoostApp,
  onUpdateBooster,
  onToast,
}) => {
  const en = language === "en";
  const [newRuleExe, setNewRuleExe] = useState("");
  const [newRuleLabel, setNewRuleLabel] = useState("");
  const [runningAppChoices, setRunningAppChoices] = useState<string[]>([]);
  const [loadingRunningApps, setLoadingRunningApps] = useState(false);
  const [hw, setHw] = useState<HardwareSpec | null>(null);
  const [battery, setBattery] = useState<BatteryHealthReport | null>(null);
  const [diskHealth, setDiskHealth] = useState<DiskHealthInfo[]>([]);
  const [powerPlans, setPowerPlans] = useState<PowerPlanInfo[]>([]);
  const [privacyTweaks, setPrivacyTweaks] = useState<PrivacyTweakItem[]>([]);
  const [autostart, setAutostart] = useState(false);
  const [loading, setLoading] = useState(true);
  const [exporting, setExporting] = useState(false);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [actionOutput, setActionOutput] = useState<string | null>(null);
  const [wakeLocks, setWakeLocks] = useState<WakeLockReport | null>(null);
  const [loadingWakeLocks, setLoadingWakeLocks] = useState(false);

  const handleScanWakeLocks = async () => {
    if (loadingWakeLocks) return;
    setLoadingWakeLocks(true);
    try {
      const report = await api.getWakeLocks();
      setWakeLocks(report);
      onToast(
        report.requiresAdmin ? "info" : report.activeCount > 0 ? "info" : "success",
        report.message
      );
    } catch (e) {
      onToast("error", String(e));
    } finally {
      setLoadingWakeLocks(false);
    }
  };

  const loadInfo = async () => {
    setLoading(true);
    try {
      const [h, b, dh, pp, auto, pt] = await Promise.all([
        api.getHardwareSpec().catch((e) => {
          onToast("error", String(e));
          return null;
        }),
        api.getBatteryHealth().catch(() => null),
        api.getDiskHealth().catch(() => []),
        api.getPowerPlans().catch(() => []),
        api.getAutostart().catch(() => false),
        api.getPrivacyTweaks().catch(() => []),
      ]);
      if (h) setHw(h);
      if (b) setBattery(b);
      setDiskHealth(dh);
      setPowerPlans(pp);
      setAutostart(auto);
      setPrivacyTweaks(pt);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    loadInfo();
  }, []);

  const prevLangRef = useRef<AppLanguage>(language);
  useEffect(() => {
    if (prevLangRef.current === language) return;
    prevLangRef.current = language;
    api
      .setAppLanguage(language)
      .then(() => api.getPrivacyTweaks())
      .then(setPrivacyTweaks)
      .catch(() => {});
  }, [language]);

  const triggerAction = async (action: string) => {
    try {
      const res = await api.runQuickAction(action);
      onToast(res.ok ? "success" : "error", res.message);
      if (res.output) setActionOutput(res.output);
    } catch (e) {
      onToast("error", String(e));
    }
  };

  const handleSwitchPowerPlan = async (plan: PowerPlanInfo) => {
    if (busyAction) return;
    setBusyAction(`plan:${plan.guid}`);
    try {
      const msg = await api.setPowerPlan(plan.guid);
      onToast("success", `${msg} (${plan.name})`);
      setPowerPlans(await api.getPowerPlans());
      setBattery(await api.getBatteryHealth());
    } catch (e) {
      onToast("error", String(e));
    } finally {
      setBusyAction(null);
    }
  };

  const handleToggleAutostart = async () => {
    if (busyAction) return;
    setBusyAction("autostart");
    try {
      const next = !autostart;
      const msg = await api.setAutostart(next);
      setAutostart(next);
      onToast("success", msg);
    } catch (e) {
      onToast("error", String(e));
    } finally {
      setBusyAction(null);
    }
  };

  const handleExportReport = async () => {
    setExporting(true);
    try {
      const path = await api.exportHealthReport();
      onToast(
        "success",
        en
          ? `Full health report generated & opened: ${path}`
          : `Laporan kesehatan lengkap dibuat & dibuka: ${path}`
      );
    } catch (e) {
      onToast("error", String(e));
    } finally {
      setExporting(false);
    }
  };

  const handleTogglePrivacyTweak = async (item: PrivacyTweakItem) => {
    if (busyAction) return;
    setBusyAction(`tweak:${item.id}`);
    try {
      const msg = await api.setPrivacyTweak(item.id, !item.isHardened);
      onToast("success", msg);
      setPrivacyTweaks(await api.getPrivacyTweaks());
    } catch (e) {
      onToast("error", String(e));
    } finally {
      setBusyAction(null);
    }
  };

  const handleRestorePrivacy = async () => {
    if (busyAction) return;
    setBusyAction("restore_privacy");
    try {
      const msg = await api.restorePrivacyDefaults();
      onToast("info", msg);
      setPrivacyTweaks(await api.getPrivacyTweaks());
    } catch (e) {
      onToast("error", String(e));
    } finally {
      setBusyAction(null);
    }
  };

  const handleScanRunningAppsForBooster = async () => {
    if (loadingRunningApps) return;
    setLoadingRunningApps(true);
    try {
      const procs = await api.getProcesses();
      const skip = new Set([
        "system",
        "system idle",
        "registry",
        "smss.exe",
        "csrss.exe",
        "wininit.exe",
        "services.exe",
        "lsass.exe",
        "winlogon.exe",
        "dwm.exe",
        "svchost.exe",
        "explorer.exe",
        "msmpeng.exe",
        "mydevice.exe",
        "msedgewebview2.exe",
        "conhost.exe",
        "runtimebroker.exe",
        "searchhost.exe",
        "sihost.exe",
        "taskhostw.exe",
        "ctfmon.exe",
        "fontdrvhost.exe",
        "shellexperiencehost.exe",
        "startmenuexperiencehost.exe",
        "textinputhost.exe",
        "audiodg.exe",
        "spoolsv.exe",
        "wudfhost.exe",
        "dllhost.exe",
        "memory compression",
      ]);
      const existing = new Set(boosterConfig.rules.map((r) => r.exeName.toLowerCase()));
      const seen = new Set<string>();
      const picked: string[] = [];
      for (const p of procs) {
        const name = p.name.trim();
        const lower = name.toLowerCase();
        if (!lower.endsWith(".exe") || skip.has(lower) || existing.has(lower) || seen.has(lower)) {
          continue;
        }
        // Only show user-space apps (skip core C:\Windows\System32 utilities)
        const exeLower = p.exePath.toLowerCase();
        if (exeLower.includes("\\windows\\system32\\") || exeLower.includes("\\windows\\syswow64\\")) {
          continue;
        }
        seen.add(lower);
        picked.push(name);
        if (picked.length >= 16) break;
      }
      setRunningAppChoices(picked);
      if (picked.length === 0) {
        onToast(
          "info",
          en
            ? "No additional user apps detected right now. You can pick any .exe manually."
            : "Tidak ada aplikasi tambahan yang sedang berjalan. Kamu bisa pilih file .exe manual."
        );
      }
    } catch (e) {
      onToast("error", String(e));
    } finally {
      setLoadingRunningApps(false);
    }
  };

  const handleAddBoosterRule = (rawExe?: string) => {
    const cleaned = (rawExe ?? newRuleExe)
      .trim()
      .replace(/^"+|"+$/g, "")
      .replace(/[\\/]+$/g, "");
    if (!cleaned) return;
    // Extract basename if user pasted or picked a full path
    const parts = cleaned.split(/[\\/]/);
    let exeName = parts[parts.length - 1].trim();
    if (!exeName) return;
    if (!exeName.toLowerCase().endsWith(".exe")) {
      exeName = `${exeName}.exe`;
    }
    const label =
      newRuleLabel.trim() || exeName.replace(/\.exe$/i, "");
    const exists = boosterConfig.rules.some(
      (r) => r.exeName.toLowerCase() === exeName.toLowerCase()
    );
    if (exists) {
      onToast(
        "info",
        en ? `${exeName} is already in Auto-Booster rules.` : `${exeName} sudah ada di daftar Auto-Booster.`
      );
      return;
    }
    onUpdateBooster((prev) => ({
      ...prev,
      rules: [
        ...prev.rules,
        {
          id: `custom_${Date.now()}`,
          label,
          exeName,
          category: "custom",
          enabled: true,
        },
      ],
    }));
    setNewRuleExe("");
    setNewRuleLabel("");
    onToast(
      "success",
      en ? `Added ${label} (${exeName}) to Auto-Booster.` : `${label} (${exeName}) ditambahkan ke Auto-Booster.`
    );
  };

  const quickActions = [
    {
      id: "flush_dns",
      title: "Flush DNS Cache",
      desc: en
        ? "Refresh Windows DNS resolver cache to fix slow or broken connections."
        : "Segarkan cache DNS Windows untuk atasi koneksi lambat/error.",
      icon: Globe,
    },
    {
      id: "battery_report",
      title: "Battery Report HTML",
      desc: en
        ? "Run powercfg /batteryreport and open the detailed battery report."
        : "Jalankan powercfg /batteryreport dan buka laporan detail baterai.",
      icon: FileBarChart,
    },
    {
      id: "defender_quick_scan",
      title: "Defender Quick Scan",
      desc: en
        ? "Start a Windows Defender Quick Scan in the background."
        : "Mulai pemindaian cepat Windows Defender di latar belakang.",
      icon: Shield,
    },
    {
      id: "open_windows_security",
      title: "Windows Security",
      desc: en
        ? "Open the built-in Windows Security dashboard directly."
        : "Akses langsung panel keamanan bawaan Windows.",
      icon: ShieldAlert,
    },
    {
      id: "open_windows_update",
      title: "Windows Update",
      desc: en
        ? "Check for the latest Windows security patches & drivers."
        : "Cek pembaruan keamanan & driver Windows terbaru.",
      icon: Download,
    },
    {
      id: "open_resource_monitor",
      title: "Resource Monitor",
      desc: en
        ? "Open Windows advanced I/O & network monitor (perfmon)."
        : "Buka monitor I/O & jaringan lanjutan Windows (perfmon).",
      icon: Activity,
    },
  ];

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-xl font-bold text-slate-50 tracking-tight">
            System Tools, SSD Health &amp; Power
          </h2>
          <p className="text-xs text-slate-400 mt-0.5">
            {en
              ? "1-Click Power Plans, SSD S.M.A.R.T., Windows Auto-Start, HTML Health Report & Hardware Specs"
              : "Power Plan 1-klik, SSD S.M.A.R.T., Auto-Start Windows, Export Laporan HTML & Spek Hardware"}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <button
            onClick={handleExportReport}
            disabled={exporting}
            className="flex items-center gap-1.5 px-3.5 py-2 rounded-lg bg-blue-600 hover:bg-blue-500 disabled:opacity-50 text-xs font-semibold text-white cursor-pointer"
          >
            <FileDown className="w-3.5 h-3.5" />
            {exporting
              ? en
                ? "Generating Report..."
                : "Membuat Laporan..."
              : "Export Health Report (HTML)"}
          </button>
          <button
            onClick={loadInfo}
            disabled={loading}
            className="flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-slate-900 hover:bg-slate-800 border border-slate-700 text-xs font-medium text-slate-200 cursor-pointer"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${loading ? "animate-spin" : ""}`} />
            Refresh
          </button>
        </div>
      </div>

      {/* Power Plan Switcher + Auto-Start + Mini Widget */}
      <div className="grid grid-cols-1 lg:grid-cols-3 gap-4">
        <div className="lg:col-span-2 rounded-2xl bg-slate-900/75 border border-slate-800/80 p-4 space-y-3">
          <div className="flex items-center gap-2 text-sm font-semibold text-slate-100">
            <Zap className="w-4 h-4 text-amber-400" />
            {en ? "1-Click Power Plan Switcher" : "1-Klik Power Plan Switcher"}
          </div>
          <div className="flex flex-wrap gap-2">
            {powerPlans.map((plan) => (
              <button
                key={plan.guid}
                disabled={busyAction !== null}
                onClick={() => handleSwitchPowerPlan(plan)}
                className={`px-3.5 py-2 rounded-xl text-xs font-semibold border transition disabled:opacity-50 cursor-pointer ${
                  plan.isActive
                    ? "bg-amber-500/20 text-amber-300 border-amber-500/45 shadow-sm"
                    : "bg-slate-950/70 hover:bg-slate-800 text-slate-300 border-slate-800"
                }`}
              >
                {plan.isActive ? "● " : ""}
                {plan.name}
              </button>
            ))}
            {powerPlans.length === 0 && (
              <span className="text-xs text-slate-500">
                {loading
                  ? en
                    ? "Loading power plans..."
                    : "Memuat daftar power plan..."
                  : en
                  ? "No Windows power plans detected."
                  : "Tidak ada daftar power plan yang terbaca."}
              </span>
            )}
          </div>
        </div>

        <div className="rounded-2xl bg-slate-900/75 border border-slate-800/80 p-4 flex flex-col justify-between gap-3">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-xs font-semibold text-slate-100">
              <Power className="w-4 h-4 text-emerald-400" />
              {en ? "Auto-Start with Windows" : "Auto-Start dengan Windows"}
            </div>
            <button
              disabled={busyAction !== null}
              onClick={handleToggleAutostart}
              className={`px-3 py-1 rounded-full text-[11px] font-bold transition disabled:opacity-50 cursor-pointer ${
                autostart
                  ? "bg-emerald-500/20 text-emerald-300 border border-emerald-500/40"
                  : "bg-slate-800 text-slate-400 border border-slate-700"
              }`}
            >
              {autostart ? (en ? "ON" : "AKTIF") : en ? "OFF" : "NONAKTIF"}
            </button>
          </div>
          <button
            onClick={() => api.toggleWidget().catch((e) => onToast("error", String(e)))}
            className="w-full flex items-center justify-center gap-2 px-3 py-2 rounded-xl bg-cyan-500/10 hover:bg-cyan-500/20 text-cyan-300 border border-cyan-500/30 text-xs font-semibold cursor-pointer"
          >
            <PictureInPicture2 className="w-3.5 h-3.5" />
            Toggle Mini Floating HUD Widget
          </button>
        </div>
      </div>

      {/* Auto-Booster / Smart App Rules */}
      <div className="rounded-xl bg-slate-900 border border-slate-800 p-5 space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-start gap-2.5">
            <Rocket className="w-4.5 h-4.5 text-amber-400 shrink-0 mt-0.5" />
            <div>
              <div className="flex items-center gap-2 flex-wrap">
                <span className="text-sm font-semibold text-slate-100">
                  {en ? "Auto-Booster (Smart App & Game Rules)" : "Auto-Booster (Aturan Game & App Berat)"}
                </span>
                {activeBoostApp ? (
                  <span className="px-2 py-0.5 rounded-full bg-amber-500/20 border border-amber-500/40 text-amber-300 text-[10px] font-bold">
                    {en ? `BOOSTING: ${activeBoostApp}` : `AKTIF: ${activeBoostApp}`}
                  </span>
                ) : boosterConfig.enabled ? (
                  <span className="px-2 py-0.5 rounded-full bg-emerald-500/15 border border-emerald-500/30 text-emerald-400 text-[10px] font-semibold">
                    {en
                      ? `Watching ${boosterConfig.rules.filter((r) => r.enabled).length} apps`
                      : `Siaga ${boosterConfig.rules.filter((r) => r.enabled).length} app`}
                  </span>
                ) : null}
              </div>
              <p className="text-[11px] text-slate-400 mt-0.5">
                {en
                  ? "Automatically switches to High Performance, trims idle RAM, and opens Mini HUD when you launch selected games or heavy apps — then restores everything when closed."
                  : "Otomatis aktifkan High Performance, Trim RAM & buka Mini HUD saat kamu membuka game atau aplikasi berat pilihan — lalu otomatis kembali normal saat ditutup."}
              </p>
            </div>
          </div>
          <button
            onClick={() =>
              onUpdateBooster((prev) => ({ ...prev, enabled: !prev.enabled }))
            }
            className={`px-3.5 py-1.5 rounded-full text-xs font-bold border transition cursor-pointer shrink-0 ${
              boosterConfig.enabled
                ? "bg-emerald-500/20 text-emerald-300 border-emerald-500/40"
                : "bg-slate-800 text-slate-400 border-slate-700 hover:text-slate-200"
            }`}
          >
            {boosterConfig.enabled ? (en ? "ENABLED" : "AKTIF") : en ? "OFF" : "NONAKTIF"}
          </button>
        </div>

        {/* Auto-Booster Actions Strip */}
        <div className="flex flex-wrap gap-3 text-xs">
          {(
            [
              ["autoHighPerformance", en ? "High Performance Plan" : "Power High Performance"],
              ["autoTrimRam", en ? "Safe RAM Trim" : "Trim RAM Aman"],
              ["autoShowHud", en ? "Show Mini HUD" : "Tampilkan Mini HUD"],
              ["muteAlerts", en ? "Mute Non-Critical Alerts" : "Redam Alert Non-Kritis"],
            ] as const
          ).map(([field, label]) => (
            <label
              key={field}
              className="flex items-center gap-2 px-3 py-1.5 rounded-lg bg-slate-950 border border-slate-800 text-slate-300 cursor-pointer select-none"
            >
              <input
                type="checkbox"
                checked={boosterConfig[field]}
                onChange={(e) =>
                  onUpdateBooster((prev) => ({ ...prev, [field]: e.target.checked }))
                }
                className="accent-amber-500"
              />
              {label}
            </label>
          ))}
        </div>

        {/* User Rule Chips (only apps added by user — zero fake hardcoded presets) */}
        {boosterConfig.rules.length === 0 ? (
          <div className="rounded-xl bg-slate-950/70 border border-dashed border-slate-800 p-3.5 text-xs text-slate-400">
            {en
              ? "No apps added yet. Click 'From Running Apps' or 'Pick .exe...' below to add only the games or heavy apps installed on your PC."
              : "Belum ada aplikasi di daftar Auto-Booster. Klik 'Dari App Berjalan' atau 'Pilih .exe...' di bawah untuk menambahkan game atau aplikasi berat milikmu sendiri."}
          </div>
        ) : (
          <div className="flex flex-wrap gap-2">
            {boosterConfig.rules.map((rule) => (
              <div
                key={rule.id}
                className={`inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg border text-xs transition ${
                  rule.enabled
                    ? "bg-amber-500/10 border-amber-500/35 text-slate-100"
                    : "bg-slate-950 border-slate-800 text-slate-500"
                }`}
              >
                <button
                  type="button"
                  onClick={() =>
                    onUpdateBooster((prev) => ({
                      ...prev,
                      rules: prev.rules.map((r) =>
                        r.id === rule.id ? { ...r, enabled: !r.enabled } : r
                      ),
                    }))
                  }
                  className="flex items-center gap-1.5 cursor-pointer"
                  title={rule.exeName}
                >
                  <span
                    className={`w-2 h-2 rounded-full ${
                      rule.enabled ? "bg-amber-400" : "bg-slate-600"
                    }`}
                  />
                  <span className="font-medium">{rule.label}</span>
                  <span className="font-mono text-[10px] opacity-65">({rule.exeName})</span>
                </button>
                <button
                  type="button"
                  onClick={() =>
                    onUpdateBooster((prev) => ({
                      ...prev,
                      rules: prev.rules.filter((r) => r.id !== rule.id),
                    }))
                  }
                  title={en ? "Remove rule" : "Hapus aturan"}
                  className="p-0.5 rounded hover:bg-rose-500/20 text-slate-500 hover:text-rose-400 cursor-pointer"
                >
                  <Trash2 className="w-3 h-3" />
                </button>
              </div>
            ))}
          </div>
        )}

        {/* Running Apps Quick Picker (only real apps currently open on this PC) */}
        {runningAppChoices.length > 0 && (
          <div className="rounded-xl bg-slate-950/80 border border-slate-800 p-3 space-y-2">
            <div className="flex items-center justify-between text-[11px] text-slate-400">
              <span>
                {en
                  ? "Click any running app on your PC to add:"
                  : "Klik aplikasi yang sedang berjalan di PC ini untuk menambahkan:"}
              </span>
              <button
                type="button"
                onClick={() => setRunningAppChoices([])}
                className="text-slate-500 hover:text-slate-200 cursor-pointer"
              >
                {en ? "Hide" : "Tutup"}
              </button>
            </div>
            <div className="flex flex-wrap gap-1.5">
              {runningAppChoices.map((exe) => (
                <button
                  key={exe}
                  type="button"
                  onClick={() => {
                    handleAddBoosterRule(exe);
                    setRunningAppChoices((prev) => prev.filter((x) => x !== exe));
                  }}
                  className="px-2.5 py-1 rounded-lg bg-slate-900 hover:bg-amber-500/20 border border-slate-700 hover:border-amber-500/40 text-[11px] font-mono text-slate-200 cursor-pointer"
                >
                  + {exe}
                </button>
              ))}
            </div>
          </div>
        )}

        {/* Add Custom Rule */}
        <div className="flex flex-wrap items-center gap-2 pt-1">
          <button
            type="button"
            disabled={loadingRunningApps}
            onClick={handleScanRunningAppsForBooster}
            className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 disabled:opacity-50 border border-slate-700 text-xs font-medium text-slate-200 cursor-pointer"
          >
            {loadingRunningApps ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <Activity className="w-3.5 h-3.5 text-amber-400" />
            )}
            {en ? "From Running Apps" : "Dari App Berjalan"}
          </button>
          <input
            type="text"
            value={newRuleLabel}
            onChange={(e) => setNewRuleLabel(e.target.value)}
            placeholder={en ? "App name (optional, e.g. Elden Ring)" : "Nama app (opsional, misal Elden Ring)"}
            className="w-44 px-3 py-1.5 rounded-lg bg-slate-950 border border-slate-800 text-xs text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-amber-500/50"
          />
          <input
            type="text"
            value={newRuleExe}
            onChange={(e) => setNewRuleExe(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && handleAddBoosterRule()}
            placeholder={en ? "Process exe (e.g. eldenring.exe)" : "Nama file .exe (misal eldenring.exe)"}
            className="flex-1 min-w-[200px] px-3 py-1.5 rounded-lg bg-slate-950 border border-slate-800 text-xs font-mono text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-amber-500/50"
          />
          <button
            type="button"
            onClick={async () => {
              const picked = await api.pickFile(
                en ? "Select Game or App (.exe)" : "Pilih Game atau Aplikasi (.exe)"
              );
              if (picked) handleAddBoosterRule(picked);
            }}
            className="px-3 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs font-medium text-slate-200 cursor-pointer"
          >
            {en ? "Browse .exe..." : "Pilih .exe..."}
          </button>
          <button
            type="button"
            onClick={() => handleAddBoosterRule()}
            className="inline-flex items-center gap-1 px-3 py-1.5 rounded-lg bg-amber-600 hover:bg-amber-500 text-xs font-semibold text-white cursor-pointer"
          >
            <Plus className="w-3.5 h-3.5" />
            {en ? "Add Rule" : "Tambah"}
          </button>
        </div>
      </div>

      {/* Windows Privacy & Telemetry Tweaker (100% Reversible HKCU) */}
      <div className="rounded-xl bg-slate-900 border border-slate-800 p-5 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 text-sm font-semibold text-slate-100">
            <Lock className="w-4 h-4 text-emerald-400" />
            Windows Privacy &amp; Telemetry Tweaker
          </div>
          <button
            disabled={busyAction !== null}
            onClick={handleRestorePrivacy}
            className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-slate-950 hover:bg-slate-800 disabled:opacity-50 border border-slate-800 text-[11px] font-medium text-slate-300 cursor-pointer"
          >
            <RotateCcw className="w-3 h-3" />
            {en ? "Restore Windows Defaults" : "Restore Default Windows"}
          </button>
        </div>
        <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
          {privacyTweaks.map((tw) => (
            <div
              key={tw.id}
              className="rounded-lg bg-slate-950 border border-slate-800 p-3.5 flex items-start justify-between gap-3 text-xs"
            >
              <div className="min-w-0">
                <div className="font-semibold text-slate-100">{tw.title}</div>
                <p className="text-[11px] text-slate-400 mt-0.5 leading-relaxed">
                  {tw.description}
                </p>
              </div>
              <button
                disabled={busyAction !== null}
                onClick={() => handleTogglePrivacyTweak(tw)}
                className={`px-2.5 py-1 rounded-md text-[10px] font-bold border shrink-0 disabled:opacity-50 cursor-pointer transition ${
                  tw.isHardened
                    ? "bg-emerald-500/15 text-emerald-400 border-emerald-500/35"
                    : "bg-slate-800 text-slate-300 border-slate-700 hover:bg-slate-700"
                }`}
              >
                {tw.isHardened ? (en ? "Active" : "Aktif") : "Default"}
              </button>
            </div>
          ))}
        </div>
      </div>

      {/* SSD / Disk Health (S.M.A.R.T.) */}
      <div className="rounded-2xl bg-slate-900/75 border border-slate-800/80 p-5 space-y-3">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2 text-sm font-semibold text-slate-100">
            <HardDrive className="w-4.5 h-4.5 text-cyan-400" />
            {en ? "SSD / HDD Health (S.M.A.R.T.)" : "Kesehatan SSD / HDD (S.M.A.R.T.)"}
          </div>
          <span className="text-[11px] text-slate-500">
            {en
              ? "Wear & temperature details work best as Administrator"
              : "Detail wear & suhu optimal dengan hak Admin"}
          </span>
        </div>
        <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
          {diskHealth.map((d, idx) => (
            <div
              key={`${d.friendlyName}-${idx}`}
              className="rounded-xl bg-slate-950/65 border border-slate-800/80 p-4 space-y-2 text-xs"
            >
              <div className="flex items-center justify-between gap-2">
                <div className="font-bold text-slate-100 truncate">{d.friendlyName}</div>
                <span
                  className={`px-2 py-0.5 rounded-full text-[10px] font-bold ${
                    d.healthStatus.toLowerCase() === "healthy"
                      ? "bg-emerald-500/15 text-emerald-400"
                      : "bg-amber-500/15 text-amber-300"
                  }`}
                >
                  {d.healthStatus}
                </span>
              </div>
              <div className="text-[11px] text-slate-400">
                {d.mediaType} &middot; {d.busType} &middot; {d.sizeGb} GB
              </div>
              <div className="grid grid-cols-3 gap-2 pt-1 text-[11px]">
                <div className="rounded-lg bg-slate-900 p-2">
                  <div className="text-slate-500">{en ? "Temp" : "Suhu"}</div>
                  <div className="font-bold text-amber-300">
                    {d.temperatureC != null ? `${d.temperatureC}°C` : "-"}
                  </div>
                </div>
                <div className="rounded-lg bg-slate-900 p-2">
                  <div className="text-slate-500">Wear Level</div>
                  <div className="font-bold text-cyan-300">
                    {d.wearPercent != null ? `${d.wearPercent}%` : "-"}
                  </div>
                </div>
                <div className="rounded-lg bg-slate-900 p-2">
                  <div className="text-slate-500">{en ? "Power-On Hours" : "Jam Nyala"}</div>
                  <div className="font-bold text-slate-200">
                    {d.powerOnHours != null
                      ? `${d.powerOnHours.toLocaleString()} ${en ? "hrs" : "jam"}`
                      : "-"}
                  </div>
                </div>
              </div>
            </div>
          ))}
          {diskHealth.length === 0 && (
            <div className="col-span-full text-xs text-slate-500">
              {en
                ? "Physical S.M.A.R.T. data unavailable or requires Administrator privileges."
                : "Data fisik S.M.A.R.T. tidak tersedia atau memerlukan hak Administrator."}
            </div>
          )}
        </div>
      </div>

      {/* Quick Actions */}
      <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3.5">
        {quickActions.map((act) => {
          const Icon = act.icon;
          return (
            <button
              key={act.id}
              onClick={() => triggerAction(act.id)}
              className="rounded-2xl bg-slate-900/75 hover:bg-slate-800/80 border border-slate-800/80 hover:border-cyan-500/40 p-4 text-left transition cursor-pointer group"
            >
              <div className="flex items-center gap-2.5">
                <div className="w-9 h-9 rounded-xl bg-cyan-500/10 border border-cyan-500/20 flex items-center justify-center group-hover:bg-cyan-500/20 transition">
                  <Icon className="w-4.5 h-4.5 text-cyan-400" />
                </div>
                <div className="font-semibold text-sm text-slate-100">{act.title}</div>
              </div>
              <p className="text-[11px] text-slate-400 mt-2 leading-relaxed">{act.desc}</p>
            </button>
          );
        })}
      </div>

      {actionOutput && (
        <div className="rounded-xl bg-slate-950 border border-slate-800 p-3.5 text-xs font-mono text-emerald-300 flex items-start gap-2">
          <Terminal className="w-4 h-4 shrink-0 mt-0.5 text-slate-500" />
          <pre className="whitespace-pre-wrap break-all">{actionOutput}</pre>
        </div>
      )}

      {/* Battery Health & Hardware Specs */}
      <div className="grid grid-cols-1 xl:grid-cols-2 gap-4">
        <div className="rounded-2xl bg-slate-900/75 border border-slate-800/80 p-5 space-y-4">
          <div className="flex items-center gap-2 text-sm font-semibold text-slate-100">
            <BatteryCharging className="w-4.5 h-4.5 text-emerald-400" />
            {en ? "Battery Health & Power Plan" : "Kesehatan Baterai & Power Plan"}
          </div>
          {battery ? (
            <div className="space-y-3 text-xs">
              <div className="grid grid-cols-3 gap-2.5">
                <div className="rounded-xl bg-slate-950/70 border border-slate-800 p-3">
                  <div className="text-slate-400 text-[11px]">Status / Level</div>
                  <div className="text-base font-bold text-emerald-400 mt-0.5">
                    {battery.hasBattery ? (
                      <>
                        {battery.chargePercent}%{" "}
                        <span className="text-[11px] font-normal text-slate-300">
                          ({battery.status})
                        </span>
                      </>
                    ) : (
                      <span className="text-sm text-slate-200">AC Power</span>
                    )}
                  </div>
                </div>
                <div className="rounded-xl bg-slate-950/70 border border-slate-800 p-3">
                  <div className="text-slate-400 text-[11px]">Battery Health</div>
                  <div className="text-base font-bold text-cyan-300 mt-0.5">
                    {battery.healthPercent != null ? `${battery.healthPercent}%` : "N/A"}
                  </div>
                </div>
                <div className="rounded-xl bg-slate-950/70 border border-slate-800 p-3">
                  <div className="text-slate-400 text-[11px] flex items-center gap-1">
                    <Flame className="w-3 h-3 text-amber-400" />
                    {en ? "Power Draw" : "Daya Watt"}
                  </div>
                  <div className="mt-0.5 flex items-center gap-1.5 flex-wrap">
                    <span
                      className={`text-base font-bold font-mono ${
                        battery.drainLevel === "heavy"
                          ? "text-rose-400"
                          : battery.drainLevel === "eco" || battery.drainLevel === "charging"
                          ? "text-emerald-400"
                          : "text-amber-300"
                      }`}
                    >
                      {battery.powerWatts != null
                        ? `${battery.drainLevel === "charging" ? "+" : "-"}${battery.powerWatts.toFixed(1)} W`
                        : "AC / N/A"}
                    </span>
                    {battery.drainLevel && battery.drainLevel !== "ac" && (
                      <span
                        className={`px-1.5 py-0.5 rounded text-[9px] font-bold uppercase ${
                          battery.drainLevel === "heavy"
                            ? "bg-rose-500/20 text-rose-300"
                            : battery.drainLevel === "eco"
                            ? "bg-emerald-500/20 text-emerald-300"
                            : battery.drainLevel === "charging"
                            ? "bg-cyan-500/20 text-cyan-300"
                            : "bg-amber-500/20 text-amber-300"
                        }`}
                      >
                        {battery.drainLevel === "eco"
                          ? en
                            ? "Eco"
                            : "Hemat"
                          : battery.drainLevel === "heavy"
                          ? en
                            ? "Heavy"
                            : "Boros"
                          : battery.drainLevel === "charging"
                          ? en
                            ? "Charging"
                            : "Isi Daya"
                          : "Normal"}
                      </span>
                    )}
                  </div>
                </div>
              </div>
              <div className="divide-y divide-slate-800/70 rounded-xl bg-slate-950/50 border border-slate-800/70 px-3.5">
                <div className="py-2.5 flex justify-between">
                  <span className="text-slate-400">
                    {en ? "Active Power Plan" : "Power Plan Aktif"}
                  </span>
                  <span className="text-slate-100 font-medium">{battery.powerPlan}</span>
                </div>
                {battery.voltageMv != null && (
                  <div className="py-2.5 flex justify-between">
                    <span className="text-slate-400">
                      {en ? "Live Voltage / Rate" : "Tegangan & Laju Daya"}
                    </span>
                    <span className="text-slate-100 font-mono">
                      {(battery.voltageMv / 1000).toFixed(2)} V
                      {battery.dischargeRateMw
                        ? ` · -${battery.dischargeRateMw.toLocaleString()} mW`
                        : battery.chargeRateMw
                        ? ` · +${battery.chargeRateMw.toLocaleString()} mW`
                        : ""}
                    </span>
                  </div>
                )}
                {battery.remainingCapacityMwh != null && (
                  <div className="py-2.5 flex justify-between">
                    <span className="text-slate-400">
                      {en ? "Remaining Capacity" : "Sisa Kapasitas"}
                    </span>
                    <span className="text-slate-100 font-mono">
                      {battery.remainingCapacityMwh.toLocaleString()} mWh
                    </span>
                  </div>
                )}
                <div className="py-2.5 flex justify-between">
                  <span className="text-slate-400">Design Capacity</span>
                  <span className="text-slate-100 font-mono">
                    {battery.designCapacityMwh
                      ? `${battery.designCapacityMwh.toLocaleString()} mWh`
                      : "-"}
                  </span>
                </div>
                <div className="py-2.5 flex justify-between">
                  <span className="text-slate-400">Full Charge Capacity</span>
                  <span className="text-slate-100 font-mono">
                    {battery.fullChargeCapacityMwh
                      ? `${battery.fullChargeCapacityMwh.toLocaleString()} mWh`
                      : "-"}
                  </span>
                </div>
                <div className="py-2.5 flex justify-between">
                  <span className="text-slate-400">Cycle Count</span>
                  <span className="text-slate-100 font-mono">
                    {battery.cycleCount != null ? battery.cycleCount : "-"}
                  </span>
                </div>
              </div>
              <div className="pt-2 border-t border-slate-800/80 space-y-2.5">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2 text-xs font-bold text-slate-100">
                    <Moon className="w-4 h-4 text-violet-400" />
                    {en
                      ? "Insomnia / Wake-Lock Detective"
                      : "Detektif Insomnia (Penghalang Sleep)"}
                  </div>
                  <button
                    onClick={handleScanWakeLocks}
                    disabled={loadingWakeLocks}
                    className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-violet-500/20 hover:bg-violet-500/30 disabled:opacity-50 text-violet-200 border border-violet-500/35 text-[11px] font-semibold cursor-pointer"
                  >
                    {loadingWakeLocks ? (
                      <Loader2 className="w-3 h-3 animate-spin" />
                    ) : (
                      <Moon className="w-3 h-3" />
                    )}
                    {loadingWakeLocks
                      ? en
                        ? "Checking..."
                        : "Mengecek..."
                      : en
                      ? "Scan Sleep Blockers"
                      : "Cek Penghalang Tidur"}
                  </button>
                </div>
                <p className="text-[11px] text-slate-400">
                  {en
                    ? "Finds apps or drivers keeping your screen awake or preventing Sleep mode (powercfg /requests)."
                    : "Mendeteksi aplikasi atau driver yang bikin layar nyala terus atau laptop gagal tidur (powercfg /requests)."}
                </p>

                {wakeLocks && (
                  <div className="space-y-2">
                    {wakeLocks.requiresAdmin ? (
                      <div className="rounded-xl bg-amber-500/10 border border-amber-500/30 p-3 flex items-start gap-2 text-[11px] text-amber-200">
                        <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5 text-amber-400" />
                        <span>{wakeLocks.message}</span>
                      </div>
                    ) : wakeLocks.entries.length === 0 ? (
                      <div className="rounded-xl bg-emerald-500/10 border border-emerald-500/25 p-3 flex items-center gap-2 text-[11px] text-emerald-300">
                        <CheckCircle2 className="w-4 h-4 shrink-0" />
                        <span>{wakeLocks.message}</span>
                      </div>
                    ) : (
                      <div className="space-y-1.5 max-h-[200px] overflow-auto pr-1">
                        {wakeLocks.entries.map((wl, i) => (
                          <div
                            key={`${wl.category}-${wl.name}-${i}`}
                            className="rounded-xl bg-slate-950/80 border border-violet-500/25 p-2.5 text-[11px] space-y-0.5"
                          >
                            <div className="flex flex-wrap items-center gap-2">
                              <span className="px-1.5 py-0.5 rounded bg-violet-500/20 text-violet-300 font-bold text-[10px]">
                                {wl.category}
                              </span>
                              <span className="font-bold text-slate-100">{wl.name}</span>
                              <span className="text-[10px] text-slate-500">({wl.callerType})</span>
                            </div>
                            {wl.reason && <div className="text-slate-300">{wl.reason}</div>}
                            {wl.path && wl.path !== wl.name && (
                              <div className="text-[10px] font-mono text-slate-500 truncate">
                                {wl.path}
                              </div>
                            )}
                          </div>
                        ))}
                      </div>
                    )}
                  </div>
                )}
              </div>
            </div>
          ) : (
            <div className="text-xs text-slate-500">
              {loading
                ? en
                  ? "Loading battery information..."
                  : "Memuat informasi baterai..."
                : en
                ? "Battery information unavailable on this device."
                : "Informasi baterai tidak tersedia di perangkat ini."}
            </div>
          )}
        </div>

        <div className="rounded-2xl bg-slate-900/75 border border-slate-800/80 p-5 space-y-4">
          <div className="flex items-center gap-2 text-sm font-semibold text-slate-100">
            <Cpu className="w-4.5 h-4.5 text-cyan-400" />
            {en ? "Hardware Specifications" : "Spesifikasi Perangkat"}
          </div>
          {hw ? (
            <div className="divide-y divide-slate-800/70 rounded-xl bg-slate-950/50 border border-slate-800/70 px-3.5 text-xs">
              {[
                [en ? "Device" : "Perangkat", `${hw.manufacturer} ${hw.model}`.trim()],
                ["CPU", hw.cpu],
                ["GPU", hw.gpu.join(" / ") || "-"],
                ["RAM", hw.ramSummary],
                ["Motherboard", hw.motherboard || "-"],
                ["BIOS", hw.bios || "-"],
                ["OS", `${hw.osName} (${hw.osBuild})`],
                [en ? "Local IPv4" : "IPv4 Lokal", hw.ipv4Addresses.join(", ") || "-"],
              ].map(([k, v]) => (
                <div key={k} className="py-2.5 flex justify-between gap-4">
                  <span className="text-slate-400 shrink-0">{k}</span>
                  <span className="text-slate-100 text-right font-medium break-words">{v}</span>
                </div>
              ))}
            </div>
          ) : (
            <div className="text-xs text-slate-500">
              {loading
                ? en
                  ? "Loading hardware specifications..."
                  : "Memuat spesifikasi hardware..."
                : en
                ? "Hardware specifications unavailable. Click Refresh to retry."
                : "Spesifikasi hardware gagal dimuat. Klik Refresh untuk mencoba lagi."}
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
