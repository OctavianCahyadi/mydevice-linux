import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  Search,
  Activity,
  Cpu,
  HardDrive,
  Package,
  HelpCircle,
  Globe,
  Sun,
  Settings,
  LogOut,
  Minimize2,
  CornerDownLeft,
  ScrollText,
  ServerCog,
  ShieldCheck,
} from "lucide-react";
import type { AppLanguage, NavTab } from "../types";

export interface PaletteCommand {
  id: string;
  label: string;
  category: string;
  keywords: string;
  icon: React.ComponentType<{ className?: string; style?: React.CSSProperties }>;
  run: () => void;
}

interface CommandPaletteProps {
  language: AppLanguage;
  onClose: () => void;
  onNavigate: (tab: NavTab) => void;
  onOpenSettings: () => void;
  onToggleLightMode: () => void;
  onToggleLanguage: () => void;
  onToggleCompactMode: () => void;
  onLogout: () => void;
}

export const CommandPalette: React.FC<CommandPaletteProps> = ({
  language,
  onClose,
  onNavigate,
  onOpenSettings,
  onToggleLightMode,
  onToggleLanguage,
  onToggleCompactMode,
  onLogout,
}) => {
  const en = language === "en";
  const [query, setQuery] = useState("");
  const [selectedIdx, setSelectedIdx] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  const commands = useMemo<PaletteCommand[]>(() => {
    const nav = en ? "Navigation" : "Navigasi";
    const look = en ? "Appearance" : "Tampilan";
    const account = en ? "Account" : "Akun";
    return [
      { id: "nav_dash", label: en ? "Open System Overview" : "Buka Ringkasan Sistem", category: nav, keywords: "home dashboard overview cpu ram memory load disk network ringkasan", icon: Activity, run: () => onNavigate("dashboard") },
      { id: "nav_proc", label: en ? "Open Processes & Listening Ports" : "Buka Proses & Port Aktif", category: nav, keywords: "process proses kill stop port listening pid nginx", icon: Cpu, run: () => onNavigate("processes") },
      { id: "nav_services", label: en ? "Open Services & Scheduled Tasks" : "Buka Layanan & Tugas Terjadwal", category: nav, keywords: "services layanan systemd systemctl unit restart start stop enable disable timer cron crontab jadwal scheduled", icon: ServerCog, run: () => onNavigate("services") },
      { id: "nav_storage", label: en ? "Open Storage: Disk Usage & Cleaner" : "Buka Penyimpanan: Penggunaan Disk & Pembersih", category: nav, keywords: "storage penyimpanan disk usage du folder largest files clean cleaner pembersih cache tmp log journal", icon: HardDrive, run: () => onNavigate("storage") },
      { id: "nav_packages", label: en ? "Open Packages & Updates" : "Buka Paket & Pembaruan", category: nav, keywords: "packages paket apt update upgrade pembaruan security remove hapus autoremove", icon: Package, run: () => onNavigate("packages") },
      { id: "nav_security", label: en ? "Open Security: Checks, SSH & Firewall" : "Buka Keamanan: Pemeriksaan, SSH & Firewall", category: nav, keywords: "security keamanan ssh login sign-in failed gagal brute force fail2ban firewall ufw rule aturan port block blokir account akun key kunci audit", icon: ShieldCheck, run: () => onNavigate("security") },
      { id: "nav_logs", label: en ? "Open System Logs" : "Buka Log Sistem", category: nav, keywords: "logs log journal journalctl error warning pesan syslog", icon: ScrollText, run: () => onNavigate("logs") },
      { id: "nav_help", label: en ? "Open Help & Guide" : "Buka Bantuan & Panduan", category: nav, keywords: "help bantuan guide panduan about tentang shortcut", icon: HelpCircle, run: () => onNavigate("help") },
      { id: "act_settings", label: en ? "Open Settings" : "Buka Pengaturan", category: look, keywords: "settings pengaturan alert threshold interval accent", icon: Settings, run: onOpenSettings },
      { id: "act_theme", label: en ? "Switch Dark / Light Mode" : "Ganti Mode Gelap / Terang", category: look, keywords: "theme tema dark light gelap terang", icon: Sun, run: onToggleLightMode },
      { id: "act_lang", label: en ? "Switch Language (ID / EN)" : "Ganti Bahasa (ID / EN)", category: look, keywords: "language bahasa indonesia english", icon: Globe, run: onToggleLanguage },
      { id: "act_compact", label: en ? "Toggle Compact Dashboard" : "Ganti Dashboard Ringkas / Lengkap", category: look, keywords: "compact ringkas full lengkap layout", icon: Minimize2, run: onToggleCompactMode },
      { id: "act_logout", label: en ? "Sign Out" : "Keluar", category: account, keywords: "logout sign out keluar session sesi", icon: LogOut, run: onLogout },
    ];
  }, [en, onNavigate, onOpenSettings, onToggleLightMode, onToggleLanguage, onToggleCompactMode, onLogout]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return commands;
    return commands.filter(
      (c) =>
        c.label.toLowerCase().includes(q) ||
        c.category.toLowerCase().includes(q) ||
        c.keywords.toLowerCase().includes(q)
    );
  }, [commands, query]);

  useEffect(() => {
    inputRef.current?.focus();
  }, []);

  const itemRefs = useRef<(HTMLButtonElement | null)[]>([]);

  useEffect(() => {
    setSelectedIdx(0);
  }, [query]);

  useEffect(() => {
    itemRefs.current[selectedIdx]?.scrollIntoView({ block: "nearest" });
  }, [selectedIdx]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        onClose();
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        setSelectedIdx((prev) => (prev + 1) % Math.max(filtered.length, 1));
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setSelectedIdx((prev) => (prev - 1 + Math.max(filtered.length, 1)) % Math.max(filtered.length, 1));
      } else if (e.key === "Enter" && filtered[selectedIdx]) {
        e.preventDefault();
        filtered[selectedIdx].run();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [filtered, selectedIdx, onClose]);

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 bg-black/60 backdrop-blur-xs flex items-start justify-center pt-20 p-4"
    >
      <div
        role="dialog"
        aria-modal="true"
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-xl rounded-xl bg-slate-900 border border-slate-700 shadow-2xl overflow-hidden"
      >
        <div className="flex items-center gap-2.5 px-4 py-3 border-b border-slate-800">
          <Search className="w-4 h-4 text-slate-400 shrink-0" />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={
              en
                ? "Type a page or action (e.g. processes, ports, theme, sign out)..."
                : "Ketik halaman atau aksi (misal: proses, port, tema, keluar)..."
            }
            className="flex-1 bg-transparent text-sm text-slate-100 placeholder:text-slate-500 focus:outline-none"
          />
          <kbd className="px-1.5 py-0.5 rounded bg-slate-800 text-[10px] font-mono text-slate-400">
            ESC
          </kbd>
        </div>

        <div className="max-h-80 overflow-y-auto p-1.5">
          {filtered.map((cmd, idx) => {
            const Icon = cmd.icon;
            const active = idx === selectedIdx;
            return (
              <button
                key={cmd.id}
                ref={(el) => {
                  itemRefs.current[idx] = el;
                }}
                onMouseEnter={() => setSelectedIdx(idx)}
                onClick={() => {
                  cmd.run();
                  onClose();
                }}
                className={`w-full flex items-center justify-between gap-3 px-3 py-2 rounded-lg text-left text-xs transition cursor-pointer ${
                  active
                    ? "bg-slate-800 text-slate-50 font-semibold"
                    : "text-slate-300 hover:bg-slate-800/50"
                }`}
              >
                <span className="flex items-center gap-2.5 min-w-0">
                  <Icon
                    className="w-4 h-4 shrink-0"
                    style={active ? { color: "var(--accent-hex)" } : undefined}
                  />
                  <span className="truncate">{cmd.label}</span>
                </span>
                <span className="flex items-center gap-2 shrink-0 text-[10px] text-slate-500">
                  <span>{cmd.category}</span>
                  {active && <CornerDownLeft className="w-3 h-3 text-slate-400" />}
                </span>
              </button>
            );
          })}
          {filtered.length === 0 && (
            <div className="py-8 text-center text-xs text-slate-500">
              {en
                ? `No commands matching "${query}".`
                : `Tidak ada perintah yang cocok dengan "${query}".`}
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
