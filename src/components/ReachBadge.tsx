import React from "react";
import { Globe, Lock, ShieldCheck, ShieldHalf } from "lucide-react";
import type { AppLanguage, ListeningPort } from "../types";

const BADGE =
  "inline-flex items-center gap-1 px-1.5 py-0.5 rounded border text-[10px] font-semibold whitespace-nowrap";
const TONE_PUBLIC = "bg-amber-500/15 border-amber-500/30 text-amber-300";
const TONE_SAFE = "bg-emerald-500/10 border-emerald-500/30 text-emerald-400";
const TONE_PARTIAL = "bg-blue-500/10 border-blue-500/30 text-blue-300";

/** Who can reach a listening port: its bind address combined with the firewall's verdict. */
export const ReachBadge: React.FC<{ port: ListeningPort; language: AppLanguage }> = ({
  port,
  language,
}) => {
  const en = language === "en";
  if (!port.isExposed) {
    return (
      <span
        title={
          en
            ? "Loopback only: reachable just from this server."
            : "Hanya loopback: hanya dapat diakses dari server ini."
        }
        className={`${BADGE} ${TONE_SAFE}`}
      >
        <Lock className="w-3 h-3" />
        {en ? "Local" : "Lokal"}
      </span>
    );
  }
  switch (port.firewall) {
    case "blocked":
      return (
        <span
          title={
            en
              ? "Bound to a public address, but the firewall blocks it from outside."
              : "Terikat ke alamat publik, tetapi firewall memblokirnya dari luar."
          }
          className={`${BADGE} ${TONE_SAFE}`}
        >
          <ShieldCheck className="w-3 h-3" />
          {en ? "Blocked" : "Diblokir"}
        </span>
      );
    case "restricted":
      return (
        <span
          title={
            en
              ? "The firewall lets only some source addresses in."
              : "Firewall hanya mengizinkan sebagian alamat asal."
          }
          className={`${BADGE} ${TONE_PARTIAL}`}
        >
          <ShieldHalf className="w-3 h-3" />
          {en ? "Restricted" : "Terbatas"}
        </span>
      );
    default: {
      const reason: Record<string, string> = {
        open: en
          ? "Bound to a public address and allowed by the firewall."
          : "Terikat ke alamat publik dan diizinkan firewall.",
        limited: en
          ? "Allowed by the firewall with a connection rate limit."
          : "Diizinkan firewall dengan batas laju koneksi.",
        inactive: en
          ? "Bound to a public address, and the firewall is switched off."
          : "Terikat ke alamat publik, dan firewall dimatikan.",
        bypass: en
          ? "Published by Docker. Docker adds its own rules, so ufw does not filter this port."
          : "Dipublikasikan Docker. Docker menambah aturannya sendiri, jadi ufw tidak menyaring port ini.",
      };
      return (
        <span
          title={
            (port.firewall && reason[port.firewall]) ||
            (en
              ? "Bound to a public or wildcard address. The firewall state is not known, so it may still be blocked."
              : "Terikat ke alamat publik atau wildcard. Status firewall tidak diketahui, jadi mungkin masih diblokir.")
          }
          className={`${BADGE} ${TONE_PUBLIC}`}
        >
          <Globe className="w-3 h-3" />
          {en ? "Public" : "Publik"}
          {port.firewall === "limited" && (
            <span className="font-normal">· {en ? "rate limit" : "dibatasi"}</span>
          )}
          {port.firewall === "bypass" && <span className="font-normal">· Docker</span>}
          {port.firewall === "inactive" && (
            <span className="font-normal">· {en ? "firewall off" : "firewall mati"}</span>
          )}
        </span>
      );
    }
  }
};
