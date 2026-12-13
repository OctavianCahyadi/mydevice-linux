import React, { useEffect, useState } from "react";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { Minus, Square, Copy, X, Search, Flame, ShieldCheck, Globe, Zap } from "lucide-react";
import type { AppLanguage } from "../types";
import { t } from "../utils/i18n";

interface TitlebarProps {
  language: AppLanguage;
  onToggleLanguage: () => void;
  focusMode: boolean;
  onToggleFocusMode: () => void;
  watchdogEnabled: boolean;
  activeBoostApp?: string | null;
  onOpenCommandPalette: () => void;
}

export const Titlebar: React.FC<TitlebarProps> = ({
  language,
  onToggleLanguage,
  focusMode,
  onToggleFocusMode,
  watchdogEnabled,
  activeBoostApp,
  onOpenCommandPalette,
}) => {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    const win = getCurrentWebviewWindow();
    win.isMaximized().then(setMaximized).catch(() => {});
    const unlistenPromise = win.onResized(async () => {
      try {
        setMaximized(await win.isMaximized());
      } catch {
        // ignore
      }
    });
    return () => {
      unlistenPromise.then((fn) => fn()).catch(() => {});
    };
  }, []);

  const handleMinimize = () => getCurrentWebviewWindow().minimize().catch(() => {});
  const handleMaximize = async () => {
    const win = getCurrentWebviewWindow();
    await win.toggleMaximize().catch(() => {});
    setMaximized(await win.isMaximized().catch(() => false));
  };
  const handleClose = () => getCurrentWebviewWindow().close().catch(() => {});

  return (
    <header
      data-tauri-drag-region
      className="h-9 shrink-0 bg-slate-900 border-b border-slate-800 flex items-center justify-between px-3 select-none"
    >
      {/* Left: App Brand */}
      <div data-tauri-drag-region className="flex items-center gap-2 min-w-0">
        <img
          src="/logo.png"
          alt="MyDevice"
          className="w-4.5 h-4.5 object-contain pointer-events-none"
        />
        <span
          data-tauri-drag-region
          className="text-xs font-semibold text-slate-200 tracking-tight truncate"
        >
          MyDevice
        </span>
        {watchdogEnabled && (
          <span
            title={
              language === "en"
                ? "Live Security & Privacy Watchdog active in background"
                : "Live Security & Privacy Watchdog aktif di background"
            }
            className="hidden sm:inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-emerald-500/10 border border-emerald-500/25 text-[10px] font-medium text-emerald-400"
          >
            <ShieldCheck className="w-3 h-3" />
            Guard
          </span>
        )}
        {activeBoostApp && (
          <span
            title={
              language === "en"
                ? `Auto-Booster active for ${activeBoostApp}`
                : `Auto-Booster aktif otomatis untuk ${activeBoostApp}`
            }
            className="hidden sm:inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-amber-500/15 border border-amber-500/35 text-[10px] font-semibold text-amber-300"
          >
            <Zap className="w-3 h-3" />
            Boost: {activeBoostApp}
          </span>
        )}
      </div>

      {/* Center: Command Palette Trigger */}
      <button
        onClick={onOpenCommandPalette}
        className="hidden md:flex items-center gap-2 px-3 py-1 rounded-md bg-slate-950 hover:bg-slate-800 border border-slate-800 text-[11px] text-slate-400 hover:text-slate-200 transition cursor-pointer w-72 justify-between"
      >
        <span className="flex items-center gap-1.5 truncate">
          <Search className="w-3 h-3 shrink-0" />
          <span className="truncate">{t(language, "searchPlaceholder")}</span>
        </span>
        <kbd className="px-1.5 py-0.2 rounded bg-slate-900 border border-slate-700 font-mono text-[10px] text-slate-400 shrink-0">
          Ctrl+K
        </kbd>
      </button>

      {/* Right: Focus Mode, Language & Native Window Controls */}
      <div className="flex items-center gap-1">
        <button
          onClick={onToggleFocusMode}
          title={
            language === "en"
              ? "Focus / Gaming Mode: High Performance + Mini HUD + mute non-critical alerts"
              : "Focus / Gaming Mode: High Performance + Mini HUD + senyapkan alert non-kritis"
          }
          className={`flex items-center gap-1 px-2 py-1 rounded-md text-[11px] font-medium border transition cursor-pointer ${
            focusMode
              ? "bg-amber-500/15 text-amber-400 border-amber-500/40"
              : "bg-slate-950 hover:bg-slate-800 text-slate-400 hover:text-slate-200 border-slate-800"
          }`}
        >
          <Flame className="w-3 h-3" />
          <span className="hidden sm:inline">
            {focusMode ? t(language, "focusOn") : t(language, "focusMode")}
          </span>
        </button>

        <button
          onClick={onToggleLanguage}
          title="Ganti Bahasa / Switch Language (ID / EN)"
          className="flex items-center gap-1 px-2 py-1 rounded-md bg-slate-950 hover:bg-slate-800 border border-slate-800 text-[10px] font-bold text-slate-300 cursor-pointer mr-1"
        >
          <Globe className="w-3 h-3 text-slate-400" />
          {language.toUpperCase()}
        </button>

        <button
          onClick={handleMinimize}
          aria-label="Minimize"
          className="w-8 h-7 flex items-center justify-center rounded hover:bg-slate-800 text-slate-400 hover:text-slate-100 transition cursor-pointer"
        >
          <Minus className="w-3.5 h-3.5" />
        </button>
        <button
          onClick={handleMaximize}
          aria-label="Maximize"
          className="w-8 h-7 flex items-center justify-center rounded hover:bg-slate-800 text-slate-400 hover:text-slate-100 transition cursor-pointer"
        >
          {maximized ? <Copy className="w-3 h-3" /> : <Square className="w-3 h-3" />}
        </button>
        <button
          onClick={handleClose}
          aria-label="Close"
          className="w-8 h-7 flex items-center justify-center rounded hover:bg-rose-600 text-slate-400 hover:text-white transition cursor-pointer"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>
    </header>
  );
};
