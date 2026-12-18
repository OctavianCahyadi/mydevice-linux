import type { AccentTheme, AppLanguage } from "../types";

export const ACCENT_HEX_MAP: Record<AccentTheme, string> = {
  cyan: "#3b82f6",
  emerald: "#10b981",
  amber: "#f59e0b",
  violet: "#6366f1",
};

const STRINGS = {
  id: {
    navOverview: "Ringkasan",
    navProcesses: "Proses & Port",
    navStorage: "Penyimpanan",
    navPackages: "Paket",
    navServices: "Layanan",
    navSecurity: "Keamanan",
    navLogs: "Log",
    navHelp: "Bantuan & Panduan",
    searchPlaceholder: "Cari halaman atau aksi...",
    overviewTitle: "Ringkasan Sistem",
    topApps: "Proses Teratas",
    storage: "Partisi Penyimpanan",
    memoryBreakdown: "Memori & Swap",
    perThreadCpu: "Beban Per-Thread CPU",
    netInterfaces: "Antarmuka Jaringan",
    settingsTitle: "Pengaturan",
    signOut: "Keluar",
  },
  en: {
    navOverview: "Overview",
    navProcesses: "Processes & Ports",
    navStorage: "Storage",
    navPackages: "Packages",
    navServices: "Services",
    navSecurity: "Security",
    navLogs: "Logs",
    navHelp: "Help & Guide",
    searchPlaceholder: "Jump to a page or run an action...",
    overviewTitle: "System Overview",
    topApps: "Top Processes",
    storage: "Storage Partitions",
    memoryBreakdown: "Memory & Swap",
    perThreadCpu: "Per-Thread CPU Load",
    netInterfaces: "Network Interfaces",
    settingsTitle: "Settings",
    signOut: "Sign out",
  },
} as const;

export function t(lang: AppLanguage, key: keyof typeof STRINGS.id): string {
  return STRINGS[lang][key];
}
