import React, { useCallback, useEffect, useState } from "react";
import {
  AlertTriangle,
  Ban,
  CheckCircle2,
  HelpCircle,
  KeyRound,
  Loader2,
  ShieldAlert,
  TerminalSquare,
} from "lucide-react";
import { api } from "../../api";
import {
  BANNER_ERROR,
  BANNER_WARN,
  CARD,
  ROW_BUTTON_DANGER,
  TABLE,
  TD,
  TH,
  THEAD,
} from "../../components/ui";
import type { AppLanguage, SshOverview, SystemAccount } from "../../types";
import { formatCount, formatDateTime, formatTimeAgo } from "../../utils/format";

interface SshTabProps {
  language: AppLanguage;
  /** Changes when the page's "Check again" button is used. */
  reloadToken: number;
  /** Opens the firewall rule dialog with a deny rule for the address. */
  onBlockAddress: (address: string) => void;
}

type Verdict = "good" | "bad" | "neutral";

function isLoopback(address: string): boolean {
  return address.startsWith("127.") || address === "::1";
}

export const SshTab: React.FC<SshTabProps> = ({ language, reloadToken, onBlockAddress }) => {
  const en = language === "en";

  const [data, setData] = useState<SshOverview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [openAccount, setOpenAccount] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setData(await api.getSshOverview());
      setError(null);
    } catch (err) {
      setError(String(err));
    }
  }, []);

  useEffect(() => {
    load();
  }, [load, reloadToken]);

  if (!data) {
    return error ? (
      <div className={BANNER_ERROR}>
        <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5 text-rose-400" />
        <span className="break-words min-w-0">{error}</span>
      </div>
    ) : (
      <div className={`${CARD} px-4 py-10 flex items-center justify-center gap-2 text-xs text-slate-500`}>
        <Loader2 className="w-4 h-4 animate-spin" />
        {en ? "Reading SSH settings and the sign-in log..." : "Membaca pengaturan SSH dan log login..."}
      </div>
    );
  }

  const { settings, logins, fail2ban, sessions, accounts } = data;
  const yesNo = (value: string) =>
    value === "yes" ? (en ? "yes" : "ya") : value === "no" ? (en ? "no" : "tidak") : value || "—";

  const settingRows: { label: string; value: string; verdict: Verdict; note: string }[] = [
    {
      label: "Port",
      value: settings.ports.join(", ") || "—",
      verdict: "neutral",
      note: en ? "Where the SSH server listens." : "Tempat server SSH mendengarkan.",
    },
    {
      label: en ? "root sign-in" : "Login root",
      value:
        settings.permitRootLogin === "prohibit-password"
          ? en
            ? "key only"
            : "hanya kunci"
          : yesNo(settings.permitRootLogin),
      verdict: settings.permitRootLogin === "yes" ? "bad" : "good",
      note: "PermitRootLogin",
    },
    {
      label: en ? "Password sign-in" : "Login kata sandi",
      value: yesNo(settings.passwordAuthentication),
      verdict: settings.passwordAuthentication === "no" ? "good" : "bad",
      note: "PasswordAuthentication",
    },
    {
      label: en ? "Key sign-in" : "Login kunci",
      value: yesNo(settings.pubkeyAuthentication),
      verdict: settings.pubkeyAuthentication === "yes" ? "good" : "neutral",
      note: "PubkeyAuthentication",
    },
    {
      label: en ? "Empty passwords" : "Kata sandi kosong",
      value: yesNo(settings.permitEmptyPasswords),
      verdict: settings.permitEmptyPasswords === "yes" ? "bad" : "good",
      note: "PermitEmptyPasswords",
    },
    {
      label: en ? "Keyboard-interactive" : "Keyboard-interactive",
      value: yesNo(settings.kbdInteractiveAuthentication),
      verdict: "neutral",
      note: "KbdInteractiveAuthentication",
    },
    {
      label: en ? "Tries per connection" : "Percobaan per koneksi",
      value: settings.maxAuthTries !== null ? String(settings.maxAuthTries) : "—",
      verdict: (settings.maxAuthTries ?? 6) > 6 ? "bad" : "neutral",
      note: "MaxAuthTries",
    },
    {
      label: en ? "X11 forwarding" : "Penerusan X11",
      value: yesNo(settings.x11Forwarding),
      verdict: "neutral",
      note: "X11Forwarding",
    },
  ];

  const verdictIcon = (verdict: Verdict) =>
    !settings.source || settings.partial ? (
      <HelpCircle className="w-3.5 h-3.5 text-slate-600" />
    ) : verdict === "good" ? (
      <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400" />
    ) : verdict === "bad" ? (
      <AlertTriangle className="w-3.5 h-3.5 text-amber-400" />
    ) : (
      <span className="w-3.5 h-3.5" />
    );

  const passwordBadge = (account: SystemAccount) => {
    const map: Record<SystemAccount["password"], [string, string]> = {
      set: [en ? "password set" : "ada kata sandi", "bg-slate-800 text-slate-300 border-slate-700"],
      locked: [
        en ? "password locked" : "kata sandi dikunci",
        "bg-emerald-500/10 text-emerald-400 border-emerald-500/30",
      ],
      empty: [en ? "EMPTY" : "KOSONG", "bg-rose-500/15 text-rose-300 border-rose-500/30"],
      unknown: [en ? "unknown" : "tidak diketahui", "bg-slate-800 text-slate-500 border-slate-700"],
    };
    const [label, tone] = map[account.password];
    return (
      <span
        title={
          account.password === "locked"
            ? en
              ? "Password sign-in is locked for this account; an SSH key still works."
              : "Login kata sandi dikunci untuk akun ini; kunci SSH tetap berfungsi."
            : undefined
        }
        className={`inline-flex px-1.5 py-0.5 rounded border text-[10px] font-semibold ${tone}`}
      >
        {label}
      </span>
    );
  };

  const stat = (label: string, value: string, tone: string) => (
    <div className="rounded-lg bg-slate-950 border border-slate-800 px-3 py-2.5">
      <div className="text-[10px] uppercase tracking-wider text-slate-500">{label}</div>
      <div className={`mt-0.5 text-xl font-bold font-mono ${tone}`}>{value}</div>
    </div>
  );

  return (
    <div className="space-y-3.5">
      {!data.isRoot && (
        <div className={BANNER_WARN}>
          <ShieldAlert className="w-4 h-4 shrink-0 mt-0.5 text-amber-400" />
          <span>
            {en
              ? "The server does not run as root: the sign-in log, password states and key files of other accounts cannot be read. What is shown may be incomplete."
              : "Server tidak berjalan sebagai root: log login, status kata sandi, dan berkas kunci akun lain tidak dapat dibaca. Yang ditampilkan mungkin tidak lengkap."}
          </span>
        </div>
      )}
      {error && (
        <div className={BANNER_ERROR}>
          <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5 text-rose-400" />
          <span className="break-words min-w-0">{error}</span>
        </div>
      )}

      <div className="grid grid-cols-1 lg:grid-cols-2 gap-3.5">
        <div className={`${CARD} overflow-hidden`}>
          <div className="px-4 py-3 border-b border-slate-800">
            <h3 className="text-sm font-semibold text-slate-100">
              {en ? "SSH server settings" : "Pengaturan server SSH"}
            </h3>
            <p className="text-[11px] text-slate-500 mt-0.5">
              {!settings.installed
                ? en
                  ? "No SSH server (sshd) was found on this system."
                  : "Server SSH (sshd) tidak ditemukan di sistem ini."
                : settings.source === "sshd"
                ? en
                  ? "The settings in effect, as the SSH server reports them (sshd -T)."
                  : "Pengaturan yang berlaku, seperti dilaporkan server SSH (sshd -T)."
                : settings.source === "config"
                ? settings.partial
                  ? en
                    ? "Read from /etc/ssh/sshd_config. Some included files could not be opened, so values may differ."
                    : "Dibaca dari /etc/ssh/sshd_config. Beberapa berkas include tidak dapat dibuka, jadi nilainya mungkin berbeda."
                  : en
                  ? "Read from /etc/ssh/sshd_config and the files it includes."
                  : "Dibaca dari /etc/ssh/sshd_config dan berkas yang di-include."
                : en
                ? "The SSH configuration could not be read."
                : "Konfigurasi SSH tidak dapat dibaca."}
            </p>
          </div>
          {settings.installed && settings.source && (
            <ul className="divide-y divide-slate-800/60 text-xs">
              {settingRows.map((row) => (
                <li key={row.note + row.label} className="px-4 py-2 flex items-center gap-3">
                  {verdictIcon(row.verdict)}
                  <span className="flex-1 min-w-0">
                    <span className="text-slate-200">{row.label}</span>
                    <span className="ml-2 font-mono text-[10px] text-slate-600">{row.note}</span>
                  </span>
                  <span className="font-mono font-semibold text-slate-100">{row.value}</span>
                </li>
              ))}
            </ul>
          )}
        </div>

        <div className="space-y-3.5">
          <div className={`${CARD} px-4 py-3`}>
            <h3 className="text-sm font-semibold text-slate-100 flex items-center gap-2">
              <Ban className="w-4 h-4 text-slate-500" />
              fail2ban
            </h3>
            <p className="text-xs text-slate-400 mt-1">
              {!fail2ban.installed
                ? en
                  ? "Not installed. It bans addresses that keep failing to sign in."
                  : "Tidak terpasang. Alat ini memblokir alamat yang terus gagal login."
                : !fail2ban.running
                ? en
                  ? "Installed but not running."
                  : "Terpasang tetapi tidak berjalan."
                : !fail2ban.jailActive
                ? en
                  ? "Running. The sshd jail did not answer."
                  : "Berjalan. Jail sshd tidak menjawab."
                : en
                ? `Running. ${fail2ban.currentlyBanned} banned now, ${fail2ban.totalBanned} in total.`
                : `Berjalan. ${fail2ban.currentlyBanned} diblokir sekarang, ${fail2ban.totalBanned} total.`}
            </p>
            {fail2ban.banned.length > 0 && (
              <p className="mt-1.5 font-mono text-[11px] text-slate-300 break-all">
                {fail2ban.banned.join(", ")}
              </p>
            )}
          </div>

          <div className={`${CARD} overflow-hidden`}>
            <div className="px-4 py-3 border-b border-slate-800">
              <h3 className="text-sm font-semibold text-slate-100 flex items-center gap-2">
                <TerminalSquare className="w-4 h-4 text-slate-500" />
                {en ? "Open sessions" : "Sesi terbuka"}
                <span className="font-normal text-slate-500">{sessions.length}</span>
              </h3>
            </div>
            {sessions.length === 0 ? (
              <div className="px-4 py-5 text-center text-xs text-slate-500">
                {en ? "Nobody is signed in to a shell right now." : "Tidak ada yang sedang login ke shell."}
              </div>
            ) : (
              <ul className="divide-y divide-slate-800/60 text-xs">
                {sessions.map((session) => (
                  <li key={`${session.user}-${session.terminal}`} className="px-4 py-2 flex items-center gap-3">
                    <span className="font-mono font-semibold text-slate-100">{session.user}</span>
                    <span className="font-mono text-slate-500">{session.terminal}</span>
                    <span className="flex-1 min-w-0 truncate font-mono text-slate-300">
                      {session.from || (en ? "local console" : "konsol lokal")}
                    </span>
                    <span className="text-slate-500 whitespace-nowrap">{session.since}</span>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </div>
      </div>

      <div className={`${CARD} overflow-hidden`}>
        <div className="px-4 py-3 border-b border-slate-800">
          <h3 className="text-sm font-semibold text-slate-100">
            {en
              ? `SSH sign-ins, last ${logins.windowHours} hours`
              : `Login SSH, ${logins.windowHours} jam terakhir`}
          </h3>
          <p className="text-[11px] text-slate-500 mt-0.5">
            {!logins.available
              ? en
                ? "The sign-in log could not be read."
                : "Log login tidak dapat dibaca."
              : en
              ? `Counted per connection from the ${logins.source === "journal" ? "system journal" : "auth.log file"}.${
                  logins.truncated ? " The log was too long to read in full; the real numbers are higher." : ""
                }`
              : `Dihitung per koneksi dari ${logins.source === "journal" ? "jurnal sistem" : "berkas auth.log"}.${
                  logins.truncated ? " Log terlalu panjang untuk dibaca seluruhnya; angka sebenarnya lebih tinggi." : ""
                }`}
          </p>
        </div>
        {logins.available && (
          <div className="p-4 space-y-4">
            <div className="grid grid-cols-3 gap-2.5">
              {stat(
                en ? "Failed attempts" : "Percobaan gagal",
                formatCount(logins.failedAttempts, language),
                logins.failedAttempts > 0 ? "text-amber-300" : "text-slate-100"
              )}
              {stat(
                en ? "Source addresses" : "Alamat sumber",
                formatCount(logins.failedSources, language),
                "text-slate-100"
              )}
              {stat(
                en ? "Successful" : "Berhasil",
                formatCount(logins.acceptedTotal, language),
                "text-emerald-400"
              )}
            </div>

            {logins.topSources.length > 0 && (
              <div className="grid grid-cols-1 lg:grid-cols-3 gap-3.5">
                <div className="lg:col-span-2 rounded-lg border border-slate-800 overflow-x-auto">
                  <table className={`${TABLE} min-w-[520px]`}>
                    <thead className={THEAD}>
                      <tr>
                        <th className={TH}>{en ? "Address" : "Alamat"}</th>
                        <th className={`${TH} text-right`}>{en ? "Failed" : "Gagal"}</th>
                        <th className={TH}>{en ? "Last seen" : "Terakhir"}</th>
                        <th className={TH}>{en ? "Names tried" : "Nama dicoba"}</th>
                        <th className={`${TH} text-right`} />
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-slate-800/60">
                      {logins.topSources.map((source) => (
                        <tr key={source.address} className="hover:bg-slate-800/45">
                          <td className={`${TD} font-mono font-semibold text-slate-100`}>{source.address}</td>
                          <td className={`${TD} font-mono text-right text-amber-300`}>
                            {formatCount(source.attempts, language)}
                          </td>
                          <td className={`${TD} text-slate-400 whitespace-nowrap`}>
                            {formatTimeAgo(source.lastSeen, language)}
                          </td>
                          <td className={`${TD} font-mono text-slate-400 max-w-[180px] truncate`} title={source.users.join(", ")}>
                            {source.users.join(", ") || "—"}
                          </td>
                          <td className={`${TD} text-right`}>
                            {/* Loopback is the server talking to itself: nothing to block. */}
                            {!isLoopback(source.address) && (
                            <button
                              onClick={() => onBlockAddress(source.address)}
                              title={
                                en
                                  ? "Add a firewall rule that blocks this address"
                                  : "Tambah aturan firewall yang memblokir alamat ini"
                              }
                              aria-label={en ? `Block ${source.address}` : `Blokir ${source.address}`}
                              className={ROW_BUTTON_DANGER}
                            >
                              <Ban className="w-3 h-3" />
                              {en ? "Block" : "Blokir"}
                            </button>
                            )}
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
                <div className="rounded-lg border border-slate-800 overflow-hidden">
                  <div className={`${THEAD} px-3 py-2.5 font-semibold`}>
                    {en ? "Names tried most" : "Nama paling sering dicoba"}
                  </div>
                  <ul className="divide-y divide-slate-800/60 text-xs">
                    {logins.topUsers.map((entry) => (
                      <li key={entry.user} className="px-3 py-1.5 flex items-center justify-between gap-3">
                        <span className="font-mono text-slate-200 truncate">{entry.user}</span>
                        <span className="font-mono text-slate-500">{formatCount(entry.attempts, language)}</span>
                      </li>
                    ))}
                  </ul>
                </div>
              </div>
            )}

            <div>
              <h4 className="text-[11px] font-bold uppercase tracking-wider text-slate-300">
                {en ? "Successful sign-ins" : "Login berhasil"}
              </h4>
              {logins.accepted.length === 0 ? (
                <p className="mt-1.5 text-xs text-slate-500">
                  {en ? "None in this period." : "Tidak ada dalam periode ini."}
                </p>
              ) : (
                <ul className="mt-1.5 rounded-lg border border-slate-800 divide-y divide-slate-800/60 text-xs">
                  {logins.accepted.map((login, index) => (
                    <li key={`${login.timestamp}-${index}`} className="px-3 py-1.5 flex flex-wrap items-center gap-x-3 gap-y-0.5">
                      <span className="text-slate-500 whitespace-nowrap">
                        {formatDateTime(login.timestamp, language)}
                      </span>
                      <span className="font-mono font-semibold text-slate-100">{login.user}</span>
                      <span className="font-mono text-slate-300">{login.address}</span>
                      <span
                        className={`inline-flex px-1.5 py-0.5 rounded border text-[10px] font-semibold ${
                          login.method === "publickey"
                            ? "bg-emerald-500/10 text-emerald-400 border-emerald-500/30"
                            : "bg-amber-500/15 text-amber-300 border-amber-500/30"
                        }`}
                      >
                        {login.method === "publickey" ? (en ? "key" : "kunci") : login.method}
                      </span>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          </div>
        )}
      </div>

      <div className={`${CARD} overflow-hidden`}>
        <div className="px-4 py-3 border-b border-slate-800">
          <h3 className="text-sm font-semibold text-slate-100">
            {en ? "Accounts that can sign in" : "Akun yang dapat login"}
            <span className="ml-2 font-normal text-slate-500">{accounts.length}</span>
          </h3>
          <p className="text-[11px] text-slate-500 mt-0.5">
            {en
              ? "Accounts with a real shell, and every account with root rights. Service accounts without a shell are left out."
              : "Akun dengan shell sungguhan, dan semua akun dengan hak root. Akun layanan tanpa shell tidak ditampilkan."}
          </p>
        </div>
        <div className="overflow-x-auto">
          <table className={`${TABLE} min-w-[680px]`}>
            <thead className={THEAD}>
              <tr>
                <th className={`${TH} pl-4`}>{en ? "Account" : "Akun"}</th>
                <th className={TH}>Shell</th>
                <th className={TH}>{en ? "Password" : "Kata sandi"}</th>
                <th className={TH}>sudo</th>
                <th className={`${TH} pr-4`}>{en ? "SSH keys" : "Kunci SSH"}</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-slate-800/60">
              {accounts.map((account) => (
                <React.Fragment key={account.name}>
                  <tr className="hover:bg-slate-800/45">
                    <td className={`${TD} pl-4`}>
                      <span className="font-mono font-semibold text-slate-100">{account.name}</span>
                      <span className="ml-2 font-mono text-[11px] text-slate-500">UID {account.uid}</span>
                      {account.uid === 0 && account.name !== "root" && (
                        <span className="ml-2 inline-flex px-1.5 py-0.5 rounded border bg-rose-500/15 text-rose-300 border-rose-500/30 text-[10px] font-semibold">
                          {en ? "root rights" : "hak root"}
                        </span>
                      )}
                    </td>
                    <td className={`${TD} font-mono text-slate-400`}>{account.shell}</td>
                    <td className={TD}>{passwordBadge(account)}</td>
                    <td className={`${TD} text-slate-300`}>
                      {account.sudo ? (en ? "yes" : "ya") : <span className="text-slate-600">—</span>}
                    </td>
                    <td className={`${TD} pr-4`}>
                      {account.keys.length === 0 ? (
                        <span className="text-slate-600">—</span>
                      ) : (
                        <button
                          onClick={() =>
                            setOpenAccount((prev) => (prev === account.name ? null : account.name))
                          }
                          aria-expanded={openAccount === account.name}
                          className="inline-flex items-center gap-1 text-blue-300 hover:underline cursor-pointer"
                        >
                          <KeyRound className="w-3 h-3" />
                          {account.keys.length} {en ? (account.keys.length === 1 ? "key" : "keys") : "kunci"}
                        </button>
                      )}
                    </td>
                  </tr>
                  {openAccount === account.name && (
                    <tr>
                      <td colSpan={5} className="px-4 pb-3 pt-0">
                        <ul className="rounded-lg bg-slate-950 border border-slate-800 divide-y divide-slate-800/60 text-[11px] font-mono">
                          {account.keys.map((key, index) => (
                            <li key={`${key.tail}-${index}`} className="px-3 py-1.5 flex flex-wrap items-center gap-x-3">
                              <span className="text-slate-300">{key.kind}</span>
                              <span className="text-slate-500">…{key.tail}</span>
                              <span className="text-slate-100">{key.comment || (en ? "(no comment)" : "(tanpa komentar)")}</span>
                              {key.restricted && (
                                <span className="font-sans text-[10px] font-semibold text-slate-400">
                                  {en ? "limited by options" : "dibatasi opsi"}
                                </span>
                              )}
                            </li>
                          ))}
                        </ul>
                      </td>
                    </tr>
                  )}
                </React.Fragment>
              ))}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  );
};
