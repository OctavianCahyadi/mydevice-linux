import React, { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { Cpu, MemoryStick, ArrowDown, ArrowUp, Maximize2, X, Monitor, HardDrive } from "lucide-react";
import { api } from "../api";
import type { AppLanguage, SystemSnapshot } from "../types";
import { formatSpeed } from "../utils/format";

function loadInitialLanguage(): AppLanguage {
  try {
    const raw = localStorage.getItem("mydevice_settings_v25");
    if (raw) {
      const parsed = JSON.parse(raw);
      if (parsed?.language === "en") return "en";
    }
  } catch {
    // ignore
  }
  return "id";
}

export const WidgetHud: React.FC = () => {
  const [snap, setSnap] = useState<SystemSnapshot | null>(null);
  const [visible, setVisible] = useState(() => !document.hidden);
  const [language, setLanguage] = useState<AppLanguage>(loadInitialLanguage);

  useEffect(() => {
    // Always keep the floating HUD crisp dark regardless of main window theme
    document.documentElement.classList.remove("light-theme");

    let disposed = false;
    let unlisten: (() => void) | null = null;
    let unlistenLang: (() => void) | null = null;

    const win = getCurrentWebviewWindow();
    win
      .isVisible()
      .then((v) => {
        if (!disposed) setVisible(v && !document.hidden);
      })
      .catch(() => {});

    const onDocVis = () => setVisible(!document.hidden);
    document.addEventListener("visibilitychange", onDocVis);

    listen<boolean>("mydevice://widget-visibility", (event) => {
      if (!disposed) setVisible(Boolean(event.payload));
    })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {});

    listen<string>("mydevice://language-changed", (event) => {
      if (!disposed) setLanguage(event.payload === "en" ? "en" : "id");
    })
      .then((fn) => {
        if (disposed) fn();
        else unlistenLang = fn;
      })
      .catch(() => {});

    return () => {
      disposed = true;
      document.removeEventListener("visibilitychange", onDocVis);
      if (unlisten) unlisten();
      if (unlistenLang) unlistenLang();
    };
  }, []);

  useEffect(() => {
    if (!visible) return;
    let active = true;
    let inFlight = false;
    const poll = async () => {
      if (inFlight) return;
      inFlight = true;
      try {
        const s = await api.getSystemSnapshot();
        if (active) setSnap(s);
      } catch {
        // ignore transient errors
      } finally {
        inFlight = false;
      }
    };
    poll();
    const id = setInterval(poll, 1500);
    return () => {
      active = false;
      clearInterval(id);
    };
  }, [visible]);

  return (
    <div className="h-screen w-screen bg-[#0e121a] text-[#eef2f7] border border-[#2a3345] flex flex-col justify-between p-3 select-none overflow-hidden">
      {/* Draggable Header */}
      <div
        data-tauri-drag-region
        className="flex items-center justify-between cursor-move pb-2 border-b border-[#222938]"
      >
        <div data-tauri-drag-region className="flex items-center gap-2 min-w-0">
          <img
            src="/logo.png"
            alt="MyDevice"
            className="w-4 h-4 object-contain pointer-events-none"
          />
          <span
            data-tauri-drag-region
            className="text-[11px] font-semibold text-[#dce2ec] truncate"
          >
            {snap?.hostname || "MyDevice"}
          </span>
          <span className="w-1.5 h-1.5 rounded-full bg-emerald-400 shrink-0" />
        </div>
        <div className="flex items-center gap-1">
          <button
            onClick={() => api.showMainWindow()}
            title={language === "en" ? "Open MyDevice" : "Buka MyDevice"}
            className="p-1 rounded hover:bg-[#1e2636] text-[#95a2b8] hover:text-white cursor-pointer"
          >
            <Maximize2 className="w-3 h-3" />
          </button>
          <button
            onClick={() => api.setWidgetVisible(false).catch(() => {})}
            title={language === "en" ? "Close Widget" : "Tutup Widget"}
            className="p-1 rounded hover:bg-[#1e2636] text-[#95a2b8] hover:text-rose-400 cursor-pointer"
          >
            <X className="w-3 h-3" />
          </button>
        </div>
      </div>

      {/* Core KPI Grid */}
      <div className="grid grid-cols-3 gap-2 pt-2">
        <div className="rounded-lg bg-[#151b26] border border-[#242d3e] px-2.5 py-1.5">
          <div className="flex items-center gap-1 text-[10px] text-[#8a97ad] font-medium">
            <Cpu className="w-3 h-3 text-blue-400" /> CPU
          </div>
          <div className="text-sm font-bold text-[#eef2f7] tabular-nums mt-0.5">
            {snap ? `${snap.cpuUsage.toFixed(0)}%` : "--"}
          </div>
        </div>
        <div className="rounded-lg bg-[#151b26] border border-[#242d3e] px-2.5 py-1.5">
          <div className="flex items-center gap-1 text-[10px] text-[#8a97ad] font-medium">
            <MemoryStick className="w-3 h-3 text-emerald-400" /> RAM
          </div>
          <div className="text-sm font-bold text-[#eef2f7] tabular-nums mt-0.5">
            {snap ? `${snap.memoryPercent.toFixed(0)}%` : "--"}
          </div>
        </div>
        <div className="rounded-lg bg-[#151b26] border border-[#242d3e] px-2.5 py-1.5">
          <div className="flex items-center gap-1 text-[10px] text-[#8a97ad] font-medium">
            <Monitor className="w-3 h-3 text-amber-400" /> GPU
          </div>
          <div className="text-sm font-bold text-[#eef2f7] tabular-nums mt-0.5">
            {snap?.gpu?.utilizationPercent != null
              ? `${snap.gpu.utilizationPercent.toFixed(0)}%`
              : "N/A"}
          </div>
        </div>
      </div>

      {/* Live Network & Disk I/O Footer */}
      <div className="flex items-center justify-between text-[10px] text-[#95a2b8] pt-2 font-mono">
        <div className="flex items-center gap-2.5">
          <span className="flex items-center gap-0.5 text-sky-400">
            <ArrowDown className="w-3 h-3" />
            {snap ? formatSpeed(snap.netRxBytesPerSec) : "0 B/s"}
          </span>
          <span className="flex items-center gap-0.5 text-indigo-400">
            <ArrowUp className="w-3 h-3" />
            {snap ? formatSpeed(snap.netTxBytesPerSec) : "0 B/s"}
          </span>
        </div>
        <span className="flex items-center gap-1 text-[#95a2b8] truncate">
          <HardDrive className="w-3 h-3 text-amber-400 shrink-0" />
          {snap
            ? formatSpeed(snap.diskReadBytesPerSec + snap.diskWriteBytesPerSec)
            : "0 B/s"}
        </span>
      </div>
    </div>
  );
};
