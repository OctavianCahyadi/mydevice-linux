import React from "react";
import {
  Activity,
  Cpu,
  HardDrive,
  ShieldCheck,
  Wrench,
  HelpCircle,
  ShieldAlert,
  Minimize2,
  PictureInPicture2,
  Settings,
} from "lucide-react";
import type { AppLanguage, NavTab } from "../types";
import { t } from "../utils/i18n";

interface SidebarProps {
  activeTab: NavTab;
  onSelect: (tab: NavTab) => void;
  language: AppLanguage;
  hostname?: string;
  username?: string;
  isAdmin?: boolean;
  watchdogCount: number;
  onRestartAdmin: () => void;
  onHideToTray: () => void;
  onToggleWidget: () => void;
  onOpenSettings: () => void;
}

export const Sidebar: React.FC<SidebarProps> = ({
  activeTab,
  onSelect,
  language,
  hostname,
  username,
  isAdmin,
  watchdogCount,
  onRestartAdmin,
  onHideToTray,
  onToggleWidget,
  onOpenSettings,
}) => {
  const navItems: {
    id: NavTab;
    label: string;
    icon: React.ComponentType<{ className?: string; style?: React.CSSProperties }>;
    badge?: number;
  }[] = [
    { id: "dashboard", label: t(language, "navOverview"), icon: Activity },
    { id: "processes", label: t(language, "navProcesses"), icon: Cpu },
    { id: "storage", label: t(language, "navStorage"), icon: HardDrive },
    {
      id: "security",
      label: t(language, "navSecurity"),
      icon: ShieldCheck,
      badge: watchdogCount > 0 ? watchdogCount : undefined,
    },
    { id: "tools", label: t(language, "navTools"), icon: Wrench },
    { id: "help", label: t(language, "navHelp"), icon: HelpCircle },
  ];

  return (
    <aside className="w-56 shrink-0 bg-slate-900 border-r border-slate-800 flex flex-col justify-between select-none">
      <div>
        {/* Navigation */}
        <nav className="p-2.5 space-y-0.5">
          {navItems.map((item) => {
            const Icon = item.icon;
            const active = activeTab === item.id;
            return (
              <button
                key={item.id}
                onClick={() => onSelect(item.id)}
                className={`relative w-full flex items-center justify-between gap-2 px-3 py-2 rounded-lg text-left text-[13px] font-medium transition cursor-pointer ${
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
                <span className="flex items-center gap-2.5 min-w-0">
                  <Icon
                    className="w-4 h-4 shrink-0"
                    style={active ? { color: "var(--accent-hex)" } : undefined}
                  />
                  <span className="truncate">{item.label}</span>
                </span>
                {item.badge && (
                  <span className="px-1.5 py-0.5 rounded-full bg-amber-500/20 text-amber-400 text-[10px] font-bold">
                    {item.badge}
                  </span>
                )}
              </button>
            );
          })}
        </nav>
      </div>

      {/* Bottom Controls */}
      <div className="p-3 border-t border-slate-800 space-y-2">
        <div className="rounded-lg bg-slate-950 border border-slate-800 px-3 py-2.5">
          <div className="flex items-center justify-between gap-2">
            <span className="text-xs font-semibold text-slate-100 truncate">
              {hostname || (language === "en" ? "Loading..." : "Memuat...")}
            </span>
            <span
              className={`text-[10px] font-semibold px-1.5 py-0.5 rounded border ${
                isAdmin
                  ? "bg-emerald-500/10 text-emerald-400 border-emerald-500/30"
                  : "bg-slate-800 text-slate-400 border-slate-700"
              }`}
            >
              {isAdmin ? "Admin" : "User"}
            </span>
          </div>
          <p className="text-[11px] text-slate-500 mt-0.5 truncate">{username || "-"}</p>
        </div>

        <div className="grid grid-cols-2 gap-1.5">
          <button
            onClick={onToggleWidget}
            title="Toggle Mini HUD Widget"
            className="flex items-center justify-center gap-1.5 px-2 py-1.5 rounded-lg text-[11px] font-medium bg-slate-950 hover:bg-slate-800 text-slate-200 border border-slate-800 transition cursor-pointer"
          >
            <PictureInPicture2 className="w-3.5 h-3.5 text-slate-400" />
            {t(language, "widget")}
          </button>
          <button
            onClick={onHideToTray}
            title="Ctrl+Shift+M"
            className="flex items-center justify-center gap-1.5 px-2 py-1.5 rounded-lg text-[11px] font-medium bg-slate-950 hover:bg-slate-800 text-slate-200 border border-slate-800 transition cursor-pointer"
          >
            <Minimize2 className="w-3.5 h-3.5 text-slate-400" />
            {t(language, "toTray")}
          </button>
        </div>

        <button
          onClick={onOpenSettings}
          className="w-full flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-lg text-[11px] font-medium bg-slate-950 hover:bg-slate-800 text-slate-300 border border-slate-800 transition cursor-pointer"
        >
          <Settings className="w-3.5 h-3.5 text-slate-400" />
          {t(language, "settingsTitle")}
        </button>

        {!isAdmin && (
          <button
            onClick={onRestartAdmin}
            className="w-full flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-lg text-[11px] font-medium bg-amber-500/10 hover:bg-amber-500/20 text-amber-400 border border-amber-500/30 transition cursor-pointer"
          >
            <ShieldAlert className="w-3.5 h-3.5" />
            {t(language, "runAdmin")}
          </button>
        )}
      </div>
    </aside>
  );
};
