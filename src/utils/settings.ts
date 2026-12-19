import type { AccentTheme, AppLanguage, AppSettings } from "../types";

const SETTINGS_KEY = "mydevice_web_settings_v1";

export const POLL_INTERVAL_OPTIONS_MS = [1000, 2000, 5000] as const;

const ACCENTS: readonly AccentTheme[] = ["cyan", "emerald", "amber", "violet"];

function detectLanguage(): AppLanguage {
  const preferred = (navigator.language || "").toLowerCase();
  return preferred.startsWith("id") ? "id" : "en";
}

function defaultSettings(): AppSettings {
  return {
    theme: "cyan",
    lightMode: false,
    language: detectLanguage(),
    pollIntervalMs: 2000,
    alertsEnabled: true,
    ramAlertThreshold: 90,
    cpuAlertThreshold: 95,
    diskAlertPercent: 90,
    compactMode: false,
  };
}

function clampInt(value: unknown, min: number, max: number, fallback: number): number {
  const parsed = Math.round(Number(value));
  return Number.isFinite(parsed) ? Math.min(max, Math.max(min, parsed)) : fallback;
}

/** Stored settings come from localStorage, so every field is validated before use. */
export function loadSettings(): AppSettings {
  const defaults = defaultSettings();
  try {
    const raw = localStorage.getItem(SETTINGS_KEY);
    if (!raw) return defaults;
    const stored = JSON.parse(raw) as Partial<Record<keyof AppSettings, unknown>>;
    return {
      theme: ACCENTS.includes(stored.theme as AccentTheme)
        ? (stored.theme as AccentTheme)
        : defaults.theme,
      lightMode: typeof stored.lightMode === "boolean" ? stored.lightMode : defaults.lightMode,
      language: stored.language === "id" || stored.language === "en" ? stored.language : defaults.language,
      pollIntervalMs: (POLL_INTERVAL_OPTIONS_MS as readonly number[]).includes(
        stored.pollIntervalMs as number
      )
        ? (stored.pollIntervalMs as number)
        : defaults.pollIntervalMs,
      alertsEnabled:
        typeof stored.alertsEnabled === "boolean" ? stored.alertsEnabled : defaults.alertsEnabled,
      ramAlertThreshold: clampInt(stored.ramAlertThreshold, 50, 99, defaults.ramAlertThreshold),
      cpuAlertThreshold: clampInt(stored.cpuAlertThreshold, 50, 100, defaults.cpuAlertThreshold),
      diskAlertPercent: clampInt(stored.diskAlertPercent, 50, 99, defaults.diskAlertPercent),
      compactMode: typeof stored.compactMode === "boolean" ? stored.compactMode : defaults.compactMode,
    };
  } catch {
    return defaults;
  }
}

export function saveSettings(settings: AppSettings): void {
  try {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(settings));
  } catch {
    // Storage can be unavailable (private mode, quota); settings then last for this tab only.
  }
}

/** Applies accent, light/dark mode and document language to the page. */
export function applyAppearance(settings: AppSettings): void {
  const root = document.documentElement;
  root.setAttribute("data-accent", settings.theme);
  root.classList.toggle("light-theme", settings.lightMode);
  root.lang = settings.language;
}
