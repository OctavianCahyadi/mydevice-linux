import React, { Suspense, lazy, useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { api } from "./api";
import type {
  AppSettings,
  AutoBoosterConfig,
  NavTab,
  SystemSnapshot,
  ToastMessage,
  WatchdogEvent,
} from "./types";
import { Titlebar } from "./components/Titlebar";
import { Sidebar } from "./components/Sidebar";
import { ToastContainer } from "./components/Toast";
import { DashboardPage } from "./pages/DashboardPage";
import { formatBytes } from "./utils/format";

// Lazy-load secondary pages & modals to keep startup JS heap & WebView2 memory lean
const ProcessesPage = lazy(() =>
  import("./pages/ProcessesPage").then((m) => ({ default: m.ProcessesPage }))
);
const StoragePage = lazy(() =>
  import("./pages/StoragePage").then((m) => ({ default: m.StoragePage }))
);
const SecurityPage = lazy(() =>
  import("./pages/SecurityPage").then((m) => ({ default: m.SecurityPage }))
);
const ToolsPage = lazy(() =>
  import("./pages/ToolsPage").then((m) => ({ default: m.ToolsPage }))
);
const HelpPage = lazy(() =>
  import("./pages/HelpPage").then((m) => ({ default: m.HelpPage }))
);
const SettingsModal = lazy(() =>
  import("./components/SettingsModal").then((m) => ({ default: m.SettingsModal }))
);
const CommandPalette = lazy(() =>
  import("./components/CommandPalette").then((m) => ({ default: m.CommandPalette }))
);
const DiagnoseModal = lazy(() =>
  import("./components/DiagnoseModal").then((m) => ({ default: m.DiagnoseModal }))
);

const HISTORY_LIMIT = 45;
const SETTINGS_KEY = "mydevice_settings_v25";
const BOOSTER_KEY = "mydevice_booster_v30";

const DEFAULT_BOOSTER_CONFIG: AutoBoosterConfig = {
  enabled: false,
  autoHighPerformance: true,
  autoTrimRam: true,
  autoShowHud: true,
  muteAlerts: true,
  rules: [],
};

const LEGACY_PRESET_BOOSTER_IDS = new Set([
  "valorant",
  "cs2",
  "dota2",
  "genshin",
  "gtav",
  "pubg",
  "premiere",
  "afterfx",
  "blender",
  "android_studio",
  "vs",
  "obs",
]);

function loadBoosterConfig(): AutoBoosterConfig {
  try {
    const raw = localStorage.getItem(BOOSTER_KEY);
    if (raw) {
      const parsed = JSON.parse(raw);
      const rawRules = Array.isArray(parsed?.rules) ? parsed.rules : [];
      // Remove legacy hardcoded preset apps that the user did not manually add
      const cleanedRules = rawRules.filter(
        (r: { id?: string; category?: string }) =>
          r && (r.category === "custom" || !LEGACY_PRESET_BOOSTER_IDS.has(String(r.id || "")))
      );
      return {
        ...DEFAULT_BOOSTER_CONFIG,
        ...parsed,
        rules: cleanedRules,
      };
    }
  } catch {
    // ignore
  }
  return DEFAULT_BOOSTER_CONFIG;
}

const DEFAULT_SETTINGS: AppSettings = {
  theme: "cyan",
  lightMode: false,
  language: "id",
  pollIntervalMs: 1500,
  alertsEnabled: true,
  watchdogEnabled: true,
  ramAlertThreshold: 90,
  diskLowGbThreshold: 15,
  cpuAlertThreshold: 95,
  compactMode: false,
  autoCleanEnabled: false,
  autoCleanIntervalDays: 7,
  autoCleanLowDiskGb: 20,
  lastAutoCleanAt: null,
  lastAutoCleanFreed: 0,
  trayTempIcon: true,
};

function loadSettings(): AppSettings {
  try {
    const raw = localStorage.getItem(SETTINGS_KEY);
    if (raw) return { ...DEFAULT_SETTINGS, ...JSON.parse(raw) };
  } catch {
    // ignore
  }
  return DEFAULT_SETTINGS;
}

export default function App() {
  const [activeTab, setActiveTab] = useState<NavTab>("dashboard");
  const [settings, setSettings] = useState<AppSettings>(loadSettings);
  const [showSettings, setShowSettings] = useState(false);
  const [showPalette, setShowPalette] = useState(false);
  const [showDiagnose, setShowDiagnose] = useState(false);
  const [focusMode, setFocusMode] = useState(false);
  const [boosterConfig, setBoosterConfig] = useState<AutoBoosterConfig>(loadBoosterConfig);
  const [activeBoostApp, setActiveBoostApp] = useState<string | null>(null);
  const [windowVisible, setWindowVisible] = useState(() => !document.hidden);
  const prevPowerGuidRef = useRef<string | null>(null);
  const prevWidgetVisibleRef = useRef<boolean>(false);
  const boostPrevPowerGuidRef = useRef<string | null>(null);
  const boostPrevWidgetVisibleRef = useRef<boolean>(false);
  const cpuHighStreakRef = useRef<number>(0);
  const ramHighStreakRef = useRef<number>(0);
  const boostMissCountRef = useRef<number>(0);
  const activeBoostAppRef = useRef<string | null>(null);
  activeBoostAppRef.current = activeBoostApp;
  const boosterConfigRef = useRef<AutoBoosterConfig>(boosterConfig);
  boosterConfigRef.current = boosterConfig;
  const focusBusyRef = useRef<boolean>(false);
  const settingsRef = useRef<AppSettings>(settings);
  settingsRef.current = settings;

  const [snapshot, setSnapshot] = useState<SystemSnapshot | null>(null);
  const [cpuHistory, setCpuHistory] = useState<number[]>([]);
  const [ramHistory, setRamHistory] = useState<number[]>([]);
  const [gpuHistory, setGpuHistory] = useState<number[]>([]);
  const [netDownHistory, setNetDownHistory] = useState<number[]>([]);
  const [netUpHistory, setNetUpHistory] = useState<number[]>([]);
  const [toasts, setToasts] = useState<ToastMessage[]>([]);
  const [watchdogEvents, setWatchdogEvents] = useState<WatchdogEvent[]>([]);

  const toastIdRef = useRef(1);
  const watchdogIdRef = useRef(1);
  const alertCooldownRef = useRef<Record<string, number>>({});
  const knownStartupsRef = useRef<Set<string> | null>(null);
  const knownActivePrivacyRef = useRef<Set<string> | null>(null);

  const updateSettings = useCallback(
    (updater: AppSettings | ((prev: AppSettings) => AppSettings)) => {
      setSettings((prev) => {
        const next = typeof updater === "function" ? updater(prev) : updater;
        try {
          localStorage.setItem(SETTINGS_KEY, JSON.stringify(next));
        } catch {
          // ignore
        }
        return next;
      });
    },
    []
  );

  const updateBoosterConfig = useCallback(
    (updater: AutoBoosterConfig | ((prev: AutoBoosterConfig) => AutoBoosterConfig)) => {
      setBoosterConfig((prev) => {
        const next = typeof updater === "function" ? updater(prev) : updater;
        try {
          localStorage.setItem(BOOSTER_KEY, JSON.stringify(next));
        } catch {
          // ignore
        }
        return next;
      });
    },
    []
  );

  useEffect(() => {
    document.documentElement.setAttribute("data-accent", settings.theme);
    document.documentElement.classList.toggle("light-theme", settings.lightMode);
  }, [settings.theme, settings.lightMode]);

  // Sync live taskbar temperature icon mode with Rust System Tray backend
  useEffect(() => {
    api.setTrayTempMode(settings.trayTempIcon).catch(() => {});
  }, [settings.trayTempIcon]);

  // Sync active language with Rust backend (Tray menu, Audit/Cleaner descriptions, HTML reports, Mini HUD)
  useEffect(() => {
    document.documentElement.lang = settings.language;
    api.setAppLanguage(settings.language).catch(() => {});
  }, [settings.language]);

  // Stay in sync when user toggles Core Temp mode from System Tray right-click menu
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    listen<boolean>("mydevice://tray-temp-changed", (event) => {
      if (disposed) return;
      const enabled = Boolean(event.payload);
      updateSettings((prev) =>
        prev.trayTempIcon === enabled ? prev : { ...prev, trayTempIcon: enabled }
      );
    })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  }, [updateSettings]);

  // Ctrl+K Global In-App Command Palette Listener
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setShowPalette((prev) => !prev);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const pushToast = useCallback((type: "success" | "error" | "info", text: string) => {
    const id = toastIdRef.current++;
    setToasts((prev) => [...prev.slice(-3), { id, type, text }]);
    setTimeout(() => {
      setToasts((prev) => prev.filter((t) => t.id !== id));
    }, 4500);
  }, []);

  const dismissToast = useCallback((id: number) => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

  const fireSmartAlert = useCallback(
    (key: string, title: string, body: string) => {
      if (focusMode || (activeBoostAppRef.current && boosterConfigRef.current.muteAlerts)) return;
      const now = Date.now();
      const last = alertCooldownRef.current[key] || 0;
      if (now - last < 5 * 60 * 1000) return;
      alertCooldownRef.current[key] = now;
      pushToast("error", `${title}: ${body}`);
      api.sendNotification(title, body).catch(() => {});
    },
    [pushToast, focusMode]
  );

  // Track window visibility & Tray quick-diagnose trigger
  useEffect(() => {
    let disposed = false;
    let unlistenVis: (() => void) | null = null;
    let unlistenDiag: (() => void) | null = null;

    const win = getCurrentWebviewWindow();
    Promise.all([win.isVisible(), win.isMinimized()])
      .then(([vis, min]) => {
        if (!disposed) setWindowVisible(vis && !min && !document.hidden);
      })
      .catch(() => {});

    const onDocVis = () => setWindowVisible(!document.hidden);
    document.addEventListener("visibilitychange", onDocVis);

    listen<boolean>("mydevice://visibility", (event) => {
      if (!disposed) setWindowVisible(Boolean(event.payload));
    })
      .then((fn) => {
        if (disposed) fn();
        else unlistenVis = fn;
      })
      .catch(() => {});

    listen<boolean>("mydevice://open-diagnose", () => {
      if (!disposed) setShowDiagnose(true);
    })
      .then((fn) => {
        if (disposed) fn();
        else unlistenDiag = fn;
      })
      .catch(() => {});

    return () => {
      disposed = true;
      document.removeEventListener("visibilitychange", onDocVis);
      if (unlistenVis) unlistenVis();
      if (unlistenDiag) unlistenDiag();
    };
  }, []);

  // Main System Telemetry Polling (auto-throttles in System Tray / minimized state)
  useEffect(() => {
    // When hidden in tray & both Smart Alerts and Auto-Clean are disabled, pause polling completely (0% background wakeups)
    if (!windowVisible && !settings.alertsEnabled && !settings.autoCleanEnabled) {
      return;
    }

    let active = true;
    let inFlight = false;
    const effectiveIntervalMs = windowVisible
      ? settings.pollIntervalMs
      : settings.alertsEnabled
      ? Math.max(settings.pollIntervalMs, 10000)
      : 60000;

    const poll = async () => {
      if (inFlight) return;
      inFlight = true;
      try {
        const snap = await api.getSystemSnapshot();
        if (!active) return;
        setSnapshot(snap);
        setCpuHistory((prev) => [...prev.slice(-(HISTORY_LIMIT - 1)), snap.cpuUsage]);
        setRamHistory((prev) => [...prev.slice(-(HISTORY_LIMIT - 1)), snap.memoryPercent]);
        setGpuHistory((prev) => [
          ...prev.slice(-(HISTORY_LIMIT - 1)),
          snap.gpu?.utilizationPercent ?? 0,
        ]);
        setNetDownHistory((prev) => [
          ...prev.slice(-(HISTORY_LIMIT - 1)),
          snap.netRxBytesPerSec,
        ]);
        setNetUpHistory((prev) => [...prev.slice(-(HISTORY_LIMIT - 1)), snap.netTxBytesPerSec]);

        const cur = settingsRef.current;
        const isEn = cur.language === "en";
        if (cur.alertsEnabled) {
          // Require sustained high usage (2+ ticks RAM, 3+ ticks CPU) so momentary spikes never spam false 100% alerts
          if (snap.memoryPercent >= cur.ramAlertThreshold) {
            ramHighStreakRef.current += 1;
            if (ramHighStreakRef.current >= 2) {
              fireSmartAlert(
                "ram",
                isEn ? "High RAM Warning" : "Peringatan RAM Tinggi",
                isEn
                  ? `RAM usage stayed at ${snap.memoryPercent.toFixed(0)}%.`
                  : `Penggunaan RAM bertahan di ${snap.memoryPercent.toFixed(0)}%.`
              );
            }
          } else {
            ramHighStreakRef.current = 0;
          }
          if (snap.cpuUsage >= cur.cpuAlertThreshold) {
            cpuHighStreakRef.current += 1;
            if (cpuHighStreakRef.current >= 3) {
              fireSmartAlert(
                "cpu",
                isEn ? "Sustained High CPU Warning" : "Peringatan CPU Tinggi Berkelanjutan",
                isEn
                  ? `CPU load stayed at ${snap.cpuUsage.toFixed(0)}%.`
                  : `Beban CPU terus tinggi di ${snap.cpuUsage.toFixed(0)}%.`
              );
            }
          } else {
            cpuHighStreakRef.current = 0;
          }
          const cDrive = snap.disks.find((d) =>
            d.mountPoint.toUpperCase().startsWith("C:")
          );
          if (cDrive) {
            const freeGb = cDrive.availableSpace / 1073741824;
            if (freeGb < cur.diskLowGbThreshold) {
              fireSmartAlert(
                "disk_c",
                isEn ? "Drive C: Running Low" : "Storage Drive C: Hampir Penuh",
                isEn
                  ? `Only ${freeGb.toFixed(1)} GB free remaining on Drive C:.`
                  : `Sisa ruang C: tinggal ${freeGb.toFixed(1)} GB.`
              );
            }
          }
          if (snap.battery && !snap.battery.isCharging && snap.battery.percent <= 15) {
            fireSmartAlert(
              "battery",
              isEn ? "Critical Battery" : "Baterai Kritis",
              isEn
                ? `Battery at ${snap.battery.percent}%. Plug in your charger soon.`
                : `Sisa baterai ${snap.battery.percent}%. Segera sambungkan charger.`
            );
          }
        }
      } catch {
        // ignore transient polling errors
      } finally {
        inFlight = false;
      }
    };

    if (windowVisible) {
      poll();
    }
    const interval = setInterval(poll, effectiveIntervalMs);
    return () => {
      active = false;
      clearInterval(interval);
    };
  }, [settings.pollIntervalMs, settings.alertsEnabled, settings.autoCleanEnabled, fireSmartAlert, windowVisible]);

  // Live Security & Privacy Watchdog (20s interval)
  useEffect(() => {
    if (!settings.watchdogEnabled) {
      knownActivePrivacyRef.current = null;
      knownStartupsRef.current = null;
      return;
    }
    let active = true;

    const tickWatchdog = async () => {
      try {
        const [priv, startups] = await Promise.all([
          api.getPrivacyAccess().catch(() => null),
          api.getStartupItems().catch(() => null),
        ]);
        if (!active) return;

        const isEn = settingsRef.current.language === "en";
        const nowTime = new Date().toLocaleTimeString(isEn ? "en-US" : "id-ID", { hour12: false });

        // Only update privacy baseline & diff when the IPC call actually succeeded
        if (priv !== null) {
          const activePrivKeys = new Set(
            priv.filter((p) => p.isActiveNow).map((p) => `${p.device}:${p.appName}`)
          );
          if (knownActivePrivacyRef.current !== null) {
            for (const key of activePrivKeys) {
              if (!knownActivePrivacyRef.current.has(key)) {
                const sep = key.indexOf(":");
                const dev = sep >= 0 ? key.slice(0, sep) : key;
                const appName = sep >= 0 ? key.slice(sep + 1) : key;
                const title = isEn ? `Watchdog: ${dev} Activated` : `Watchdog: ${dev} Diaktifkan`;
                const detail = isEn
                  ? `Application ${appName} just started using ${dev}.`
                  : `Aplikasi ${appName} baru saja mulai menggunakan ${dev}.`;
                setWatchdogEvents((prev) => [
                  { id: watchdogIdRef.current++, time: nowTime, severity: "warning", title, detail },
                  ...prev.slice(0, 29),
                ]);
                pushToast("info", `${title} — ${appName}`);
                api.sendNotification(title, detail).catch(() => {});
              }
            }
          }
          knownActivePrivacyRef.current = activePrivKeys;
        }

        // Only update startup baseline & diff when the IPC call actually succeeded
        if (startups !== null) {
          const startupKeys = new Set(startups.map((s) => `${s.name}|${s.command}`));
          if (knownStartupsRef.current !== null) {
            for (const s of startups) {
              // Ignore MyDevice's own Auto-Start entry so toggling Auto-Start never false-alerts
              if (s.name.trim().toLowerCase() === "mydevice") continue;
              const k = `${s.name}|${s.command}`;
              if (!knownStartupsRef.current.has(k)) {
                const title = isEn
                  ? "Watchdog: New Startup Item Detected"
                  : "Watchdog: Item Startup Baru Terdeteksi";
                const detail = isEn
                  ? `${s.name} (${s.scope}) was added to ${s.location}`
                  : `${s.name} (${s.scope}) ditambahkan ke ${s.location}`;
                setWatchdogEvents((prev) => [
                  { id: watchdogIdRef.current++, time: nowTime, severity: "warning", title, detail },
                  ...prev.slice(0, 29),
                ]);
                pushToast("error", `${title}: ${s.name}`);
                api.sendNotification(title, detail).catch(() => {});
              }
            }
          }
          knownStartupsRef.current = startupKeys;
        }
      } catch {
        // ignore
      }
    };

    tickWatchdog();
    const id = setInterval(tickWatchdog, 20000);
    return () => {
      active = false;
      clearInterval(id);
    };
  }, [settings.watchdogEnabled, pushToast]);

  // Auto-Booster / Smart App Rules (6s ultra-lightweight check; zero overhead when disabled)
  useEffect(() => {
    const enabledRules = boosterConfig.rules.filter((r) => r.enabled && r.exeName.trim().length > 0);
    const restoreBoost = async () => {
      if (!activeBoostAppRef.current) return;
      const prevApp = activeBoostAppRef.current;
      activeBoostAppRef.current = null;
      setActiveBoostApp(null);
      boostMissCountRef.current = 0;
      if (boostPrevPowerGuidRef.current) {
        await api.setPowerPlan(boostPrevPowerGuidRef.current).catch(() => {});
        boostPrevPowerGuidRef.current = null;
      }
      if (!boostPrevWidgetVisibleRef.current) {
        await api.setWidgetVisible(false).catch(() => {});
      }
      const isEn = settingsRef.current.language === "en";
      pushToast(
        "info",
        isEn
          ? `Auto-Booster ended (${prevApp} closed) — Power Plan & HUD restored.`
          : `Auto-Booster selesai (${prevApp} ditutup) — Power Plan & HUD dikembalikan.`
      );
    };

    if (!boosterConfig.enabled || enabledRules.length === 0) {
      if (activeBoostAppRef.current) {
        restoreBoost();
      }
      return;
    }

    let active = true;
    let busy = false;
    const exeList = enabledRules.map((r) => r.exeName.trim());

    const tickBooster = async () => {
      if (busy || !active) return;
      busy = true;
      try {
        const matchedExe = await api.findRunningMatchingApp(exeList);
        if (!active) return;

        if (matchedExe) {
          boostMissCountRef.current = 0;
          if (!activeBoostAppRef.current) {
            const matchedRule = enabledRules.find(
              (r) => r.exeName.trim().toLowerCase() === matchedExe.toLowerCase()
            );
            const displayLabel = matchedRule?.label || matchedExe;
            activeBoostAppRef.current = displayLabel;
            setActiveBoostApp(displayLabel);

            const cfg = boosterConfigRef.current;
            const [plans, wasWidgetOpen] = await Promise.all([
              cfg.autoHighPerformance ? api.getPowerPlans().catch(() => []) : Promise.resolve([]),
              cfg.autoShowHud ? api.isWidgetVisible().catch(() => false) : Promise.resolve(true),
            ]);
            if (!active) return;
            boostPrevWidgetVisibleRef.current = wasWidgetOpen;

            if (cfg.autoHighPerformance && plans.length > 0) {
              const curr = plans.find((p) => p.isActive);
              if (curr) boostPrevPowerGuidRef.current = curr.guid;
              const high =
                plans.find((p) => p.guid.toLowerCase() === "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c") ||
                plans.find((p) => p.guid.toLowerCase() === "e9a42b02-d5df-448d-aa00-03f14749eb61") ||
                plans.find((p) => p.name.toLowerCase().includes("high"));
              if (high && !high.isActive) {
                await api.setPowerPlan(high.guid).catch(() => {});
                if (!active) return;
              }
            }
            if (cfg.autoTrimRam) {
              await api.trimRam().catch(() => {});
              if (!active) return;
            }
            if (cfg.autoShowHud) {
              await api.setWidgetVisible(true).catch(() => {});
              if (!active) return;
            }

            const isEn = settingsRef.current.language === "en";
            const msg = isEn
              ? `Auto-Booster activated for ${displayLabel}!`
              : `Auto-Booster aktif otomatis untuk ${displayLabel}!`;
            pushToast("success", msg);
            api.sendNotification("MyDevice Auto-Booster", msg).catch(() => {});
          }
        } else if (activeBoostAppRef.current) {
          // 2 consecutive misses (~12s grace period) avoids flickering during game launcher handoff
          boostMissCountRef.current += 1;
          if (boostMissCountRef.current >= 2) {
            await restoreBoost();
          }
        }
      } catch {
        // ignore transient IPC errors
      } finally {
        busy = false;
      }
    };

    tickBooster();
    const timer = setInterval(tickBooster, 6000);
    return () => {
      active = false;
      clearInterval(timer);
    };
  }, [boosterConfig.enabled, boosterConfig.rules, pushToast]);

  const handleRestartAdmin = async () => {
    try {
      const res = await api.runQuickAction("restart_as_admin");
      pushToast(res.ok ? "info" : "error", res.message);
    } catch (e) {
      pushToast("error", String(e));
    }
  };

  const handleHideToTray = async () => {
    try {
      await api.hideToTray();
    } catch (e) {
      pushToast("error", String(e));
    }
  };

  const handleToggleWidget = async () => {
    try {
      const open = await api.toggleWidget();
      const isEn = settingsRef.current.language === "en";
      pushToast(
        "info",
        open
          ? isEn
            ? "Mini HUD Widget shown."
            : "Mini HUD Widget ditampilkan."
          : isEn
          ? "Mini HUD Widget hidden."
          : "Mini HUD Widget disembunyikan."
      );
    } catch (e) {
      pushToast("error", String(e));
    }
  };

  const handleToggleFocusMode = async () => {
    if (focusBusyRef.current) return;
    focusBusyRef.current = true;
    const isEn = settingsRef.current.language === "en";
    try {
      if (!focusMode) {
        const [plans, wasWidgetOpen] = await Promise.all([
          api.getPowerPlans().catch(() => []),
          api.isWidgetVisible().catch(() => false),
        ]);
        prevWidgetVisibleRef.current = wasWidgetOpen;
        const current = plans.find((p) => p.isActive);
        if (current) prevPowerGuidRef.current = current.guid;
        // Match official High Performance or Ultimate Performance GUIDs first (works on non-English Windows)
        const high =
          plans.find((p) => p.guid.toLowerCase() === "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c") ||
          plans.find((p) => p.guid.toLowerCase() === "e9a42b02-d5df-448d-aa00-03f14749eb61") ||
          plans.find((p) => p.name.toLowerCase().includes("high"));
        let switchedHigh = false;
        if (high) {
          await api
            .setPowerPlan(high.guid)
            .then(() => {
              switchedHigh = true;
            })
            .catch(() => {});
        }
        await api.setWidgetVisible(true).catch(() => {});
        setFocusMode(true);
        pushToast(
          "success",
          switchedHigh
            ? isEn
              ? "Focus / Gaming Mode enabled: High Performance, Mini HUD open, non-critical alerts muted."
              : "Focus / Gaming Mode aktif: High Performance, Mini HUD terbuka, alert non-kritis diredam."
            : isEn
            ? "Focus / Gaming Mode enabled: Mini HUD open & non-critical alerts muted (High Performance plan not available on this device)."
            : "Focus / Gaming Mode aktif: Mini HUD terbuka & alert non-kritis diredam (Power Plan High Performance tidak tersedia di perangkat ini)."
        );
      } else {
        if (prevPowerGuidRef.current) {
          await api.setPowerPlan(prevPowerGuidRef.current).catch(() => {});
          prevPowerGuidRef.current = null;
        }
        if (!prevWidgetVisibleRef.current) {
          await api.setWidgetVisible(false).catch(() => {});
        }
        setFocusMode(false);
        pushToast(
          "info",
          isEn
            ? "Focus / Gaming Mode disabled; Power Plan & Mini HUD restored."
            : "Focus / Gaming Mode dimatikan, Power Plan & Mini HUD dikembalikan."
        );
      }
    } catch (e) {
      pushToast("error", String(e));
    } finally {
      focusBusyRef.current = false;
    }
  };

  const handleQuickAction = async (action: string) => {
    try {
      const res = await api.runQuickAction(action);
      pushToast(res.ok ? "success" : "error", res.message);
    } catch (e) {
      pushToast("error", String(e));
    }
  };

  const handleTrimRam = async () => {
    try {
      const res = await api.trimRam();
      const freed = formatBytes(res.freedBytes);
      const msg =
        settings.language === "en"
          ? `RAM Trim complete: ${freed} freed across ${res.trimmedProcesses} processes (${res.beforePercent.toFixed(1)}% → ${res.afterPercent.toFixed(1)}%)`
          : `RAM Trim selesai: ${freed} dibebaskan dari ${res.trimmedProcesses} proses (${res.beforePercent.toFixed(1)}% → ${res.afterPercent.toFixed(1)}%)`;
      pushToast("success", msg);
    } catch (e) {
      pushToast("error", String(e));
    }
  };

  const autoCleanInFlightRef = useRef(false);
  const handleRunAutoClean = useCallback(
    async (reason?: string) => {
      if (autoCleanInFlightRef.current) return;
      autoCleanInFlightRef.current = true;
      try {
        const res = await api.runCleaner(["user_temp", "browser_cache"]);
        updateSettings((prev) => ({
          ...prev,
          lastAutoCleanAt: Date.now(),
          lastAutoCleanFreed: res.freedBytes,
        }));
        const lang = settingsRef.current.language;
        const label =
          lang === "en"
            ? `Auto-Clean${reason ? ` (${reason})` : ""}: freed ${formatBytes(res.freedBytes)} (${res.deletedFiles} files)`
            : `Auto-Clean${reason ? ` (${reason})` : ""}: ${formatBytes(res.freedBytes)} dibebaskan (${res.deletedFiles} file)`;
        pushToast("success", label);
        if (reason) {
          api.sendNotification("MyDevice Auto-Clean", label).catch(() => {});
        }
      } catch (e) {
        if (!reason) pushToast("error", String(e));
      } finally {
        autoCleanInFlightRef.current = false;
      }
    },
    [updateSettings, pushToast]
  );

  // Scheduled Auto-Clean background trigger (re-evaluates over multi-day tray uptime, 24h cooldown)
  useEffect(() => {
    if (!settings.autoCleanEnabled || !snapshot || autoCleanInFlightRef.current) return;
    const now = Date.now();
    // On first enable (lastAutoCleanAt === null), set baseline timestamp rather than cleaning immediately
    if (settings.lastAutoCleanAt === null) {
      updateSettings((prev) =>
        prev.lastAutoCleanAt === null ? { ...prev, lastAutoCleanAt: now } : prev
      );
      return;
    }
    const hoursSinceLast = (now - settings.lastAutoCleanAt) / 3_600_000;
    if (hoursSinceLast < 24) return;

    const intervalDue = hoursSinceLast >= settings.autoCleanIntervalDays * 24;
    const cDrive = snapshot.disks.find((d) => d.mountPoint.toUpperCase().startsWith("C:"));
    const freeGb = cDrive ? cDrive.availableSpace / 1_073_741_824 : 999;
    const lowDiskDue = freeGb < settings.autoCleanLowDiskGb;

    if (intervalDue || lowDiskDue) {
      const reason = lowDiskDue
        ? `Drive C: < ${settings.autoCleanLowDiskGb} GB`
        : settings.language === "en"
        ? "scheduled"
        : "terjadwal";
      handleRunAutoClean(reason);
    }
  }, [
    settings.autoCleanEnabled,
    settings.lastAutoCleanAt,
    settings.autoCleanIntervalDays,
    settings.autoCleanLowDiskGb,
    settings.language,
    snapshot,
    handleRunAutoClean,
    updateSettings,
  ]);

  return (
    <div className="h-screen w-screen flex flex-col bg-slate-950 text-slate-100 overflow-hidden border border-slate-800/80">
      <Titlebar
        language={settings.language}
        onToggleLanguage={() =>
          updateSettings({
            ...settings,
            language: settings.language === "id" ? "en" : "id",
          })
        }
        focusMode={focusMode}
        onToggleFocusMode={handleToggleFocusMode}
        watchdogEnabled={settings.watchdogEnabled}
        activeBoostApp={activeBoostApp}
        onOpenCommandPalette={() => setShowPalette(true)}
      />

      <div className="flex-1 min-h-0 flex overflow-hidden">
        <Sidebar
          activeTab={activeTab}
          onSelect={setActiveTab}
          language={settings.language}
          hostname={snapshot?.hostname}
          username={snapshot?.username}
          isAdmin={snapshot?.isAdmin}
          watchdogCount={watchdogEvents.length}
          onRestartAdmin={handleRestartAdmin}
          onHideToTray={handleHideToTray}
          onToggleWidget={handleToggleWidget}
          onOpenSettings={() => setShowSettings(true)}
        />

        <main className="flex-1 min-w-0 h-full overflow-y-auto bg-slate-950">
          <div className="max-w-7xl mx-auto p-5 h-full">
            {activeTab === "dashboard" && (
              <DashboardPage
                snapshot={snapshot}
                accentTheme={settings.theme}
                language={settings.language}
                focusMode={focusMode}
                cpuHistory={cpuHistory}
                ramHistory={ramHistory}
                gpuHistory={gpuHistory}
                netDownHistory={netDownHistory}
                netUpHistory={netUpHistory}
                onNavigate={setActiveTab}
                onToggleFocusMode={handleToggleFocusMode}
                onTrimRam={handleTrimRam}
                onOpenDiagnose={() => setShowDiagnose(true)}
                compactMode={settings.compactMode}
                onToggleCompactMode={() =>
                  updateSettings({ ...settings, compactMode: !settings.compactMode })
                }
                onToast={pushToast}
              />
            )}
            <Suspense
              fallback={
                <div className="h-full flex items-center justify-center text-xs text-slate-500">
                  {settings.language === "en" ? "Loading module..." : "Memuat modul..."}
                </div>
              }
            >
              {activeTab === "processes" && (
                <ProcessesPage
                  isVisible={windowVisible}
                  language={settings.language}
                  onToast={pushToast}
                />
              )}
              {activeTab === "storage" && (
                <StoragePage language={settings.language} onToast={pushToast} />
              )}
              {activeTab === "security" && (
                <SecurityPage
                  language={settings.language}
                  watchdogEvents={watchdogEvents}
                  onClearWatchdog={() => setWatchdogEvents([])}
                  onToast={pushToast}
                />
              )}
              {activeTab === "tools" && (
                <ToolsPage
                  language={settings.language}
                  boosterConfig={boosterConfig}
                  activeBoostApp={activeBoostApp}
                  onUpdateBooster={updateBoosterConfig}
                  onToast={pushToast}
                />
              )}
              {activeTab === "help" && (
                <HelpPage language={settings.language} onToast={pushToast} />
              )}
            </Suspense>
          </div>
        </main>
      </div>

      {showSettings && (
        <Suspense fallback={null}>
          <SettingsModal
            settings={settings}
            onChange={updateSettings}
            onRunAutoCleanNow={() => handleRunAutoClean()}
            onClose={() => setShowSettings(false)}
            onToast={pushToast}
          />
        </Suspense>
      )}

      {showPalette && (
        <Suspense fallback={null}>
          <CommandPalette
            language={settings.language}
            onClose={() => setShowPalette(false)}
            onNavigate={setActiveTab}
            onQuickAction={handleQuickAction}
            onTrimRam={handleTrimRam}
            onOpenDiagnose={() => setShowDiagnose(true)}
            onExportReport={() =>
              api
                .exportHealthReport()
                .then((p) =>
                  pushToast(
                    "success",
                    settings.language === "en"
                      ? `HTML report saved: ${p}`
                      : `Laporan HTML dibuat: ${p}`
                  )
                )
                .catch((e) => pushToast("error", String(e)))
            }
            onToggleFocus={handleToggleFocusMode}
            onToggleWidget={handleToggleWidget}
            onToggleLightMode={() =>
              updateSettings({ ...settings, lightMode: !settings.lightMode })
            }
          />
        </Suspense>
      )}

      {showDiagnose && (
        <Suspense fallback={null}>
          <DiagnoseModal
            language={settings.language}
            onClose={() => setShowDiagnose(false)}
            onNavigate={setActiveTab}
            onTrimRam={handleTrimRam}
            onToast={pushToast}
          />
        </Suspense>
      )}

      <ToastContainer toasts={toasts} onDismiss={dismissToast} />
    </div>
  );
}
