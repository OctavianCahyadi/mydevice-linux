import React, { Suspense, lazy, useCallback, useEffect, useRef, useState } from "react";
import { api } from "./api";
import type { SettingsUpdater } from "./components/AuthGate";
import type {
  AppSettings,
  NavTab,
  SessionUser,
  SystemSnapshot,
  ToastMessage,
  ToastType,
} from "./types";
import { TopBar } from "./components/TopBar";
import { Sidebar } from "./components/Sidebar";
import { ToastContainer } from "./components/Toast";
import { DashboardPage } from "./pages/DashboardPage";

// Secondary pages and modals are split out so the dashboard loads fast on slow links.
const ProcessesPage = lazy(() =>
  import("./pages/ProcessesPage").then((m) => ({ default: m.ProcessesPage }))
);
const StoragePage = lazy(() =>
  import("./pages/StoragePage").then((m) => ({ default: m.StoragePage }))
);
const PackagesPage = lazy(() =>
  import("./pages/PackagesPage").then((m) => ({ default: m.PackagesPage }))
);
const ServicesPage = lazy(() =>
  import("./pages/ServicesPage").then((m) => ({ default: m.ServicesPage }))
);
const LogsPage = lazy(() => import("./pages/LogsPage").then((m) => ({ default: m.LogsPage })));
const SecurityPage = lazy(() =>
  import("./pages/SecurityPage").then((m) => ({ default: m.SecurityPage }))
);
const HelpPage = lazy(() => import("./pages/HelpPage").then((m) => ({ default: m.HelpPage })));
const SettingsModal = lazy(() =>
  import("./components/SettingsModal").then((m) => ({ default: m.SettingsModal }))
);
const CommandPalette = lazy(() =>
  import("./components/CommandPalette").then((m) => ({ default: m.CommandPalette }))
);

const HISTORY_LIMIT = 60;
const ALERT_COOLDOWN_MS = 5 * 60 * 1000;
/** Consecutive failed polls before the "connection lost" state is shown. */
const OFFLINE_AFTER_FAILURES = 2;

interface AppProps {
  user: SessionUser;
  settings: AppSettings;
  onUpdateSettings: (updater: SettingsUpdater) => void;
  onLogout: () => void;
}

function pushLimited(prev: number[], value: number): number[] {
  return [...prev.slice(-(HISTORY_LIMIT - 1)), value];
}

export default function App({ user, settings, onUpdateSettings, onLogout }: AppProps) {
  const [activeTab, setActiveTab] = useState<NavTab>("dashboard");
  const [showSettings, setShowSettings] = useState(false);
  const [showPalette, setShowPalette] = useState(false);
  const [mobileNavOpen, setMobileNavOpen] = useState(false);
  const [pageVisible, setPageVisible] = useState(() => !document.hidden);
  const [connected, setConnected] = useState(true);
  // Unit handed over by "Open in Logs" on the Services page. The request counter remounts the
  // Logs page so the same unit can be opened twice in a row.
  const [logsTarget, setLogsTarget] = useState<{ unit: string; request: number }>({
    unit: "",
    request: 0,
  });

  const [snapshot, setSnapshot] = useState<SystemSnapshot | null>(null);
  const [cpuHistory, setCpuHistory] = useState<number[]>([]);
  const [ramHistory, setRamHistory] = useState<number[]>([]);
  const [loadHistory, setLoadHistory] = useState<number[]>([]);
  const [netDownHistory, setNetDownHistory] = useState<number[]>([]);
  const [netUpHistory, setNetUpHistory] = useState<number[]>([]);
  const [toasts, setToasts] = useState<ToastMessage[]>([]);

  const settingsRef = useRef<AppSettings>(settings);
  settingsRef.current = settings;
  const toastIdRef = useRef(1);
  const toastTimersRef = useRef<number[]>([]);
  const alertCooldownRef = useRef<Record<string, number>>({});
  const cpuHighStreakRef = useRef(0);
  const ramHighStreakRef = useRef(0);
  const failedPollsRef = useRef(0);

  useEffect(() => {
    const timers = toastTimersRef.current;
    return () => {
      for (const id of timers) window.clearTimeout(id);
    };
  }, []);

  const dismissToast = useCallback((id: number) => {
    setToasts((prev) => prev.filter((toast) => toast.id !== id));
  }, []);

  const pushToast = useCallback(
    (type: ToastType, text: string) => {
      const id = toastIdRef.current++;
      setToasts((prev) => [...prev.slice(-3), { id, type, text }]);
      const timer = window.setTimeout(() => {
        toastTimersRef.current = toastTimersRef.current.filter((t) => t !== timer);
        dismissToast(id);
      }, 5000);
      toastTimersRef.current.push(timer);
    },
    [dismissToast]
  );

  const fireAlert = useCallback(
    (key: string, title: string, body: string) => {
      const now = Date.now();
      if (now - (alertCooldownRef.current[key] || 0) < ALERT_COOLDOWN_MS) return;
      alertCooldownRef.current[key] = now;
      pushToast("error", `${title}: ${body}`);
    },
    [pushToast]
  );

  const checkAlerts = useCallback(
    (snap: SystemSnapshot) => {
      const cur = settingsRef.current;
      if (!cur.alertsEnabled) return;
      const en = cur.language === "en";

      // Require sustained load (2 polls for RAM, 3 for CPU) so short spikes do not raise alerts.
      if (snap.memoryPercent >= cur.ramAlertThreshold) {
        ramHighStreakRef.current += 1;
        if (ramHighStreakRef.current >= 2) {
          fireAlert(
            "ram",
            en ? "High memory usage" : "Penggunaan memori tinggi",
            en
              ? `RAM stayed at ${snap.memoryPercent.toFixed(0)}%.`
              : `RAM bertahan di ${snap.memoryPercent.toFixed(0)}%.`
          );
        }
      } else {
        ramHighStreakRef.current = 0;
      }

      if (snap.cpuUsage >= cur.cpuAlertThreshold) {
        cpuHighStreakRef.current += 1;
        if (cpuHighStreakRef.current >= 3) {
          fireAlert(
            "cpu",
            en ? "Sustained high CPU" : "CPU tinggi berkelanjutan",
            en
              ? `CPU load stayed at ${snap.cpuUsage.toFixed(0)}%.`
              : `Beban CPU bertahan di ${snap.cpuUsage.toFixed(0)}%.`
          );
        }
      } else {
        cpuHighStreakRef.current = 0;
      }

      for (const disk of snap.disks) {
        if (disk.usedPercent >= cur.diskAlertPercent) {
          fireAlert(
            `disk:${disk.mountPoint}`,
            en ? "Disk almost full" : "Disk hampir penuh",
            en
              ? `${disk.mountPoint} is ${disk.usedPercent.toFixed(0)}% full.`
              : `${disk.mountPoint} terisi ${disk.usedPercent.toFixed(0)}%.`
          );
        }
      }
    },
    [fireAlert]
  );

  useEffect(() => {
    const onVisibility = () => setPageVisible(!document.hidden);
    document.addEventListener("visibilitychange", onVisibility);
    return () => document.removeEventListener("visibilitychange", onVisibility);
  }, []);

  // Ctrl+K / Cmd+K opens the command palette.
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

  // Live telemetry polling. Paused while the tab is hidden: the server keeps recording the
  // 24h history on its own, so nothing is lost.
  useEffect(() => {
    if (!pageVisible) return;
    let active = true;
    let inFlight = false;

    const poll = async () => {
      if (inFlight) return;
      inFlight = true;
      try {
        const snap = await api.getSystemSnapshot();
        if (!active) return;
        failedPollsRef.current = 0;
        setConnected(true);
        setSnapshot(snap);
        setCpuHistory((prev) => pushLimited(prev, snap.cpuUsage));
        setRamHistory((prev) => pushLimited(prev, snap.memoryPercent));
        setLoadHistory((prev) => pushLimited(prev, snap.loadAverage[0]));
        setNetDownHistory((prev) => pushLimited(prev, snap.netRxBytesPerSec));
        setNetUpHistory((prev) => pushLimited(prev, snap.netTxBytesPerSec));
        checkAlerts(snap);
      } catch {
        if (!active) return;
        // A 401 is handled globally (back to the login page); anything else means the link or
        // the server is having trouble, so the next poll simply tries again.
        failedPollsRef.current += 1;
        if (failedPollsRef.current >= OFFLINE_AFTER_FAILURES) setConnected(false);
      } finally {
        inFlight = false;
      }
    };

    poll();
    const interval = window.setInterval(poll, settings.pollIntervalMs);
    return () => {
      active = false;
      window.clearInterval(interval);
    };
  }, [settings.pollIntervalMs, pageVisible, checkAlerts]);

  const navigate = useCallback((tab: NavTab) => {
    // Opening Logs from the menu starts without the unit filter of an earlier "Open in Logs".
    if (tab === "logs") {
      setLogsTarget((prev) => (prev.unit ? { unit: "", request: prev.request + 1 } : prev));
    }
    setActiveTab(tab);
    setMobileNavOpen(false);
  }, []);

  const openLogsFor = useCallback((unit: string) => {
    setLogsTarget((prev) => ({ unit, request: prev.request + 1 }));
    setActiveTab("logs");
    setMobileNavOpen(false);
  }, []);

  const toggleLanguage = useCallback(
    () => onUpdateSettings((prev) => ({ ...prev, language: prev.language === "id" ? "en" : "id" })),
    [onUpdateSettings]
  );
  const toggleLightMode = useCallback(
    () => onUpdateSettings((prev) => ({ ...prev, lightMode: !prev.lightMode })),
    [onUpdateSettings]
  );
  const toggleCompactMode = useCallback(
    () => onUpdateSettings((prev) => ({ ...prev, compactMode: !prev.compactMode })),
    [onUpdateSettings]
  );
  const openSettings = useCallback(() => {
    setMobileNavOpen(false);
    setShowSettings(true);
  }, []);

  const en = settings.language === "en";

  return (
    <div className="h-dvh w-full flex flex-col bg-slate-950 text-slate-100 overflow-hidden">
      <TopBar
        language={settings.language}
        lightMode={settings.lightMode}
        hostname={snapshot?.hostname}
        connected={connected}
        username={user.username}
        onToggleLanguage={toggleLanguage}
        onToggleLightMode={toggleLightMode}
        onOpenCommandPalette={() => setShowPalette(true)}
        onOpenMenu={() => setMobileNavOpen(true)}
        onLogout={onLogout}
      />

      <div className="flex-1 min-h-0 flex overflow-hidden">
        <Sidebar
          activeTab={activeTab}
          onSelect={navigate}
          language={settings.language}
          hostname={snapshot?.hostname}
          osUser={snapshot?.username}
          isRoot={snapshot?.isRoot}
          webUser={user.username}
          serverVersion={user.serverVersion}
          mobileOpen={mobileNavOpen}
          onCloseMobile={() => setMobileNavOpen(false)}
          onOpenSettings={openSettings}
          onLogout={onLogout}
        />

        <main className="flex-1 min-w-0 h-full overflow-y-auto bg-slate-950">
          <div className="max-w-7xl mx-auto p-3.5 sm:p-5 h-full">
            {activeTab === "dashboard" && (
              <DashboardPage
                snapshot={snapshot}
                accentTheme={settings.theme}
                language={settings.language}
                cpuHistory={cpuHistory}
                ramHistory={ramHistory}
                loadHistory={loadHistory}
                netDownHistory={netDownHistory}
                netUpHistory={netUpHistory}
                diskAlertPercent={settings.diskAlertPercent}
                onNavigate={navigate}
                compactMode={settings.compactMode}
                onToggleCompactMode={toggleCompactMode}
              />
            )}
            <Suspense
              fallback={
                <div className="h-full flex items-center justify-center text-xs text-slate-500">
                  {en ? "Loading..." : "Memuat..."}
                </div>
              }
            >
              {activeTab === "processes" && (
                <ProcessesPage
                  isVisible={pageVisible}
                  language={settings.language}
                  isRoot={snapshot?.isRoot ?? true}
                  onToast={pushToast}
                />
              )}
              {activeTab === "services" && (
                <ServicesPage
                  isVisible={pageVisible}
                  language={settings.language}
                  onToast={pushToast}
                  onOpenLogs={openLogsFor}
                />
              )}
              {activeTab === "storage" && (
                <StoragePage
                  language={settings.language}
                  disks={snapshot?.disks ?? []}
                  isRoot={snapshot?.isRoot ?? true}
                  onToast={pushToast}
                />
              )}
              {activeTab === "packages" && (
                <PackagesPage
                  isVisible={pageVisible}
                  language={settings.language}
                  onToast={pushToast}
                />
              )}
              {activeTab === "security" && (
                <SecurityPage language={settings.language} onToast={pushToast} onNavigate={navigate} />
              )}
              {activeTab === "logs" && (
                <LogsPage
                  key={logsTarget.request}
                  isVisible={pageVisible}
                  language={settings.language}
                  initialUnit={logsTarget.unit}
                />
              )}
              {activeTab === "help" && (
                <HelpPage language={settings.language} serverVersion={user.serverVersion} />
              )}
            </Suspense>
          </div>
        </main>
      </div>

      {showSettings && (
        <Suspense fallback={null}>
          <SettingsModal
            settings={settings}
            username={user.username}
            onChange={onUpdateSettings}
            onClose={() => setShowSettings(false)}
          />
        </Suspense>
      )}

      {showPalette && (
        <Suspense fallback={null}>
          <CommandPalette
            language={settings.language}
            onClose={() => setShowPalette(false)}
            onNavigate={navigate}
            onOpenSettings={openSettings}
            onToggleLightMode={toggleLightMode}
            onToggleLanguage={toggleLanguage}
            onToggleCompactMode={toggleCompactMode}
            onLogout={onLogout}
          />
        </Suspense>
      )}

      <ToastContainer toasts={toasts} onDismiss={dismissToast} />
    </div>
  );
}
