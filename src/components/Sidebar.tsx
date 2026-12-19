import React from "react";
import {
  Activity,
  Cpu,
  HardDrive,
  HelpCircle,
  LogOut,
  Package,
  ScrollText,
  ServerCog,
  Settings,
  ShieldCheck,
  X,
} from "lucide-react";
import type { AppLanguage, NavTab } from "../types";
import { t } from "../utils/i18n";

interface SidebarProps {
  activeTab: NavTab;
  onSelect: (tab: NavTab) => void;
  language: AppLanguage;
  hostname?: string;
  /** OS account the server process runs as. */
  osUser?: string;
  isRoot?: boolean;
  /** Account signed in to the web UI. */
  webUser: string;
  serverVersion: string;
  /** Drawer state below the `lg` breakpoint; the sidebar is always visible above it. */
  mobileOpen: boolean;
  onCloseMobile: () => void;
  onOpenSettings: () => void;
  onLogout: () => void;
}

export const Sidebar: React.FC<SidebarProps> = ({
  activeTab,
  onSelect,
  language,
  hostname,
  osUser,
  isRoot,
  webUser,
  serverVersion,
  mobileOpen,
  onCloseMobile,
  onOpenSettings,
  onLogout,
}) => {
  const en = language === "en";
  const navItems: {
    id: NavTab;
    label: string;
    icon: React.ComponentType<{ className?: string; style?: React.CSSProperties }>;
  }[] = [
    { id: "dashboard", label: t(language, "navOverview"), icon: Activity },
    { id: "processes", label: t(language, "navProcesses"), icon: Cpu },
    { id: "services", label: t(language, "navServices"), icon: ServerCog },
    { id: "storage", label: t(language, "navStorage"), icon: HardDrive },
    { id: "packages", label: t(language, "navPackages"), icon: Package },
    { id: "security", label: t(language, "navSecurity"), icon: ShieldCheck },
    { id: "logs", label: t(language, "navLogs"), icon: ScrollText },
    { id: "help", label: t(language, "navHelp"), icon: HelpCircle },
  ];

  return (
    <>
      {mobileOpen && (
        <div
          onClick={onCloseMobile}
          className="fixed inset-0 z-30 bg-black/55 lg:hidden"
          aria-hidden="true"
        />
      )}
      <aside
        className={`fixed inset-y-0 left-0 z-40 w-60 lg:static lg:z-auto lg:w-56 shrink-0 bg-slate-900 border-r border-slate-800 flex flex-col justify-between select-none transition-transform duration-200 lg:translate-x-0 ${
          mobileOpen ? "translate-x-0" : "-translate-x-full"
        }`}
      >
        <div>
          <div className="lg:hidden flex items-center justify-between px-3.5 h-11 border-b border-slate-800">
            <span className="text-[13px] font-semibold text-slate-100">MyDevice</span>
            <button
              onClick={onCloseMobile}
              aria-label={en ? "Close menu" : "Tutup menu"}
              className="p-1.5 rounded-md hover:bg-slate-800 text-slate-400 cursor-pointer"
            >
              <X className="w-4 h-4" />
            </button>
          </div>

          <nav className="p-2.5 space-y-0.5">
            {navItems.map((item) => {
              const Icon = item.icon;
              const active = activeTab === item.id;
              return (
                <button
                  key={item.id}
                  onClick={() => onSelect(item.id)}
                  aria-current={active ? "page" : undefined}
                  className={`relative w-full flex items-center gap-2.5 px-3 py-2 rounded-lg text-left text-[13px] font-medium transition cursor-pointer ${
                    active
                      ? "bg-slate-800/85 text-slate-50 font-semibold"
                      : "text-slate-400 hover:text-slate-100 hover:bg-slate-800/45"
                  }`}
                >
                  {active && (
                    <span
                      className="absolute left-0 top-1.5 bottom-1.5 w-[3px] rounded-r-full"
                      style={{ backgroundColor: "var(--accent-hex)" }}
                    />
                  )}
                  <Icon
                    className="w-4 h-4 shrink-0"
                    style={active ? { color: "var(--accent-hex)" } : undefined}
                  />
                  <span className="truncate">{item.label}</span>
                </button>
              );
            })}
          </nav>
        </div>

        <div className="p-3 border-t border-slate-800 space-y-2">
          <div className="rounded-lg bg-slate-950 border border-slate-800 px-3 py-2.5">
            <div className="flex items-center justify-between gap-2">
              <span className="text-xs font-semibold text-slate-100 truncate" title={hostname}>
                {hostname || (en ? "Loading..." : "Memuat...")}
              </span>
              {isRoot !== undefined && (
                <span
                  title={
                    isRoot
                      ? en
                        ? "The server runs as root and can manage every process."
                        : "Server berjalan sebagai root dan dapat mengelola semua proses."
                      : en
                      ? "The server runs as a normal user: it can only stop that user's processes and cannot see who owns every port."
                      : "Server berjalan sebagai user biasa: hanya dapat menghentikan proses milik user itu dan tidak dapat melihat pemilik semua port."
                  }
                  className={`text-[10px] font-semibold px-1.5 py-0.5 rounded border ${
                    isRoot
                      ? "bg-emerald-500/10 text-emerald-400 border-emerald-500/30"
                      : "bg-slate-800 text-slate-400 border-slate-700"
                  }`}
                >
                  {isRoot ? "root" : "user"}
                </span>
              )}
            </div>
            <p className="text-[11px] text-slate-500 mt-0.5 truncate">
              {en ? "Service account" : "Akun layanan"}: {osUser || "-"}
            </p>
            <p className="text-[11px] text-slate-500 truncate">
              {en ? "Signed in" : "Masuk sebagai"}: {webUser}
            </p>
          </div>

          <button
            onClick={onOpenSettings}
            className="w-full flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-lg text-[11px] font-medium bg-slate-950 hover:bg-slate-800 text-slate-300 border border-slate-800 transition cursor-pointer"
          >
            <Settings className="w-3.5 h-3.5 text-slate-400" />
            {t(language, "settingsTitle")}
          </button>
          <button
            onClick={onLogout}
            className="w-full flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-lg text-[11px] font-medium bg-slate-950 hover:bg-rose-500/10 text-slate-300 hover:text-rose-300 border border-slate-800 hover:border-rose-500/30 transition cursor-pointer"
          >
            <LogOut className="w-3.5 h-3.5" />
            {t(language, "signOut")}
          </button>
          <p className="text-center text-[10px] text-slate-600 font-mono">
            mydevice-server v{serverVersion}
          </p>
        </div>
      </aside>
    </>
  );
};
