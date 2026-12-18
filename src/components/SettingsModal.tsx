import React, { useEffect, useState } from "react";
import { X, Palette, Bell, Gauge, Keyboard, Sun, Moon, Globe, KeyRound } from "lucide-react";
import type { SettingsUpdater } from "./AuthGate";
import type { AccentTheme, AppSettings } from "../types";
import { POLL_INTERVAL_OPTIONS_MS } from "../utils/settings";

interface SettingsModalProps {
  settings: AppSettings;
  /** Account signed in to the web UI. */
  username: string;
  onChange: (updater: SettingsUpdater) => void;
  onClose: () => void;
}

const ACCENTS: { id: AccentTheme; label: string; dot: string }[] = [
  { id: "cyan", label: "Steel Blue", dot: "bg-[#3b82f6]" },
  { id: "emerald", label: "Emerald", dot: "bg-[#10b981]" },
  { id: "amber", label: "Amber", dot: "bg-[#f59e0b]" },
  { id: "violet", label: "Indigo", dot: "bg-[#6366f1]" },
];

type ThresholdField = "ramAlertThreshold" | "cpuAlertThreshold" | "diskAlertPercent";

const THRESHOLDS: { field: ThresholdField; label: string; min: number; max: number }[] = [
  { field: "ramAlertThreshold", label: "RAM > (%)", min: 50, max: 99 },
  { field: "cpuAlertThreshold", label: "CPU > (%)", min: 50, max: 100 },
  { field: "diskAlertPercent", label: "Disk > (%)", min: 50, max: 99 },
];

export const SettingsModal: React.FC<SettingsModalProps> = ({
  settings,
  username,
  onChange,
  onClose,
}) => {
  const en = settings.language === "en";
  const [drafts, setDrafts] = useState<Record<ThresholdField, string>>({
    ramAlertThreshold: String(settings.ramAlertThreshold),
    cpuAlertThreshold: String(settings.cpuAlertThreshold),
    diskAlertPercent: String(settings.diskAlertPercent),
  });

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  // Invalid or out-of-range input falls back to the nearest allowed value when the field loses focus.
  const commitThreshold = (field: ThresholdField, min: number, max: number) => {
    const raw = drafts[field];
    const parsed = Math.round(Number(raw));
    const safe =
      raw.trim() !== "" && Number.isFinite(parsed)
        ? Math.min(max, Math.max(min, parsed))
        : settings[field];
    setDrafts((prev) => ({ ...prev, [field]: String(safe) }));
    if (settings[field] !== safe) onChange((prev) => ({ ...prev, [field]: safe }));
  };

  const pollLabel = (ms: number) => {
    const secs = ms / 1000;
    if (ms === POLL_INTERVAL_OPTIONS_MS[0]) return en ? `Fast (${secs}s)` : `Cepat (${secs}s)`;
    if (ms === POLL_INTERVAL_OPTIONS_MS[2]) return en ? `Eco (${secs}s)` : `Hemat (${secs}s)`;
    return `Normal (${secs}s)`;
  };

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 bg-black/60 backdrop-blur-xs flex items-center justify-center p-4"
    >
      <div
        role="dialog"
        aria-modal="true"
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-lg rounded-xl bg-slate-900 border border-slate-800 p-5 shadow-2xl space-y-4 max-h-[88vh] overflow-y-auto"
      >
        <div className="flex items-center justify-between border-b border-slate-800 pb-3">
          <div>
            <h3 className="text-sm font-bold text-slate-50">{en ? "Settings" : "Pengaturan"}</h3>
            <p className="text-[11px] text-slate-500 mt-0.5">
              {en
                ? "Saved in this browser only."
                : "Disimpan hanya di browser ini."}
            </p>
          </div>
          <button
            onClick={onClose}
            aria-label={en ? "Close" : "Tutup"}
            className="p-1.5 rounded-lg hover:bg-slate-800 text-slate-400 cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Appearance */}
        <div className="space-y-2.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="flex items-center gap-2 text-xs font-semibold text-slate-200">
              <Palette className="w-4 h-4 text-cyan-400" />
              {en ? "Appearance" : "Tampilan"}
            </span>
            <div className="flex items-center gap-1.5">
              <button
                onClick={() =>
                  onChange((prev) => ({ ...prev, language: prev.language === "id" ? "en" : "id" }))
                }
                className="flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-slate-950 hover:bg-slate-800 border border-slate-800 text-xs font-medium text-slate-200 cursor-pointer"
              >
                <Globe className="w-3.5 h-3.5 text-slate-400" />
                {settings.language === "id" ? "Indonesia" : "English"}
              </button>
              <button
                onClick={() => onChange((prev) => ({ ...prev, lightMode: !prev.lightMode }))}
                className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-slate-950 hover:bg-slate-800 border border-slate-800 text-xs font-medium text-slate-200 cursor-pointer"
              >
                {settings.lightMode ? (
                  <Sun className="w-3.5 h-3.5 text-amber-500" />
                ) : (
                  <Moon className="w-3.5 h-3.5 text-cyan-400" />
                )}
                {settings.lightMode ? (en ? "Light" : "Terang") : en ? "Dark" : "Gelap"}
              </button>
            </div>
          </div>
          <div className="grid grid-cols-2 gap-2">
            {ACCENTS.map((a) => (
              <button
                key={a.id}
                onClick={() => onChange((prev) => ({ ...prev, theme: a.id }))}
                className={`flex items-center gap-2 px-3 py-2 rounded-lg border text-xs font-medium cursor-pointer transition ${
                  settings.theme === a.id
                    ? "bg-slate-800 border-cyan-500/60 text-slate-50 font-semibold"
                    : "bg-slate-950 border-slate-800 text-slate-400 hover:text-slate-200"
                }`}
              >
                <span className={`w-2.5 h-2.5 rounded-full ${a.dot}`} />
                {a.label}
              </button>
            ))}
          </div>
        </div>

        {/* Refresh interval */}
        <div className="space-y-2">
          <div className="flex items-center gap-2 text-xs font-semibold text-slate-200">
            <Gauge className="w-4 h-4 text-cyan-400" />
            {en ? "Live refresh interval" : "Interval pembaruan langsung"}
          </div>
          <div className="grid grid-cols-3 gap-2">
            {POLL_INTERVAL_OPTIONS_MS.map((ms) => (
              <button
                key={ms}
                onClick={() => onChange((prev) => ({ ...prev, pollIntervalMs: ms }))}
                className={`py-2 rounded-lg border text-xs font-medium cursor-pointer ${
                  settings.pollIntervalMs === ms
                    ? "bg-slate-800 border-cyan-500/60 text-slate-50 font-semibold"
                    : "bg-slate-950 border-slate-800 text-slate-400"
                }`}
              >
                {pollLabel(ms)}
              </button>
            ))}
          </div>
          <p className="text-[11px] text-slate-500">
            {en
              ? "Polling pauses while this tab is in the background."
              : "Pembaruan dijeda saat tab ini berada di latar belakang."}
          </p>
        </div>

        {/* Alerts */}
        <div className="space-y-2.5">
          <div className="flex items-center justify-between">
            <span className="flex items-center gap-2 text-xs font-semibold text-slate-200">
              <Bell className="w-4 h-4 text-cyan-400" />
              {en ? "On-screen alerts" : "Peringatan di layar"}
            </span>
            <label className="flex items-center gap-2 text-xs text-slate-300 cursor-pointer">
              <input
                type="checkbox"
                checked={settings.alertsEnabled}
                onChange={(e) => onChange((prev) => ({ ...prev, alertsEnabled: e.target.checked }))}
                className="accent-blue-500"
              />
              {en ? "Enabled" : "Aktif"}
            </label>
          </div>
          <div className="grid grid-cols-3 gap-2 text-xs">
            {THRESHOLDS.map(({ field, label, min, max }) => (
              <label key={field} className="rounded-lg bg-slate-950 border border-slate-800 p-2.5">
                <span className="text-[10px] text-slate-400 block">{label}</span>
                <input
                  type="number"
                  min={min}
                  max={max}
                  value={drafts[field]}
                  onChange={(e) => setDrafts((prev) => ({ ...prev, [field]: e.target.value }))}
                  onBlur={() => commitThreshold(field, min, max)}
                  className="w-full mt-1 bg-transparent font-mono font-bold text-slate-100 focus:outline-none"
                />
              </label>
            ))}
          </div>
          <p className="text-[11px] text-slate-500">
            {en
              ? "Shown as a notice while this page is open. The disk limit applies to every mounted partition."
              : "Ditampilkan sebagai pemberitahuan selama halaman ini terbuka. Batas disk berlaku untuk setiap partisi terpasang."}
          </p>
        </div>

        {/* Account */}
        <div className="rounded-lg bg-slate-950 border border-slate-800 p-3 flex items-start gap-2.5">
          <KeyRound className="w-4 h-4 text-emerald-400 shrink-0 mt-0.5" />
          <div className="min-w-0 text-[11px] text-slate-400 leading-relaxed">
            <div className="text-xs font-semibold text-slate-100">
              {en ? "Signed in as" : "Masuk sebagai"} {username}
            </div>
            {en
              ? "To change the username or password, run this on the server. Every open session is signed out within a minute."
              : "Untuk mengganti nama pengguna atau kata sandi, jalankan perintah ini di server. Semua sesi yang terbuka dikeluarkan dalam waktu satu menit."}
            <code className="block mt-1.5 px-2 py-1 rounded bg-slate-900 border border-slate-800 font-mono text-slate-200 overflow-x-auto whitespace-nowrap">
              sudo mydevice-server set-password
            </code>
          </div>
        </div>

        {/* Shortcut */}
        <div className="rounded-lg bg-slate-950 border border-slate-800 p-3 flex items-center justify-between text-xs">
          <span className="flex items-center gap-2 text-slate-300">
            <Keyboard className="w-4 h-4 text-slate-400" />
            Command Palette
          </span>
          <kbd className="px-2 py-0.5 rounded bg-slate-800 border border-slate-700 font-mono text-[10px] text-slate-200">
            Ctrl+K
          </kbd>
        </div>
      </div>
    </div>
  );
};
