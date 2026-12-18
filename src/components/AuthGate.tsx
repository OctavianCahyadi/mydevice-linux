import React, { useCallback, useEffect, useRef, useState } from "react";
import { RefreshCw, ServerCrash } from "lucide-react";
import App from "../App";
import { ApiError, UNAUTHORIZED_EVENT, api, setApiLanguage } from "../api";
import { LoginPage } from "../pages/LoginPage";
import type { AppSettings, SessionUser } from "../types";
import { applyAppearance, saveSettings } from "../utils/settings";

type AuthState =
  | { status: "checking" }
  | { status: "unreachable"; message: string }
  | { status: "anonymous"; notice?: "expired" | "signedOut" }
  | { status: "authenticated"; user: SessionUser };

export type SettingsUpdater = AppSettings | ((prev: AppSettings) => AppSettings);

const RETRY_INTERVAL_MS = 5000;

interface AuthGateProps {
  initialSettings: AppSettings;
}

/** Owns the session and the browser-local settings; shows the login page until the server accepts a session. */
export const AuthGate: React.FC<AuthGateProps> = ({ initialSettings }) => {
  const [settings, setSettings] = useState<AppSettings>(initialSettings);
  const settingsRef = useRef<AppSettings>(initialSettings);
  const [auth, setAuth] = useState<AuthState>({ status: "checking" });

  const updateSettings = useCallback((updater: SettingsUpdater) => {
    const next = typeof updater === "function" ? updater(settingsRef.current) : updater;
    settingsRef.current = next;
    saveSettings(next);
    applyAppearance(next);
    setApiLanguage(next.language);
    setSettings(next);
  }, []);

  const checkSession = useCallback(async () => {
    try {
      const user = await api.me();
      setAuth({ status: "authenticated", user });
    } catch (error) {
      if (error instanceof ApiError && error.status === 401) {
        setAuth((prev) => (prev.status === "anonymous" ? prev : { status: "anonymous" }));
      } else {
        setAuth({ status: "unreachable", message: String(error) });
      }
    }
  }, []);

  useEffect(() => {
    checkSession();
  }, [checkSession]);

  // Keep retrying while the server is down (restart, deploy, network drop).
  useEffect(() => {
    if (auth.status !== "unreachable") return;
    const timer = window.setInterval(checkSession, RETRY_INTERVAL_MS);
    return () => window.clearInterval(timer);
  }, [auth.status, checkSession]);

  useEffect(() => {
    const onUnauthorized = () => {
      setAuth((prev) =>
        prev.status === "authenticated" ? { status: "anonymous", notice: "expired" } : prev
      );
    };
    window.addEventListener(UNAUTHORIZED_EVENT, onUnauthorized);
    return () => window.removeEventListener(UNAUTHORIZED_EVENT, onUnauthorized);
  }, []);

  const handleLogout = useCallback(async () => {
    try {
      await api.logout();
    } catch {
      // The cookie may already be invalid; the login page is shown either way.
    }
    setAuth({ status: "anonymous", notice: "signedOut" });
  }, []);

  const en = settings.language === "en";

  if (auth.status === "authenticated") {
    return (
      <App
        user={auth.user}
        settings={settings}
        onUpdateSettings={updateSettings}
        onLogout={handleLogout}
      />
    );
  }

  if (auth.status === "anonymous") {
    return (
      <LoginPage
        language={settings.language}
        lightMode={settings.lightMode}
        notice={auth.notice}
        onToggleLanguage={() =>
          updateSettings((prev) => ({ ...prev, language: prev.language === "id" ? "en" : "id" }))
        }
        onToggleLightMode={() =>
          updateSettings((prev) => ({ ...prev, lightMode: !prev.lightMode }))
        }
        onSignedIn={(user) => setAuth({ status: "authenticated", user })}
      />
    );
  }

  return (
    <div className="h-dvh w-full flex items-center justify-center bg-slate-950 text-slate-100 p-6">
      {auth.status === "checking" ? (
        <div className="flex items-center gap-2.5 text-sm text-slate-400">
          <RefreshCw className="w-4 h-4 animate-spin" />
          {en ? "Connecting to the server..." : "Menghubungkan ke server..."}
        </div>
      ) : (
        <div className="max-w-sm text-center space-y-3">
          <ServerCrash className="w-9 h-9 text-amber-400 mx-auto" />
          <h1 className="text-base font-bold text-slate-50">
            {en ? "Server is not reachable" : "Server tidak dapat dihubungi"}
          </h1>
          <p className="text-xs text-slate-400 leading-relaxed">{auth.message}</p>
          <p className="text-[11px] text-slate-500">
            {en
              ? "Retrying automatically every 5 seconds."
              : "Mencoba ulang otomatis setiap 5 detik."}
          </p>
          <button
            onClick={checkSession}
            className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg bg-slate-900 hover:bg-slate-800 border border-slate-700 text-xs font-medium text-slate-200 cursor-pointer"
          >
            <RefreshCw className="w-3.5 h-3.5" />
            {en ? "Retry now" : "Coba sekarang"}
          </button>
        </div>
      )}
    </div>
  );
};
