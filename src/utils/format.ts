import type { AppLanguage } from "../types";

export function formatBytes(bytes: number, decimals = 1): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const k = 1024;
  const dm = decimals < 0 ? 0 : decimals;
  const sizes = ["B", "KB", "MB", "GB", "TB", "PB"];
  const i = Math.min(Math.floor(Math.log(bytes) / Math.log(k)), sizes.length - 1);
  return `${(bytes / Math.pow(k, i)).toFixed(dm)} ${sizes[i]}`;
}

export function formatSpeed(bytesPerSec: number): string {
  return `${formatBytes(bytesPerSec, 1)}/s`;
}

export function formatUptime(secs: number, lang: AppLanguage = "en"): string {
  const days = Math.floor(secs / 86400);
  const hours = Math.floor((secs % 86400) / 3600);
  const mins = Math.floor((secs % 3600) / 60);
  if (lang === "en") {
    if (days > 0) return `${days}d ${hours}h ${mins}m`;
    if (hours > 0) return `${hours}h ${mins}m`;
    return `${mins}m`;
  }
  if (days > 0) return `${days}h ${hours}j ${mins}m`;
  if (hours > 0) return `${hours}j ${mins}m`;
  return `${mins}m`;
}

/** Local date and time of a Unix timestamp (seconds), e.g. "18 Dec 2026, 14:05". */
export function formatDateTime(unixSecs: number, lang: AppLanguage = "en"): string {
  return new Date(unixSecs * 1000).toLocaleString(lang === "en" ? "en-GB" : "id-ID", {
    day: "numeric",
    month: "short",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

/** "5 minutes ago" style distance from now for a Unix timestamp (seconds). */
export function formatTimeAgo(unixSecs: number, lang: AppLanguage = "en"): string {
  const secs = Math.max(0, Math.floor(Date.now() / 1000 - unixSecs));
  const en = lang === "en";
  if (secs < 60) return en ? "just now" : "baru saja";
  const mins = Math.floor(secs / 60);
  if (mins < 60) return en ? `${mins} min ago` : `${mins} menit lalu`;
  const hours = Math.floor(mins / 60);
  if (hours < 48) return en ? `${hours} h ago` : `${hours} jam lalu`;
  const days = Math.floor(hours / 24);
  return en ? `${days} days ago` : `${days} hari lalu`;
}

/** "in 5 min" style distance to a future Unix timestamp (seconds). */
export function formatTimeUntil(unixSecs: number, lang: AppLanguage = "en"): string {
  const secs = Math.floor(unixSecs - Date.now() / 1000);
  const en = lang === "en";
  if (secs <= 0) return en ? "now" : "sekarang";
  if (secs < 60) return en ? "in under a minute" : "kurang dari semenit lagi";
  const mins = Math.floor(secs / 60);
  if (mins < 60) return en ? `in ${mins} min` : `${mins} menit lagi`;
  const hours = Math.floor(mins / 60);
  if (hours < 48) return en ? `in ${hours} h` : `${hours} jam lagi`;
  const days = Math.floor(hours / 24);
  return en ? `in ${days} days` : `${days} hari lagi`;
}

/** Local time of a log line (Unix milliseconds): "18 Dec 14:05:09". */
export function formatLogTime(unixMs: number, lang: AppLanguage = "en"): string {
  return new Date(unixMs).toLocaleString(lang === "en" ? "en-GB" : "id-ID", {
    day: "2-digit",
    month: "short",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  });
}

export function formatCount(value: number, lang: AppLanguage = "en"): string {
  return value.toLocaleString(lang === "en" ? "en-US" : "id-ID");
}

/** "1 file" / "3 files". Indonesian nouns have no plural form, so `many` is used as is. */
export function formatQuantity(
  value: number,
  lang: AppLanguage,
  one: string,
  many: string,
  indonesian: string
): string {
  const count = formatCount(value, lang);
  if (lang !== "en") return `${count} ${indonesian}`;
  return `${count} ${value === 1 ? one : many}`;
}
