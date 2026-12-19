import React, { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  Flame,
  Info,
  Loader2,
  Lock,
  Plus,
  ShieldAlert,
  ShieldCheck,
  ShieldOff,
  Trash2,
} from "lucide-react";
import { api } from "../../api";
import {
  Modal,
  MODAL_CANCEL_BUTTON,
  MODAL_DANGER_BUTTON,
  MODAL_PRIMARY_BUTTON,
} from "../../components/Modal";
import { ReachBadge } from "../../components/ReachBadge";
import {
  BANNER_ERROR,
  BANNER_INFO,
  BANNER_WARN,
  BUTTON_DANGER,
  BUTTON_NEUTRAL,
  BUTTON_PRIMARY,
  CARD,
  INPUT,
  ROW_BUTTON_DANGER,
  SELECT,
  TABLE,
  TD,
  TH,
  THEAD,
} from "../../components/ui";
import type {
  AllowPort,
  AppLanguage,
  FirewallRule,
  FirewallView,
  NewFirewallRule,
  RuleAction,
  ToastFn,
} from "../../types";

interface FirewallTabProps {
  language: AppLanguage;
  onToast: ToastFn;
  /** Address to block, handed over from the sign-in table; opens the rule dialog prefilled. */
  blockAddress: string | null;
  onBlockAddressUsed: () => void;
}

type Dialog =
  | { kind: "enable" }
  | { kind: "disable" }
  | { kind: "add" }
  | { kind: "delete"; rule: FirewallRule };

interface RuleForm {
  action: RuleAction;
  port: string;
  protocol: "tcp" | "udp" | "any";
  from: string;
  comment: string;
}

const EMPTY_FORM: RuleForm = { action: "allow", port: "", protocol: "tcp", from: "", comment: "" };
/** Ticked by default when the firewall is switched on: a web server should stay reachable. */
const WEB_PORTS = [80, 443];

function portKey(port: number, protocol: string): string {
  return `${port}/${protocol.toLowerCase()}`;
}

/**
 * True when the "To" column of a rule names this TCP port: alone, in a list or inside a range.
 * Only used to label rows; the server decides what may be deleted.
 */
function ruleNamesTcpPort(to: string, port: number): boolean {
  const [spec] = to.trim().split(/\s+/);
  const [ports, protocol] = spec.split("/");
  if (protocol && protocol !== "tcp") return false;
  return ports.split(",").some((part) => {
    const [from, until] = part.split(":").map(Number);
    if (!Number.isInteger(from)) return false;
    return until === undefined ? from === port : from <= port && port <= until;
  });
}

export const FirewallTab: React.FC<FirewallTabProps> = ({
  language,
  onToast,
  blockAddress,
  onBlockAddressUsed,
}) => {
  const en = language === "en";

  const [view, setView] = useState<FirewallView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [busy, setBusy] = useState(false);
  const [form, setForm] = useState<RuleForm>(EMPTY_FORM);
  const [allowKeys, setAllowKeys] = useState<Set<string>>(new Set());

  const load = useCallback(async () => {
    try {
      setView(await api.getFirewall());
      setError(null);
    } catch (err) {
      setError(String(err));
    }
  }, []);

  useEffect(() => {
    load();
  }, [load]);

  useEffect(() => {
    if (!blockAddress) return;
    setForm({ ...EMPTY_FORM, action: "deny", protocol: "any", from: blockAddress });
    setDialog({ kind: "add" });
    onBlockAddressUsed();
  }, [blockAddress, onBlockAddressUsed]);

  /** Runs one change, shows the server's answer, and reloads the rules either way. */
  const run = async (change: () => Promise<string>) => {
    setBusy(true);
    try {
      onToast("success", await change());
      setDialog(null);
    } catch (err) {
      onToast("error", String(err));
      // The rule list in the dialog may be stale: close it so the fresh one is seen.
      setDialog((prev) => (prev?.kind === "add" ? prev : null));
    } finally {
      setBusy(false);
      load();
    }
  };

  /** Ports offered in the "switch on" dialog: everything that listens publicly, SSH first. */
  const enableChoices = useMemo(() => {
    if (!view) return [];
    const choices = new Map<
      string,
      { port: number; protocol: "tcp" | "udp"; process: string; locked: string | null }
    >();
    for (const port of view.sshPorts) {
      choices.set(portKey(port, "tcp"), { port, protocol: "tcp", process: "sshd", locked: "ssh" });
    }
    if (view.webUiPort !== null) {
      const key = portKey(view.webUiPort, "tcp");
      if (!choices.has(key)) {
        // Behind a reverse proxy the port belongs to the proxy, not to this server.
        const owner = view.listeners.find(
          (listener) =>
            listener.localPort === view.webUiPort && listener.protocol.toLowerCase() === "tcp"
        );
        choices.set(key, {
          port: view.webUiPort,
          protocol: "tcp",
          process: owner?.processName || "mydevice-server",
          locked: "webui",
        });
      }
    }
    for (const listener of view.listeners) {
      const protocol = listener.protocol.toLowerCase() === "udp" ? "udp" : "tcp";
      const key = portKey(listener.localPort, protocol);
      if (!choices.has(key)) {
        choices.set(key, {
          port: listener.localPort,
          protocol,
          process: listener.processName,
          locked: null,
        });
      }
    }
    return [...choices.values()].sort(
      (a, b) => Number(b.locked !== null) - Number(a.locked !== null) || a.port - b.port
    );
  }, [view]);

  const openEnable = () => {
    setAllowKeys(
      new Set(
        enableChoices
          .filter((c) => c.locked !== null || (c.protocol === "tcp" && WEB_PORTS.includes(c.port)))
          .map((c) => portKey(c.port, c.protocol))
      )
    );
    setDialog({ kind: "enable" });
  };

  const submitEnable = () => {
    const allow: AllowPort[] = enableChoices
      .filter((c) => allowKeys.has(portKey(c.port, c.protocol)))
      .map((c) => ({ port: c.port, protocol: c.protocol }));
    run(() => api.enableFirewall(allow));
  };

  const submitRule = () => {
    const rule: NewFirewallRule = { action: form.action };
    if (form.port.trim()) {
      rule.port = form.port.trim();
      rule.protocol = form.protocol;
    }
    if (form.from.trim()) rule.from = form.from.trim();
    if (form.comment.trim()) rule.comment = form.comment.trim();
    run(() => api.addFirewallRule(rule));
  };

  const actionName = (action: RuleAction): string => {
    switch (action) {
      case "allow":
        return en ? "Allow" : "Izinkan";
      case "deny":
        return en ? "Deny" : "Tolak";
      case "reject":
        return en ? "Reject" : "Tolak (balas)";
      case "limit":
        return en ? "Limit" : "Batasi";
    }
  };

  const actionHelp = (action: RuleAction): string => {
    switch (action) {
      case "allow":
        return en ? "Lets the connection in." : "Mengizinkan koneksi masuk.";
      case "deny":
        return en
          ? "Drops the connection without an answer. The sender just sees a timeout."
          : "Membuang koneksi tanpa jawaban. Pengirim hanya melihat timeout.";
      case "reject":
        return en
          ? "Refuses the connection and tells the sender so."
          : "Menolak koneksi dan memberi tahu pengirim.";
      case "limit":
        return en
          ? "Lets the connection in, but blocks an address that opens 6 or more connections within 30 seconds. Good for SSH."
          : "Mengizinkan koneksi, tetapi memblokir alamat yang membuka 6 koneksi atau lebih dalam 30 detik. Cocok untuk SSH.";
    }
  };

  const actionBadge = (action: RuleAction) => {
    const tone =
      action === "allow"
        ? "bg-emerald-500/10 text-emerald-400 border-emerald-500/30"
        : action === "limit"
        ? "bg-blue-500/10 text-blue-300 border-blue-500/30"
        : "bg-rose-500/15 text-rose-300 border-rose-500/30";
    return (
      <span className={`inline-flex px-1.5 py-0.5 rounded border text-[10px] font-semibold uppercase ${tone}`}>
        {action}
      </span>
    );
  };

  /** One sentence that says what the rule in the form will do. */
  const rulePreview = (): string => {
    const port = form.port.trim();
    const from = form.from.trim();
    const what = port
      ? `${form.protocol === "any" ? "" : `${form.protocol.toUpperCase()} `}port ${port}`
      : en
      ? "every port"
      : "semua port";
    const who = from || (en ? "anywhere" : "mana saja");
    return en
      ? `${actionName(form.action)} connections to ${what} from ${who}.`
      : `${actionName(form.action)} koneksi ke ${what} dari ${who}.`;
  };

  if (!view) {
    return error ? (
      <div className={BANNER_ERROR}>
        <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5 text-rose-400" />
        <span className="break-words min-w-0">{error}</span>
      </div>
    ) : (
      <div className={`${CARD} px-4 py-10 flex items-center justify-center gap-2 text-xs text-slate-500`}>
        <Loader2 className="w-4 h-4 animate-spin" />
        {en ? "Reading the firewall..." : "Membaca firewall..."}
      </div>
    );
  }

  if (!view.installed) {
    return (
      <div className={`${CARD} px-4 py-10 text-center`}>
        <ShieldOff className="w-8 h-8 mx-auto text-slate-600" />
        <p className="mt-3 text-sm font-semibold text-slate-200">
          {en ? "ufw is not installed" : "ufw tidak terpasang"}
        </p>
        <p className="mt-1 text-xs text-slate-500 max-w-md mx-auto">
          {en
            ? "This page manages ufw, the standard firewall tool of Ubuntu. Install it with the command below and reload the page. Nothing is blocked until you switch it on."
            : "Halaman ini mengelola ufw, alat firewall standar Ubuntu. Pasang dengan perintah di bawah lalu muat ulang halaman. Tidak ada yang diblokir sampai Anda mengaktifkannya."}
        </p>
        <code className="mt-3 inline-block px-2.5 py-1.5 rounded-lg bg-slate-950 border border-slate-800 font-mono text-[11px] text-slate-200">
          sudo apt install ufw
        </code>
      </div>
    );
  }

  const active = view.active === true;
  const canManage = view.canManage;
  const noRootReason = en ? "The server does not run as root" : "Server tidak berjalan sebagai root";
  const opens = (rule: FirewallRule) => rule.action === "allow" || rule.action === "limit";
  const isSshRule = (rule: FirewallRule) =>
    opens(rule) &&
    (view.sshPorts.some((port) => ruleNamesTcpPort(rule.to, port)) || rule.to.includes("OpenSSH"));
  const isWebUiRule = (rule: FirewallRule) =>
    opens(rule) && view.webUiPort !== null && ruleNamesTcpPort(rule.to, view.webUiPort);

  return (
    <div className="space-y-3.5">
      {!canManage && (
        <div className={BANNER_WARN}>
          <ShieldAlert className="w-4 h-4 shrink-0 mt-0.5 text-amber-400" />
          <span>
            {en
              ? "The server does not run as root: it can tell whether the firewall is on, but it cannot read or change the rules."
              : "Server tidak berjalan sebagai root: dapat mengetahui apakah firewall aktif, tetapi tidak dapat membaca atau mengubah aturannya."}
          </span>
        </div>
      )}

      {(error || view.error) && (
        <div className={BANNER_ERROR}>
          <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5 text-rose-400" />
          <span className="break-words min-w-0">{error || view.error}</span>
        </div>
      )}

      <div className={`${CARD} px-4 py-3.5 flex flex-wrap items-center justify-between gap-3`}>
        <div className="flex items-center gap-3 min-w-0">
          <div
            className={`w-10 h-10 shrink-0 rounded-xl flex items-center justify-center border ${
              active
                ? "bg-emerald-500/10 border-emerald-500/30 text-emerald-400"
                : "bg-amber-500/10 border-amber-500/30 text-amber-400"
            }`}
          >
            {active ? <ShieldCheck className="w-5 h-5" /> : <ShieldOff className="w-5 h-5" />}
          </div>
          <div className="min-w-0">
            <div className="text-sm font-semibold text-slate-100">
              {view.active === null
                ? en
                  ? "Firewall state unknown"
                  : "Status firewall tidak diketahui"
                : active
                ? en
                  ? "Firewall is on"
                  : "Firewall aktif"
                : en
                ? "Firewall is off"
                : "Firewall mati"}
            </div>
            <p className="text-[11px] text-slate-500 mt-0.5">
              {active && view.readable
                ? en
                  ? `Incoming: ${view.defaultIncoming} by default · outgoing: ${view.defaultOutgoing} · logging: ${view.logging}`
                  : `Masuk: ${view.defaultIncoming} secara default · keluar: ${view.defaultOutgoing} · logging: ${view.logging}`
                : active
                ? "ufw"
                : en
                ? "Every port that listens on a public address can be reached, unless your provider's firewall blocks it."
                : "Semua port yang mendengarkan di alamat publik dapat diakses, kecuali diblokir firewall penyedia Anda."}
            </p>
          </div>
        </div>
        {view.active !== null &&
          (active ? (
            <button
              onClick={() => setDialog({ kind: "disable" })}
              disabled={!canManage}
              title={canManage ? "ufw disable" : noRootReason}
              className={BUTTON_DANGER}
            >
              <ShieldOff className="w-3.5 h-3.5" />
              {en ? "Switch off" : "Matikan"}
            </button>
          ) : (
            <button
              onClick={openEnable}
              disabled={!canManage}
              title={canManage ? "ufw enable" : noRootReason}
              className={BUTTON_PRIMARY}
            >
              <ShieldCheck className="w-3.5 h-3.5" />
              {en ? "Switch on" : "Aktifkan"}
            </button>
          ))}
      </div>

      {view.readable && (
        <div className={`${CARD} overflow-hidden`}>
          <div className="px-4 py-3 border-b border-slate-800 flex flex-wrap items-center justify-between gap-3">
            <div className="min-w-0">
              <h3 className="text-sm font-semibold text-slate-100">
                {en ? "Rules" : "Aturan"}
                {active && <span className="ml-2 font-normal text-slate-500">{view.rules.length}</span>}
              </h3>
              <p className="text-[11px] text-slate-500 mt-0.5">
                {en
                  ? "Checked from top to bottom; the first rule that matches a connection decides."
                  : "Diperiksa dari atas ke bawah; aturan pertama yang cocok dengan koneksi yang menentukan."}
              </p>
            </div>
            <button
              onClick={() => {
                setForm(EMPTY_FORM);
                setDialog({ kind: "add" });
              }}
              disabled={!canManage}
              title={canManage ? undefined : noRootReason}
              className={BUTTON_NEUTRAL}
            >
              <Plus className="w-3.5 h-3.5" />
              {en ? "Add rule" : "Tambah aturan"}
            </button>
          </div>
          {!active ? (
            <div className="px-4 py-8 text-center text-xs text-slate-500">
              {en
                ? "ufw only lists its rules while it is switched on. Rules you added before are kept and apply again once it is on."
                : "ufw hanya menampilkan aturan saat aktif. Aturan yang sudah ditambahkan tetap tersimpan dan berlaku lagi setelah diaktifkan."}
            </div>
          ) : view.rules.length === 0 ? (
            <div className="px-4 py-8 text-center text-xs text-slate-500">
              {en
                ? `No rules: every incoming connection gets the default (${view.defaultIncoming}).`
                : `Tidak ada aturan: semua koneksi masuk mengikuti default (${view.defaultIncoming}).`}
            </div>
          ) : (
            <div className="overflow-x-auto">
              <table className={`${TABLE} min-w-[720px]`}>
                <thead className={THEAD}>
                  <tr>
                    <th className={`${TH} pl-4 w-10`}>#</th>
                    <th className={TH}>{en ? "To (port)" : "Ke (port)"}</th>
                    <th className={TH}>{en ? "Action" : "Aksi"}</th>
                    <th className={TH}>{en ? "From" : "Dari"}</th>
                    <th className={TH}>{en ? "Note" : "Catatan"}</th>
                    <th className={`${TH} pr-4 text-right`} />
                  </tr>
                </thead>
                <tbody className="divide-y divide-slate-800/60">
                  {view.rules.map((rule) => (
                    <tr key={`${rule.index}-${rule.signature}`} className="hover:bg-slate-800/45">
                      <td className={`${TD} pl-4 font-mono text-slate-500`}>{rule.index}</td>
                      <td className={`${TD} font-mono font-semibold text-slate-100`}>
                        {rule.to}
                        {rule.v6 && !rule.to.includes("v6") && (
                          <span className="ml-1.5 font-sans font-normal text-[10px] text-slate-500">IPv6</span>
                        )}
                        {isSshRule(rule) && (
                          <span
                            title={
                              en
                                ? "Keeps SSH reachable. The last such rule cannot be deleted."
                                : "Menjaga SSH tetap dapat diakses. Aturan terakhir seperti ini tidak dapat dihapus."
                            }
                            className="ml-2 inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-slate-800 border border-slate-700 text-[10px] font-sans font-semibold text-slate-300"
                          >
                            <Lock className="w-3 h-3" />
                            SSH
                          </span>
                        )}
                        {isWebUiRule(rule) && (
                          <span
                            title={
                              en
                                ? "Keeps this web page reachable. The last such rule cannot be deleted."
                                : "Menjaga halaman web ini tetap dapat diakses. Aturan terakhir seperti ini tidak dapat dihapus."
                            }
                            className="ml-2 inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-slate-800 border border-slate-700 text-[10px] font-sans font-semibold text-slate-300"
                          >
                            <Lock className="w-3 h-3" />
                            {en ? "this page" : "halaman ini"}
                          </span>
                        )}
                      </td>
                      <td className={TD}>
                        {actionBadge(rule.action)}
                        {rule.direction !== "in" && (
                          <span className="ml-1.5 text-[10px] uppercase text-slate-500">{rule.direction}</span>
                        )}
                      </td>
                      <td className={`${TD} font-mono text-slate-300`}>{rule.from}</td>
                      <td className={`${TD} text-slate-400 max-w-[220px] truncate`} title={rule.comment}>
                        {rule.comment || <span className="text-slate-600">—</span>}
                      </td>
                      <td className={`${TD} pr-4 text-right`}>
                        <button
                          onClick={() => setDialog({ kind: "delete", rule })}
                          disabled={!canManage}
                          title={canManage ? `ufw delete ${rule.index}` : noRootReason}
                          aria-label={en ? `Delete rule ${rule.index}` : `Hapus aturan ${rule.index}`}
                          className={ROW_BUTTON_DANGER}
                        >
                          <Trash2 className="w-3 h-3" />
                          {en ? "Delete" : "Hapus"}
                        </button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </div>
      )}

      <div className={`${CARD} overflow-hidden`}>
        <div className="px-4 py-3 border-b border-slate-800">
          <h3 className="text-sm font-semibold text-slate-100">
            {en ? "Ports that listen on a public address" : "Port yang mendengarkan di alamat publik"}
            <span className="ml-2 font-normal text-slate-500">{view.listeners.length}</span>
          </h3>
          <p className="text-[11px] text-slate-500 mt-0.5">
            {view.readable || view.active !== true
              ? en
                ? "What the rules above mean for each service that is running right now."
                : "Arti aturan di atas bagi setiap layanan yang sedang berjalan."
              : en
              ? "The rules cannot be read without root, so this shows the bind address only: a port marked Public may still be blocked."
              : "Aturan tidak dapat dibaca tanpa root, jadi ini hanya menampilkan alamat bind: port bertanda Publik mungkin masih diblokir."}
          </p>
        </div>
        {view.listeners.length === 0 ? (
          <div className="px-4 py-8 text-center text-xs text-slate-500">
            {en
              ? "Nothing listens on a public address."
              : "Tidak ada yang mendengarkan di alamat publik."}
          </div>
        ) : (
          <div className="overflow-x-auto">
            <table className={`${TABLE} min-w-[600px]`}>
              <thead className={THEAD}>
                <tr>
                  <th className={`${TH} pl-4`}>Port</th>
                  <th className={TH}>{en ? "Process" : "Proses"}</th>
                  <th className={TH}>{en ? "Bind address" : "Alamat bind"}</th>
                  <th className={`${TH} pr-4`}>{en ? "From outside" : "Dari luar"}</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-slate-800/60">
                {view.listeners.map((listener) => (
                  <tr
                    key={`${listener.protocol}-${listener.localAddress}-${listener.localPort}-${listener.pid}`}
                    className="hover:bg-slate-800/45"
                  >
                    <td className={`${TD} pl-4 font-mono font-semibold text-slate-100`}>
                      {listener.localPort}
                      <span className="ml-1 font-normal text-slate-500">/{listener.protocol.toLowerCase()}</span>
                    </td>
                    <td className={`${TD} text-slate-200`}>{listener.processName || "—"}</td>
                    <td className={`${TD} font-mono text-slate-400`}>{listener.localAddress}</td>
                    <td className={`${TD} pr-4`}>
                      <ReachBadge port={listener} language={language} />
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>

      <div className={BANNER_INFO}>
        <Info className="w-4 h-4 shrink-0 mt-0.5 text-slate-500" />
        <span>
          {en
            ? "Two things ufw does not cover: ports published by Docker (-p) go past it, and a firewall at your hosting provider (security group, cloud firewall) is not visible from inside the server."
            : "Dua hal yang tidak dicakup ufw: port yang dipublikasikan Docker (-p) melewatinya, dan firewall di penyedia hosting Anda (security group, cloud firewall) tidak terlihat dari dalam server."}
        </span>
      </div>

      {dialog?.kind === "enable" && (
        <Modal
          title={en ? "Switch the firewall on" : "Aktifkan firewall"}
          onClose={() => setDialog(null)}
          busy={busy}
          wide
          footer={
            <>
              <button disabled={busy} onClick={() => setDialog(null)} className={MODAL_CANCEL_BUTTON}>
                {en ? "Cancel" : "Batal"}
              </button>
              <button disabled={busy} onClick={submitEnable} className={MODAL_PRIMARY_BUTTON}>
                {busy ? (en ? "Switching on..." : "Mengaktifkan...") : en ? "Switch on" : "Aktifkan"}
              </button>
            </>
          }
        >
          <div className="space-y-3">
            <p className="text-slate-300">
              {en
                ? "From then on, incoming connections are blocked unless a rule allows them. Tick the ports that must stay reachable from outside; each gets an allow rule first."
                : "Setelah itu, koneksi masuk diblokir kecuali ada aturan yang mengizinkan. Centang port yang harus tetap dapat diakses dari luar; masing-masing mendapat aturan izin lebih dulu."}
            </p>
            <ul className="rounded-lg bg-slate-950 border border-slate-800 divide-y divide-slate-800/60 max-h-64 overflow-y-auto">
              {enableChoices.map((choice) => {
                const key = portKey(choice.port, choice.protocol);
                return (
                  <li key={key}>
                    <label className="flex items-center gap-3 px-3 py-2 cursor-pointer">
                      <input
                        type="checkbox"
                        checked={allowKeys.has(key)}
                        disabled={choice.locked !== null || busy}
                        onChange={(e) =>
                          setAllowKeys((prev) => {
                            const next = new Set(prev);
                            if (e.target.checked) next.add(key);
                            else next.delete(key);
                            return next;
                          })
                        }
                        className="accent-cyan-500"
                      />
                      <span className="font-mono font-semibold text-slate-100 w-24">
                        {choice.port}
                        <span className="font-normal text-slate-500">/{choice.protocol}</span>
                      </span>
                      <span className="flex-1 min-w-0 truncate text-slate-400">{choice.process || "—"}</span>
                      {choice.locked && (
                        <span className="inline-flex items-center gap-1 text-[10px] font-semibold text-slate-400">
                          <Lock className="w-3 h-3" />
                          {choice.locked === "ssh"
                            ? en
                              ? "SSH, always kept open"
                              : "SSH, selalu dibuka"
                            : en
                            ? "this web page"
                            : "halaman web ini"}
                        </span>
                      )}
                    </label>
                  </li>
                );
              })}
            </ul>
            <p className="text-slate-500">
              {en
                ? "Ports you leave unticked are closed to the outside, unless an older rule allows them. Should SSH or this page end up blocked, the server switches the firewall off again at once."
                : "Port yang tidak dicentang tertutup dari luar, kecuali ada aturan lama yang mengizinkannya. Jika SSH atau halaman ini ternyata terblokir, server langsung mematikan firewall kembali."}
            </p>
          </div>
        </Modal>
      )}

      {dialog?.kind === "disable" && (
        <Modal
          title={en ? "Switch the firewall off?" : "Matikan firewall?"}
          onClose={() => setDialog(null)}
          busy={busy}
          footer={
            <>
              <button disabled={busy} onClick={() => setDialog(null)} className={MODAL_CANCEL_BUTTON}>
                {en ? "Cancel" : "Batal"}
              </button>
              <button
                disabled={busy}
                onClick={() => run(() => api.disableFirewall())}
                className={MODAL_DANGER_BUTTON}
              >
                {en ? "Switch off" : "Matikan"}
              </button>
            </>
          }
        >
          <p className="text-slate-300">
            {en
              ? "Every port that listens on a public address becomes reachable from outside, unless your provider's firewall blocks it. The rules are kept and apply again when you switch the firewall back on."
              : "Semua port yang mendengarkan di alamat publik menjadi dapat diakses dari luar, kecuali diblokir firewall penyedia Anda. Aturan tetap tersimpan dan berlaku lagi saat firewall diaktifkan kembali."}
          </p>
        </Modal>
      )}

      {dialog?.kind === "delete" && (
        <Modal
          title={en ? `Delete rule ${dialog.rule.index}?` : `Hapus aturan ${dialog.rule.index}?`}
          onClose={() => setDialog(null)}
          busy={busy}
          footer={
            <>
              <button disabled={busy} onClick={() => setDialog(null)} className={MODAL_CANCEL_BUTTON}>
                {en ? "Cancel" : "Batal"}
              </button>
              <button
                disabled={busy}
                onClick={() => run(() => api.deleteFirewallRule(dialog.rule))}
                className={MODAL_DANGER_BUTTON}
              >
                {en ? "Delete rule" : "Hapus aturan"}
              </button>
            </>
          }
        >
          <div className="space-y-3">
            <div className="rounded-lg bg-slate-950 border border-slate-800 px-3 py-2 flex flex-wrap items-center gap-2 font-mono text-slate-100">
              {actionBadge(dialog.rule.action)}
              <span>{dialog.rule.to}</span>
              <span className="text-slate-500">{en ? "from" : "dari"}</span>
              <span>{dialog.rule.from}</span>
            </div>
            <p className="text-slate-300">
              {dialog.rule.action === "allow" || dialog.rule.action === "limit"
                ? en
                  ? "Connections this rule lets in will be blocked afterwards, unless another rule allows them. The change takes effect at once."
                  : "Koneksi yang diizinkan aturan ini akan diblokir setelahnya, kecuali ada aturan lain yang mengizinkan. Perubahan langsung berlaku."
                : en
                ? "Connections this rule blocks may get through afterwards. The change takes effect at once."
                : "Koneksi yang diblokir aturan ini mungkin lolos setelahnya. Perubahan langsung berlaku."}
            </p>
          </div>
        </Modal>
      )}

      {dialog?.kind === "add" && (
        <Modal
          title={en ? "Add a firewall rule" : "Tambah aturan firewall"}
          onClose={() => setDialog(null)}
          busy={busy}
          wide
          footer={
            <>
              <button disabled={busy} onClick={() => setDialog(null)} className={MODAL_CANCEL_BUTTON}>
                {en ? "Cancel" : "Batal"}
              </button>
              <button
                disabled={busy || (!form.port.trim() && !form.from.trim())}
                onClick={submitRule}
                className={
                  form.action === "deny" || form.action === "reject"
                    ? MODAL_DANGER_BUTTON
                    : MODAL_PRIMARY_BUTTON
                }
              >
                {en ? "Add rule" : "Tambah aturan"}
              </button>
            </>
          }
        >
          <form
            className="space-y-3"
            onSubmit={(e) => {
              e.preventDefault();
              if (!busy && (form.port.trim() || form.from.trim())) submitRule();
            }}
          >
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <label className="block">
                <span className="block mb-1 text-[11px] font-semibold text-slate-300">
                  {en ? "Action" : "Aksi"}
                </span>
                <select
                  value={form.action}
                  onChange={(e) => setForm({ ...form, action: e.target.value as RuleAction })}
                  className={`${SELECT} w-full`}
                >
                  {(["allow", "limit", "deny", "reject"] as RuleAction[]).map((action) => (
                    <option key={action} value={action}>
                      {actionName(action)} ({action})
                    </option>
                  ))}
                </select>
              </label>
              <label className="block">
                <span className="block mb-1 text-[11px] font-semibold text-slate-300">
                  {en ? "Protocol" : "Protokol"}
                </span>
                <select
                  value={form.protocol}
                  onChange={(e) => setForm({ ...form, protocol: e.target.value as RuleForm["protocol"] })}
                  className={`${SELECT} w-full`}
                >
                  <option value="tcp">TCP</option>
                  <option value="udp">UDP</option>
                  <option value="any">{en ? "TCP and UDP" : "TCP dan UDP"}</option>
                </select>
              </label>
              <label className="block">
                <span className="block mb-1 text-[11px] font-semibold text-slate-300">Port</span>
                <input
                  type="text"
                  value={form.port}
                  onChange={(e) => setForm({ ...form, port: e.target.value })}
                  placeholder={en ? "8080, or a range 3000:3010" : "8080, atau rentang 3000:3010"}
                  inputMode="numeric"
                  spellCheck={false}
                  className={`${INPUT} w-full font-mono`}
                />
              </label>
              <label className="block">
                <span className="block mb-1 text-[11px] font-semibold text-slate-300">
                  {en ? "From (optional)" : "Dari (opsional)"}
                </span>
                <input
                  type="text"
                  value={form.from}
                  onChange={(e) => setForm({ ...form, from: e.target.value })}
                  placeholder={en ? "anywhere, or 203.0.113.5, 10.0.0.0/8" : "mana saja, atau 203.0.113.5, 10.0.0.0/8"}
                  spellCheck={false}
                  className={`${INPUT} w-full font-mono`}
                />
              </label>
            </div>
            <label className="block">
              <span className="block mb-1 text-[11px] font-semibold text-slate-300">
                {en ? "Note (optional)" : "Catatan (opsional)"}
              </span>
              <input
                type="text"
                value={form.comment}
                onChange={(e) => setForm({ ...form, comment: e.target.value })}
                maxLength={60}
                placeholder={en ? "What the rule is for" : "Kegunaan aturan ini"}
                className={`${INPUT} w-full`}
              />
            </label>
            <div className="rounded-lg bg-slate-950 border border-slate-800 px-3 py-2.5">
              <div className="flex items-center gap-2 text-slate-100 font-semibold">
                <Flame className="w-3.5 h-3.5 text-slate-500" />
                {form.port.trim() || form.from.trim()
                  ? rulePreview()
                  : en
                  ? "Enter a port, a source address, or both."
                  : "Isi port, alamat asal, atau keduanya."}
              </div>
              <p className="mt-1 text-slate-500">{actionHelp(form.action)}</p>
            </div>
            {(form.action === "deny" || form.action === "reject") && (
              <p className="text-slate-500">
                {en
                  ? "A blocking rule is placed above the other rules so that it wins. Rules that would block SSH, this page or your own address are refused."
                  : "Aturan pemblokiran ditempatkan di atas aturan lain agar menang. Aturan yang akan memblokir SSH, halaman ini, atau alamat Anda sendiri akan ditolak."}
              </p>
            )}
            <button type="submit" className="hidden" aria-hidden="true" tabIndex={-1} />
          </form>
        </Modal>
      )}
    </div>
  );
};
