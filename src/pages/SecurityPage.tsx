import React, { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  Flame,
  HelpCircle,
  Info,
  KeyRound,
  ListChecks,
  Loader2,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
} from "lucide-react";
import { api } from "../api";
import {
  BANNER_ERROR,
  BANNER_WARN,
  BUTTON_NEUTRAL,
  CARD,
  ROW_BUTTON_NEUTRAL,
  TAB_ACTIVE,
  TAB_BAR,
  TAB_BUTTON,
  TAB_IDLE,
} from "../components/ui";
import type {
  AppLanguage,
  CheckLevel,
  NavTab,
  SecurityCheck,
  SecurityOverview,
  ToastFn,
} from "../types";
import { formatTimeAgo } from "../utils/format";
import { FirewallTab } from "./security/FirewallTab";
import { SshTab } from "./security/SshTab";
import { describeCheck, type CheckLink, type SecurityTab } from "./security/checkTexts";

interface SecurityPageProps {
  language: AppLanguage;
  onToast: ToastFn;
  onNavigate: (tab: NavTab) => void;
}

const LEVEL_STYLE: Record<
  CheckLevel,
  { icon: typeof ShieldAlert; text: string; tile: string }
> = {
  critical: {
    icon: ShieldAlert,
    text: "text-rose-400",
    tile: "bg-rose-500/10 border-rose-500/30",
  },
  warn: {
    icon: AlertTriangle,
    text: "text-amber-400",
    tile: "bg-amber-500/10 border-amber-500/30",
  },
  info: { icon: Info, text: "text-blue-400", tile: "bg-blue-500/10 border-blue-500/30" },
  ok: {
    icon: CheckCircle2,
    text: "text-emerald-400",
    tile: "bg-emerald-500/10 border-emerald-500/30",
  },
  unknown: { icon: HelpCircle, text: "text-slate-500", tile: "bg-slate-800/60 border-slate-700" },
};

export const SecurityPage: React.FC<SecurityPageProps> = ({ language, onToast, onNavigate }) => {
  const en = language === "en";

  const [tab, setTab] = useState<SecurityTab>("overview");
  const [overview, setOverview] = useState<SecurityOverview | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [reloadToken, setReloadToken] = useState(0);
  const [blockAddress, setBlockAddress] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setOverview(await api.getSecurityOverview());
      setError(null);
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    load();
  }, [load]);

  const checkAgain = () => {
    setReloadToken((prev) => prev + 1);
    load();
  };

  const clearBlockAddress = useCallback(() => setBlockAddress(null), []);

  const followLink = (link: CheckLink) => {
    if (link.kind === "tab") setTab(link.tab);
    else onNavigate(link.page);
  };

  const counts = useMemo(() => {
    const result: Record<CheckLevel, number> = { critical: 0, warn: 0, info: 0, ok: 0, unknown: 0 };
    for (const check of overview?.checks ?? []) result[check.level] += 1;
    return result;
  }, [overview]);

  const levelName = (level: CheckLevel): string => {
    switch (level) {
      case "critical":
        return en ? "Critical" : "Kritis";
      case "warn":
        return en ? "Warning" : "Peringatan";
      case "info":
        return en ? "Note" : "Catatan";
      case "ok":
        return en ? "Passed" : "Lolos";
      case "unknown":
        return en ? "Not checked" : "Tidak diperiksa";
    }
  };

  const checkCard = (check: SecurityCheck) => {
    const text = describeCheck(check, en);
    const style = LEVEL_STYLE[check.level];
    const Icon = style.icon;
    const needsAction = check.level === "critical" || check.level === "warn" || check.level === "unknown";
    return (
      <li key={check.id} className={`${CARD} px-4 py-3.5`} data-check={check.id} data-level={check.level}>
        <div className="flex items-start gap-3">
          <div className={`w-8 h-8 shrink-0 rounded-lg border flex items-center justify-center ${style.tile}`}>
            <Icon className={`w-4 h-4 ${style.text}`} />
          </div>
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1">
              <h4 className="text-sm font-semibold text-slate-100">{text.title}</h4>
              <span className={`text-[10px] font-bold uppercase tracking-wider ${style.text}`}>
                {levelName(check.level)}
              </span>
            </div>
            <p className="mt-0.5 text-xs text-slate-200">{text.state}</p>
            {check.items.length > 0 && (
              <ul className="mt-1.5 flex flex-wrap gap-1.5">
                {check.items.map((item) => (
                  <li
                    key={item}
                    className="max-w-full px-2 py-0.5 rounded bg-slate-950 border border-slate-800 font-mono text-[11px] text-slate-200 break-all"
                  >
                    {item}
                  </li>
                ))}
              </ul>
            )}
            {text.why && <p className="mt-1.5 text-xs text-slate-500">{text.why}</p>}
            {needsAction && text.fix && (
              <div className="mt-2.5 rounded-lg bg-slate-950 border border-slate-800 px-3 py-2 text-xs">
                <span className="font-semibold text-slate-300">
                  {en ? "What to do: " : "Yang perlu dilakukan: "}
                </span>
                <span className="text-slate-400 break-words">{text.fix}</span>
              </div>
            )}
            {text.link && (needsAction || check.level === "info") && (
              <button
                onClick={() => followLink(text.link as CheckLink)}
                className={`${ROW_BUTTON_NEUTRAL} mt-2.5`}
              >
                {text.link.label}
                <ArrowRight className="w-3 h-3" />
              </button>
            )}
          </div>
        </div>
      </li>
    );
  };

  const section = (title: string, levels: CheckLevel[]) => {
    const checks = (overview?.checks ?? []).filter((c) => levels.includes(c.level));
    if (checks.length === 0) return null;
    // Critical findings first inside "needs attention".
    checks.sort((a, b) => levels.indexOf(a.level) - levels.indexOf(b.level));
    return (
      <section>
        <h3 className="mb-2 text-[11px] font-bold uppercase tracking-wider text-slate-400">
          {title} <span className="font-normal text-slate-600">{checks.length}</span>
        </h3>
        <ul className="space-y-2.5">{checks.map(checkCard)}</ul>
      </section>
    );
  };

  const passed = (overview?.checks ?? []).filter((c) => c.level === "ok");
  const attention = counts.critical + counts.warn;

  const tabButton = (id: SecurityTab, label: string, Icon: typeof ShieldCheck) => (
    <button
      onClick={() => setTab(id)}
      aria-pressed={tab === id}
      className={`${TAB_BUTTON} ${tab === id ? TAB_ACTIVE : TAB_IDLE}`}
    >
      <Icon className="w-3.5 h-3.5" />
      {label}
    </button>
  );

  return (
    <div className="space-y-3.5 pb-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="min-w-0">
          <h2 className="text-lg font-bold text-slate-50 tracking-tight">
            {en ? "Security" : "Keamanan"}
          </h2>
          <p className="text-xs text-slate-400 mt-0.5">
            {overview
              ? en
                ? `${overview.checks.length} checks · last run ${formatTimeAgo(overview.checkedAt, language)}`
                : `${overview.checks.length} pemeriksaan · terakhir ${formatTimeAgo(overview.checkedAt, language)}`
              : en
              ? "Checking the server..."
              : "Memeriksa server..."}
          </p>
        </div>
        <button onClick={checkAgain} disabled={loading} className={BUTTON_NEUTRAL}>
          <RefreshCw className={`w-3.5 h-3.5 ${loading ? "animate-spin" : ""}`} />
          {en ? "Check again" : "Periksa lagi"}
        </button>
      </div>

      <div className={TAB_BAR}>
        {tabButton("overview", en ? "Checks" : "Pemeriksaan", ListChecks)}
        {tabButton("ssh", en ? "SSH & sign-ins" : "SSH & login", KeyRound)}
        {tabButton("firewall", "Firewall", Flame)}
      </div>

      {tab === "overview" && (
        <>
          {error && (
            <div className={BANNER_ERROR}>
              <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5 text-rose-400" />
              <span className="break-words min-w-0">{error}</span>
            </div>
          )}
          {overview && !overview.isRoot && (
            <div className={BANNER_WARN}>
              <ShieldAlert className="w-4 h-4 shrink-0 mt-0.5 text-amber-400" />
              <span>
                {en
                  ? "The server does not run as root, so several checks cannot read what they need. They are listed under “Not checked”."
                  : "Server tidak berjalan sebagai root, sehingga beberapa pemeriksaan tidak dapat membaca yang dibutuhkan. Semuanya tercantum di “Tidak diperiksa”."}
              </span>
            </div>
          )}

          {!overview ? (
            !error && (
              <div className={`${CARD} px-4 py-10 flex items-center justify-center gap-2 text-xs text-slate-500`}>
                <Loader2 className="w-4 h-4 animate-spin" />
                {en
                  ? "Checking firewall, SSH, accounts, ports and updates..."
                  : "Memeriksa firewall, SSH, akun, port, dan pembaruan..."}
              </div>
            )
          ) : (
            <div className={`space-y-4 ${loading ? "opacity-70" : ""}`} aria-busy={loading}>
              <div className={`${CARD} px-4 py-3.5 flex flex-wrap items-center justify-between gap-4`}>
                <div className="flex items-center gap-3 min-w-0">
                  <div
                    className={`w-10 h-10 shrink-0 rounded-xl border flex items-center justify-center ${
                      counts.critical > 0
                        ? LEVEL_STYLE.critical.tile
                        : counts.warn > 0
                        ? LEVEL_STYLE.warn.tile
                        : LEVEL_STYLE.ok.tile
                    }`}
                  >
                    {counts.critical > 0 ? (
                      <ShieldAlert className="w-5 h-5 text-rose-400" />
                    ) : counts.warn > 0 ? (
                      <AlertTriangle className="w-5 h-5 text-amber-400" />
                    ) : (
                      <ShieldCheck className="w-5 h-5 text-emerald-400" />
                    )}
                  </div>
                  <div className="min-w-0">
                    <div className="text-sm font-semibold text-slate-100">
                      {attention === 0
                        ? en
                          ? "No problems found"
                          : "Tidak ada masalah ditemukan"
                        : en
                        ? `${attention} ${attention === 1 ? "thing needs" : "things need"} your attention`
                        : `${attention} hal perlu perhatian Anda`}
                    </div>
                    <p className="text-[11px] text-slate-500 mt-0.5">
                      {en
                        ? "These checks look at common mistakes. Passing them all does not prove a server is safe."
                        : "Pemeriksaan ini melihat kesalahan umum. Lolos semuanya tidak membuktikan server aman."}
                    </p>
                  </div>
                </div>
                <div className="flex flex-wrap gap-2">
                  {(["critical", "warn", "unknown", "info", "ok"] as CheckLevel[]).map((level) => (
                    <div
                      key={level}
                      className={`rounded-lg border px-3 py-1.5 text-center min-w-[72px] ${
                        counts[level] > 0 ? LEVEL_STYLE[level].tile : "bg-slate-950 border-slate-800"
                      }`}
                    >
                      <div
                        className={`text-lg font-bold font-mono leading-tight ${
                          counts[level] > 0 ? LEVEL_STYLE[level].text : "text-slate-600"
                        }`}
                      >
                        {counts[level]}
                      </div>
                      <div className="text-[10px] font-semibold uppercase tracking-wider text-slate-500">
                        {levelName(level)}
                      </div>
                    </div>
                  ))}
                </div>
              </div>

              {section(en ? "Needs attention" : "Perlu perhatian", ["critical", "warn"])}
              {section(en ? "Not checked" : "Tidak diperiksa", ["unknown"])}
              {section(en ? "Worth knowing" : "Perlu diketahui", ["info"])}

              {passed.length > 0 && (
                <section>
                  <h3 className="mb-2 text-[11px] font-bold uppercase tracking-wider text-slate-400">
                    {en ? "Passed" : "Lolos"}{" "}
                    <span className="font-normal text-slate-600">{passed.length}</span>
                  </h3>
                  <ul className={`${CARD} divide-y divide-slate-800/60`}>
                    {passed.map((check) => {
                      const text = describeCheck(check, en);
                      return (
                        <li
                          key={check.id}
                          data-check={check.id}
                          data-level={check.level}
                          className="px-4 py-2.5 flex items-start gap-3 text-xs"
                        >
                          <CheckCircle2 className="w-4 h-4 shrink-0 mt-0.5 text-emerald-400" />
                          <div className="min-w-0">
                            <span className="font-semibold text-slate-100">{text.title}</span>
                            <span className="ml-2 text-slate-400">{text.state}</span>
                          </div>
                        </li>
                      );
                    })}
                  </ul>
                </section>
              )}
            </div>
          )}
        </>
      )}

      {tab === "ssh" && (
        <SshTab
          language={language}
          reloadToken={reloadToken}
          onBlockAddress={(address) => {
            setBlockAddress(address);
            setTab("firewall");
          }}
        />
      )}

      {tab === "firewall" && (
        <FirewallTab
          key={reloadToken}
          language={language}
          onToast={onToast}
          blockAddress={blockAddress}
          onBlockAddressUsed={clearBlockAddress}
        />
      )}
    </div>
  );
};
