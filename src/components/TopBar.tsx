import React from "react";
import { Globe, LogOut, Menu, Moon, Search, Sun, User, WifiOff } from "lucide-react";
import type { AppLanguage } from "../types";
import { t } from "../utils/i18n";

interface TopBarProps {
  language: AppLanguage;
  lightMode: boolean;
  hostname?: string;
  /** False while live polling keeps failing. */
  connected: boolean;
  username: string;
  onToggleLanguage: () => void;
  onToggleLightMode: () => void;
  onOpenCommandPalette: () => void;
  onOpenMenu: () => void;
  onLogout: () => void;
}

export const TopBar: React.FC<TopBarProps> = ({
  language,
  lightMode,
  hostname,
  connected,
  username,
  onToggleLanguage,
  onToggleLightMode,
  onOpenCommandPalette,
  onOpenMenu,
  onLogout,
}) => {
  const en = language === "en";
  const buttonClass =
    "flex items-center gap-1 px-2 py-1.5 rounded-md bg-slate-950 hover:bg-slate-800 border border-slate-800 text-slate-300 hover:text-slate-100 transition cursor-pointer";

  return (
    <header className="h-11 shrink-0 bg-slate-900 border-b border-slate-800 flex items-center justify-between gap-2 px-2.5 sm:px-3 select-none">
      {/* Left: menu (mobile), brand and connection state */}
      <div className="flex items-center gap-2 min-w-0">
        <button
          onClick={onOpenMenu}
          aria-label={en ? "Open menu" : "Buka menu"}
          className="lg:hidden p-1.5 rounded-md hover:bg-slate-800 text-slate-300 cursor-pointer"
        >
          <Menu className="w-4.5 h-4.5" />
        </button>
        <img src="/logo.png" alt="" className="w-5 h-5 object-contain pointer-events-none" />
        <span className="text-[13px] font-semibold text-slate-100 tracking-tight">MyDevice</span>
        {hostname && (
          <span
            className="hidden sm:inline-block max-w-[180px] truncate px-1.5 py-0.5 rounded bg-slate-950 border border-slate-800 font-mono text-[10px] text-slate-400"
            title={hostname}
          >
            {hostname}
          </span>
        )}
        {connected ? (
          <span
            title={en ? "Receiving live data" : "Menerima data langsung"}
            className="inline-flex items-center gap-1.5 text-[10px] font-medium text-emerald-400"
          >
            <span className="w-1.5 h-1.5 rounded-full bg-emerald-400" />
            <span className="hidden sm:inline">Live</span>
          </span>
        ) : (
          <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-amber-500/15 border border-amber-500/35 text-[10px] font-semibold text-amber-300">
            <WifiOff className="w-3 h-3" />
            <span className="hidden sm:inline">
              {en ? "Connection lost — retrying" : "Koneksi terputus — mencoba lagi"}
            </span>
          </span>
        )}
      </div>

      {/* Center: command palette trigger */}
      <button
        onClick={onOpenCommandPalette}
        className="hidden md:flex items-center gap-2 px-3 py-1.5 rounded-md bg-slate-950 hover:bg-slate-800 border border-slate-800 text-[11px] text-slate-400 hover:text-slate-200 transition cursor-pointer w-72 justify-between"
      >
        <span className="flex items-center gap-1.5 truncate">
          <Search className="w-3 h-3 shrink-0" />
          <span className="truncate">{t(language, "searchPlaceholder")}</span>
        </span>
        <kbd className="px-1.5 rounded bg-slate-900 border border-slate-700 font-mono text-[10px] text-slate-400 shrink-0">
          Ctrl+K
        </kbd>
      </button>

      {/* Right: language, theme, account */}
      <div className="flex items-center gap-1.5">
        <button
          onClick={onOpenCommandPalette}
          aria-label={en ? "Search" : "Cari"}
          className={`${buttonClass} md:hidden`}
        >
          <Search className="w-3.5 h-3.5" />
        </button>
        <button
          onClick={onToggleLanguage}
          title="Ganti Bahasa / Switch Language (ID / EN)"
          className={`${buttonClass} text-[10px] font-bold`}
        >
          <Globe className="w-3.5 h-3.5 text-slate-400" />
          {language.toUpperCase()}
        </button>
        <button
          onClick={onToggleLightMode}
          title={en ? "Switch light / dark mode" : "Ganti mode terang / gelap"}
          aria-label={en ? "Switch light / dark mode" : "Ganti mode terang / gelap"}
          className={buttonClass}
        >
          {lightMode ? <Sun className="w-3.5 h-3.5" /> : <Moon className="w-3.5 h-3.5" />}
        </button>
        <span
          className="hidden sm:flex items-center gap-1 pl-1.5 text-[11px] text-slate-400 max-w-[140px]"
          title={en ? `Signed in as ${username}` : `Masuk sebagai ${username}`}
        >
          <User className="w-3.5 h-3.5 shrink-0" />
          <span className="truncate">{username}</span>
        </span>
        <button
          onClick={onLogout}
          title={t(language, "signOut")}
          className={`${buttonClass} text-[11px] font-medium hover:border-rose-500/40 hover:text-rose-300`}
        >
          <LogOut className="w-3.5 h-3.5" />
          <span className="hidden lg:inline">{t(language, "signOut")}</span>
        </button>
      </div>
    </header>
  );
};
