import React, { useEffect, useRef, useState } from "react";
import {
  X,
  Stethoscope,
  RefreshCw,
  CheckCircle2,
  AlertTriangle,
  ShieldAlert,
  Cpu,
  MemoryStick,
  Thermometer,
  HardDrive,
  ArrowRight,
  Loader2,
} from "lucide-react";
import { api } from "../api";
import type { AppLanguage, DiagnosticFinding, DiagnosticReport, NavTab } from "../types";
import { formatBytes } from "../utils/format";

interface DiagnoseModalProps {
  language: AppLanguage;
  onClose: () => void;
  onNavigate: (tab: NavTab) => void;
  onTrimRam: () => Promise<void> | void;
  onToast: (type: "success" | "error" | "info", text: string) => void;
}

export const DiagnoseModal: React.FC<DiagnoseModalProps> = ({
  language,
  onClose,
  onNavigate,
  onTrimRam,
  onToast,
}) => {
  const en = language === "en";
  const [report, setReport] = useState<DiagnosticReport | null>(null);
  const [loading, setLoading] = useState(true);
  const [runningActionId, setRunningActionId] = useState<string | null>(null);
  const [confirmKillFinding, setConfirmKillFinding] = useState<DiagnosticFinding | null>(null);
  const mountedRef = useRef(true);
  const rescanTimerRef = useRef<number | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (rescanTimerRef.current != null) {
        window.clearTimeout(rescanTimerRef.current);
      }
    };
  }, []);

  const runDiagnose = async () => {
    setLoading(true);
    try {
      const res = await api.runQuickDiagnostics();
      if (mountedRef.current) setReport(res);
    } catch (e) {
      if (mountedRef.current) onToast("error", String(e));
    } finally {
      if (mountedRef.current) setLoading(false);
    }
  };

  useEffect(() => {
    runDiagnose();
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !runningActionId) {
        if (confirmKillFinding) {
          setConfirmKillFinding(null);
        } else {
          onClose();
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose, runningActionId, confirmKillFinding]);

  const executeKillApp = async (f: DiagnosticFinding) => {
    if (!f.actionTarget || runningActionId) return;
    setRunningActionId(f.id);
    try {
      const msg = await api.killAppByName(f.actionTarget);
      if (mountedRef.current) {
        onToast("success", msg);
        setConfirmKillFinding(null);
        rescanTimerRef.current = window.setTimeout(() => {
          if (mountedRef.current) runDiagnose();
        }, 450);
      }
    } catch (e) {
      if (mountedRef.current) onToast("error", String(e));
    } finally {
      if (mountedRef.current) setRunningActionId(null);
    }
  };

  const handleFindingAction = async (f: DiagnosticFinding) => {
    if (!f.actionId || runningActionId) return;
    if (f.actionId === "kill_app" && f.actionTarget) {
      setConfirmKillFinding(f);
      return;
    }
    setRunningActionId(f.id);
    try {
      if (f.actionId === "trim_ram") {
        await onTrimRam();
        await runDiagnose();
      } else if (f.actionId === "quick_clean") {
        const res = await api.runCleaner(["user_temp", "browser_cache"]);
        onToast(
          "success",
          en
            ? `Quick Clean freed ${formatBytes(res.freedBytes)} (${res.deletedFiles} files).`
            : `Quick Clean membebaskan ${formatBytes(res.freedBytes)} (${res.deletedFiles} file).`
        );
        await runDiagnose();
      } else if (f.actionId === "power_saver") {
        const plans = await api.getPowerPlans().catch(() => []);
        const saver =
          plans.find((p) => p.guid.toLowerCase() === "a1841308-3541-4fab-bc81-f71556f20b4a") ||
          plans.find((p) => p.name.toLowerCase().includes("saver") || p.name.toLowerCase().includes("hemat")) ||
          plans.find((p) => p.guid.toLowerCase() === "381b4222-f694-41f0-9685-ff5bb260df2e");
        if (saver) {
          const msg = await api.setPowerPlan(saver.guid);
          onToast("success", `${msg} (${saver.name})`);
        } else {
          onToast(
            "info",
            en
              ? "Power Saver plan is not exposed on this Modern Standby device."
              : "Power Saver tidak tersedia pada laptop Modern Standby ini."
          );
        }
        await runDiagnose();
      } else if (f.actionId === "open_startup") {
        onClose();
        onNavigate("security");
      } else if (f.actionId === "open_processes") {
        onClose();
        onNavigate("processes");
      }
    } catch (e) {
      if (mountedRef.current) onToast("error", String(e));
    } finally {
      if (mountedRef.current) setRunningActionId(null);
    }
  };

  return (
    <div
      onClick={() => !runningActionId && onClose()}
      className="fixed inset-0 z-50 bg-black/65 backdrop-blur-xs flex items-center justify-center p-4"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-2xl rounded-2xl bg-slate-900 border border-slate-700/90 shadow-2xl overflow-hidden flex flex-col max-h-[88vh]"
      >
        {/* Header */}
        <div className="px-5 py-4 border-b border-slate-800 flex items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <div className="w-9 h-9 rounded-xl bg-cyan-500/15 border border-cyan-500/30 flex items-center justify-center">
              <Stethoscope className="w-4.5 h-4.5 text-cyan-400" />
            </div>
            <div>
              <h3 className="text-sm font-bold text-slate-50">
                {en
                  ? 'Instant Diagnostic: "Why Is My PC Slow / Hot?"'
                  : 'Diagnosa Instan: "Kenapa Laptop Lemot / Panas?"'}
              </h3>
              <p className="text-[11px] text-slate-400">
                {en
                  ? "Correlates CPU, Thermal, RAM, Disk I/O, C: Space & Startup in < 50 ms (100% local)"
                  : "Korelasi cepat CPU, Suhu, RAM, Disk I/O, Ruang C: & Startup (< 50 ms, 100% lokal)"}
              </p>
            </div>
          </div>
          <div className="flex items-center gap-1.5">
            <button
              onClick={runDiagnose}
              disabled={loading || !!runningActionId}
              className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 disabled:opacity-50 text-xs font-medium text-slate-200 cursor-pointer"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${loading ? "animate-spin" : ""}`} />
              {en ? "Re-check" : "Cek Ulang"}
            </button>
            <button
              onClick={onClose}
              disabled={!!runningActionId}
              className="p-1.5 rounded-lg hover:bg-slate-800 text-slate-400 hover:text-slate-100 cursor-pointer"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Body */}
        <div className="p-5 overflow-y-auto space-y-4">
          {loading && !report ? (
            <div className="py-12 flex flex-col items-center justify-center gap-2 text-xs text-slate-400">
              <Loader2 className="w-6 h-6 text-cyan-400 animate-spin" />
              {en ? "Analyzing live hardware sensors..." : "Menganalisis sensor hardware..."}
            </div>
          ) : report ? (
            <>
              {/* Score & Verdict */}
              <div className="rounded-xl bg-slate-950 border border-slate-800 p-4 flex flex-wrap items-center gap-4">
                <div
                  className={`w-16 h-16 rounded-2xl flex flex-col items-center justify-center border font-bold shrink-0 ${
                    report.healthScore >= 85
                      ? "bg-emerald-500/15 border-emerald-500/40 text-emerald-300"
                      : report.healthScore >= 60
                      ? "bg-amber-500/15 border-amber-500/40 text-amber-300"
                      : "bg-rose-500/15 border-rose-500/40 text-rose-300"
                  }`}
                >
                  <span className="text-2xl leading-none tabular-nums">{report.healthScore}</span>
                  <span className="text-[10px] opacity-80">/100</span>
                </div>
                <div className="flex-1 min-w-[200px]">
                  <div className="text-base font-bold text-slate-50">{report.verdict}</div>
                  <p className="text-xs text-slate-400 mt-0.5 leading-relaxed">{report.summary}</p>
                </div>
                <span className="text-[10px] font-mono text-slate-500 self-start">
                  {report.generatedAt}
                </span>
              </div>

              {/* 4 Sensor Snapshot Pills */}
              <div className="grid grid-cols-2 sm:grid-cols-4 gap-2.5 text-xs">
                <div className="rounded-xl bg-slate-950 border border-slate-800 p-3">
                  <div className="flex items-center gap-1.5 text-[10px] text-slate-400 uppercase">
                    <Cpu className="w-3.5 h-3.5 text-cyan-400" /> CPU
                  </div>
                  <div className="text-sm font-bold text-slate-100 mt-1 tabular-nums">
                    {report.cpuUsage.toFixed(1)}%
                  </div>
                </div>
                <div className="rounded-xl bg-slate-950 border border-slate-800 p-3">
                  <div className="flex items-center gap-1.5 text-[10px] text-slate-400 uppercase">
                    <MemoryStick className="w-3.5 h-3.5 text-emerald-400" /> RAM
                  </div>
                  <div className="text-sm font-bold text-slate-100 mt-1 tabular-nums">
                    {report.ramPercent.toFixed(1)}%
                  </div>
                </div>
                <div className="rounded-xl bg-slate-950 border border-slate-800 p-3">
                  <div className="flex items-center gap-1.5 text-[10px] text-slate-400 uppercase">
                    <Thermometer className="w-3.5 h-3.5 text-amber-400" />{" "}
                    {en ? "Max Temp" : "Suhu Maks"}
                  </div>
                  <div className="text-sm font-bold text-slate-100 mt-1 tabular-nums">
                    {report.maxTempC != null ? `${report.maxTempC.toFixed(0)}°C` : "N/A"}
                  </div>
                </div>
                <div className="rounded-xl bg-slate-950 border border-slate-800 p-3">
                  <div className="flex items-center gap-1.5 text-[10px] text-slate-400 uppercase">
                    <HardDrive className="w-3.5 h-3.5 text-indigo-400" /> Disk I/O
                  </div>
                  <div className="text-sm font-bold text-slate-100 mt-1 tabular-nums">
                    {report.diskIoMbps.toFixed(1)} MB/s
                  </div>
                </div>
              </div>

              {/* Actionable Findings */}
              <div className="space-y-2.5">
                {report.findings.map((f) => {
                  const tone =
                    f.severity === "critical"
                      ? {
                          card: "bg-rose-950/30 border-rose-500/40",
                          icon: ShieldAlert,
                          iconColor: "text-rose-400",
                          btn: "bg-rose-600 hover:bg-rose-500 text-white",
                        }
                      : f.severity === "warning"
                      ? {
                          card: "bg-amber-950/25 border-amber-500/35",
                          icon: AlertTriangle,
                          iconColor: "text-amber-400",
                          btn: "bg-amber-600 hover:bg-amber-500 text-white",
                        }
                      : {
                          card: "bg-emerald-950/25 border-emerald-500/35",
                          icon: CheckCircle2,
                          iconColor: "text-emerald-400",
                          btn: "bg-slate-800 hover:bg-slate-700 text-slate-100",
                        };
                  const Icon = tone.icon;
                  const busy = runningActionId === f.id;
                  return (
                    <div
                      key={f.id}
                      className={`rounded-xl border p-4 flex flex-wrap items-start justify-between gap-3 ${tone.card}`}
                    >
                      <div className="flex items-start gap-2.5 flex-1 min-w-[220px]">
                        <Icon className={`w-4.5 h-4.5 shrink-0 mt-0.5 ${tone.iconColor}`} />
                        <div>
                          <div className="text-xs font-bold text-slate-100">{f.title}</div>
                          <p className="text-[11px] text-slate-300 mt-1 leading-relaxed">
                            {f.explanation}
                          </p>
                        </div>
                      </div>
                      {f.actionId && f.actionLabel && (
                        <button
                          disabled={!!runningActionId}
                          onClick={() => handleFindingAction(f)}
                          className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-[11px] font-semibold shrink-0 disabled:opacity-50 transition cursor-pointer ${tone.btn}`}
                        >
                          {busy ? (
                            <Loader2 className="w-3.5 h-3.5 animate-spin" />
                          ) : (
                            <ArrowRight className="w-3.5 h-3.5" />
                          )}
                          {f.actionLabel}
                        </button>
                      )}
                    </div>
                  );
                })}
              </div>
            </>
          ) : null}
        </div>
        {/* Safe Confirmation Banner before Force-Closing an App */}
        {confirmKillFinding && (
          <div className="px-5 py-3.5 bg-rose-950/60 border-t border-rose-500/40 flex flex-wrap items-center justify-between gap-3 text-xs">
            <div className="text-slate-200 leading-relaxed flex-1 min-w-[220px]">
              {en ? (
                <>
                  Force-close all windows of{" "}
                  <strong className="text-slate-50">{confirmKillFinding.actionTarget}</strong>? Any
                  unsaved work in this app may be lost.
                </>
              ) : (
                <>
                  Tutup paksa semua jendela{" "}
                  <strong className="text-slate-50">{confirmKillFinding.actionTarget}</strong>?
                  Pekerjaan yang belum disimpan di aplikasi ini bisa hilang.
                </>
              )}
            </div>
            <div className="flex items-center gap-2 shrink-0">
              <button
                disabled={runningActionId !== null}
                onClick={() => setConfirmKillFinding(null)}
                className="px-3 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 disabled:opacity-50 text-slate-200 font-medium cursor-pointer"
              >
                {en ? "Cancel" : "Batal"}
              </button>
              <button
                disabled={runningActionId !== null}
                onClick={() => executeKillApp(confirmKillFinding)}
                className="px-3 py-1.5 rounded-lg bg-rose-600 hover:bg-rose-500 disabled:opacity-50 text-white font-semibold cursor-pointer"
              >
                {runningActionId
                  ? en
                    ? "Closing..."
                    : "Menutup..."
                  : en
                  ? "Confirm Close App"
                  : "Ya, Tutup App"}
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
};
