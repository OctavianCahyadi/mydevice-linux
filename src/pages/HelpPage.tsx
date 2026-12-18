import React from "react";
import {
  Activity,
  BookOpen,
  Brush,
  Cpu,
  ExternalLink,
  HelpCircle,
  Keyboard,
  KeyRound,
  Map,
  Package,
  PieChart,
  Radio,
  ScrollText,
  ServerCog,
  ShieldCheck,
} from "lucide-react";
import type { AppLanguage } from "../types";

interface HelpPageProps {
  language: AppLanguage;
  serverVersion: string;
}

const UPSTREAM_URL = "https://github.com/mosyahi/mydevice";

const CARD = "rounded-xl bg-slate-900 border border-slate-800 p-4";

const Code: React.FC<{ children: React.ReactNode }> = ({ children }) => (
  <code className="px-1 py-0.5 rounded bg-slate-950 border border-slate-800 font-mono text-[11px] text-slate-200">
    {children}
  </code>
);

export const HelpPage: React.FC<HelpPageProps> = ({ language, serverVersion }) => {
  const en = language === "en";

  const modules = en
    ? [
        {
          icon: Activity,
          title: "Overview",
          desc: "Live CPU, memory, load average, network and disk I/O, storage partitions, network interfaces, and a 24-hour history that the server records every minute — also while no browser is open.",
        },
        {
          icon: Cpu,
          title: "Processes",
          desc: "Every user-space process with its owner, command line, CPU and memory. Grouped mode adds up multi-process services such as nginx, php-fpm or postgres. Stopping sends SIGTERM first and SIGKILL after 2 seconds.",
        },
        {
          icon: Radio,
          title: "Listening ports",
          desc: "All TCP and UDP sockets that accept connections, the process behind each one, and who can reach the port: loopback only, blocked or limited by the firewall, or open to the network.",
        },
        {
          icon: PieChart,
          title: "Disk usage",
          desc: "Scans a folder like du -x: sizes on disk, largest folders first, and the 50 largest files below it. Click a folder to go deeper. A file can be deleted from the list unless it is system data or a running process has it open.",
        },
        {
          icon: Brush,
          title: "Cleaner",
          desc: "Frees space from the APT cache, old journal entries, stale files in /tmp, old rotated logs, crash dumps and package-manager caches. It shows the size first and deletes only the categories you tick.",
        },
        {
          icon: Package,
          title: "Packages",
          desc: "Installed APT packages, pending updates with security updates marked, and unused dependencies. Every upgrade or removal is simulated first and shown for review; the output of apt-get is streamed while it runs.",
        },
        {
          icon: ServerCog,
          title: "Services",
          desc: "systemd services with their state and whether they start at boot. Start, stop, restart, enable or disable a service, and read its last log lines. Timers and cron jobs are listed on the second tab; cron lines that download and run code are flagged.",
        },
        {
          icon: ShieldCheck,
          title: "Security",
          desc: "Fifteen checks of common mistakes, each with the reason and the fix. The SSH tab shows the server settings, failed and successful sign-ins of the last 24 hours, and the accounts and keys that can sign in. The Firewall tab manages ufw rules.",
        },
        {
          icon: ScrollText,
          title: "Logs",
          desc: "The system journal with filters for time, level, unit and text, and a live mode. Lines are read with journalctl on each request; nothing is copied or stored by MyDevice.",
        },
      ]
    : [
        {
          icon: Activity,
          title: "Ringkasan",
          desc: "CPU, memori, rata-rata beban, jaringan dan I/O disk secara langsung, partisi penyimpanan, antarmuka jaringan, serta riwayat 24 jam yang direkam server tiap menit — juga saat tidak ada browser yang terbuka.",
        },
        {
          icon: Cpu,
          title: "Proses",
          desc: "Semua proses user-space beserta pemilik, perintah, CPU, dan memorinya. Mode grup menjumlahkan layanan multi-proses seperti nginx, php-fpm, atau postgres. Penghentian mengirim SIGTERM dulu, lalu SIGKILL setelah 2 detik.",
        },
        {
          icon: Radio,
          title: "Port aktif",
          desc: "Semua soket TCP dan UDP yang menerima koneksi, proses di baliknya, dan siapa yang dapat menjangkau port itu: hanya loopback, diblokir atau dibatasi firewall, atau terbuka ke jaringan.",
        },
        {
          icon: PieChart,
          title: "Penggunaan disk",
          desc: "Memindai folder seperti du -x: ukuran di disk, folder terbesar lebih dulu, dan 50 berkas terbesar di bawahnya. Klik folder untuk masuk lebih dalam. Berkas dapat dihapus dari daftar kecuali berupa data sistem atau sedang dibuka proses yang berjalan.",
        },
        {
          icon: Brush,
          title: "Pembersih",
          desc: "Membebaskan ruang dari cache APT, entri jurnal lama, berkas usang di /tmp, log rotasi lama, crash dump, dan cache package manager. Ukuran ditampilkan lebih dulu dan hanya kategori yang Anda centang yang dihapus.",
        },
        {
          icon: Package,
          title: "Paket",
          desc: "Paket APT terpasang, pembaruan yang tertunda dengan tanda pembaruan keamanan, dan dependensi yang tidak terpakai. Setiap pembaruan atau penghapusan disimulasikan dulu dan ditampilkan untuk ditinjau; keluaran apt-get dialirkan selama berjalan.",
        },
        {
          icon: ServerCog,
          title: "Layanan",
          desc: "Layanan systemd beserta statusnya dan apakah berjalan saat boot. Mulai, hentikan, mulai ulang, aktifkan, atau nonaktifkan layanan, dan baca baris log terakhirnya. Timer dan tugas cron ada di tab kedua; baris cron yang mengunduh lalu menjalankan kode diberi tanda.",
        },
        {
          icon: ShieldCheck,
          title: "Keamanan",
          desc: "Lima belas pemeriksaan kesalahan umum, masing-masing dengan alasan dan cara memperbaikinya. Tab SSH menampilkan pengaturan server, login gagal dan berhasil dalam 24 jam terakhir, serta akun dan kunci yang dapat login. Tab Firewall mengelola aturan ufw.",
        },
        {
          icon: ScrollText,
          title: "Log",
          desc: "Jurnal sistem dengan filter waktu, tingkat, unit, dan teks, serta mode langsung. Baris dibaca dengan journalctl pada setiap permintaan; tidak ada yang disalin atau disimpan oleh MyDevice.",
        },
      ];

  const glossary: [string, string][] = en
    ? [
        [
          "Load average",
          "Average number of tasks running or waiting for the CPU over 1, 5 and 15 minutes. A load equal to the number of CPU threads means the CPU is fully busy; above that, work is queueing.",
        ],
        [
          "Cache & buffers",
          "Linux uses spare RAM to cache files. This memory is given back the moment programs need it, so it does not count as used. “Available” is the number that matters.",
        ],
        [
          "Public vs Local port",
          "Local means loopback only. For every other port the ufw rules are checked: Blocked, Restricted (only some addresses) or Public. Two things are not visible from inside the server: ports published by Docker go past ufw, and a firewall at your hosting provider may block more.",
        ],
        [
          "Protected process",
          "The server refuses to stop PID 1, kernel threads, itself, core systemd services, D-Bus and the main SSH daemon, so a wrong click cannot lock you out of the machine.",
        ],
        [
          "Protected service",
          "Units that keep the machine reachable cannot be stopped, restarted or disabled here: SSH, D-Bus, networking, ufw, the systemd core services, login consoles and MyDevice itself. Starting and enabling them is allowed.",
        ],
        [
          "Firewall lockout guard",
          "The server refuses a rule or a deletion that would block SSH, this web page or the address you are connected from. When the firewall is switched on and SSH or this page ends up blocked, it is switched off again at once. Behind a reverse proxy on this server, \"this web page\" means the proxy's port (443).",
        ],
        [
          "Protected package",
          "The server refuses to remove packages the machine needs to boot or stay reachable: essential and required packages, apt, dpkg, systemd, sudo, the SSH server, the boot loader and the running kernel. It also refuses any removal that would drag one of them along.",
        ],
        [
          "Permanent delete",
          "A server has no recycle bin, so deleting a file or cleaning a category cannot be undone. That is why each one asks for confirmation, shows the size first, and why system locations and files in use are locked.",
        ],
        [
          "root vs user",
          "Running the server as root lets it stop any process, see the owner of every port, read every folder, clean system caches, change packages, manage services and the firewall, and read the sign-in log. As a normal user it can only act on that user's own processes and files, and several security checks stay unanswered.",
        ],
      ]
    : [
        [
          "Rata-rata beban (load average)",
          "Rata-rata jumlah tugas yang berjalan atau menunggu CPU selama 1, 5, dan 15 menit. Beban yang sama dengan jumlah thread CPU berarti CPU terpakai penuh; di atas itu, pekerjaan mengantre.",
        ],
        [
          "Cache & buffer",
          "Linux memakai RAM yang menganggur untuk cache file. Memori ini langsung dikembalikan saat program membutuhkannya, jadi tidak dihitung sebagai terpakai. Angka yang penting adalah “Tersedia”.",
        ],
        [
          "Port Publik vs Lokal",
          "Lokal berarti hanya loopback. Untuk port lain, aturan ufw diperiksa: Diblokir, Terbatas (hanya alamat tertentu), atau Publik. Dua hal tidak terlihat dari dalam server: port yang dipublikasikan Docker melewati ufw, dan firewall di penyedia hosting Anda mungkin memblokir lebih banyak.",
        ],
        [
          "Proses dilindungi",
          "Server menolak menghentikan PID 1, thread kernel, dirinya sendiri, layanan inti systemd, D-Bus, dan daemon SSH utama, sehingga salah klik tidak membuat Anda terkunci dari mesin.",
        ],
        [
          "Layanan dilindungi",
          "Unit yang menjaga mesin tetap dapat diakses tidak dapat dihentikan, dimulai ulang, atau dinonaktifkan di sini: SSH, D-Bus, jaringan, ufw, layanan inti systemd, konsol login, dan MyDevice sendiri. Memulai dan mengaktifkannya tetap diizinkan.",
        ],
        [
          "Pengaman firewall",
          "Server menolak aturan atau penghapusan yang akan memblokir SSH, halaman web ini, atau alamat tempat Anda terhubung. Jika firewall diaktifkan lalu SSH atau halaman ini ternyata terblokir, firewall langsung dimatikan kembali. Di balik reverse proxy pada server ini, \"halaman web ini\" berarti port milik proxy (443).",
        ],
        [
          "Paket dilindungi",
          "Server menolak menghapus paket yang dibutuhkan mesin untuk boot atau tetap dapat diakses: paket essential dan required, apt, dpkg, systemd, sudo, server SSH, boot loader, dan kernel yang sedang berjalan. Penghapusan yang ikut menyeret salah satunya juga ditolak.",
        ],
        [
          "Hapus permanen",
          "Server tidak memiliki tempat sampah, jadi menghapus berkas atau membersihkan kategori tidak dapat dibatalkan. Karena itu setiap aksi meminta konfirmasi, menampilkan ukurannya lebih dulu, dan lokasi sistem serta berkas yang sedang dipakai dikunci.",
        ],
        [
          "root vs user",
          "Menjalankan server sebagai root memungkinkannya menghentikan proses apa pun, melihat pemilik setiap port, membaca semua folder, membersihkan cache sistem, mengubah paket, mengelola layanan dan firewall, serta membaca log login. Sebagai user biasa, ia hanya dapat bertindak atas proses dan berkas milik user itu sendiri, dan beberapa pemeriksaan keamanan tidak terjawab.",
        ],
      ];

  const roadmap: { phase: string; text: string; done: boolean }[] = en
    ? [
        { phase: "1", text: "Web server, login, live dashboard, processes, ports, history", done: true },
        { phase: "2", text: "Storage tools, Linux cleaner, apt packages", done: true },
        { phase: "3", text: "Services, logs and security: systemd, journal, SSH, ufw, cron", done: true },
        { phase: "4", text: "Deployment: systemd unit, reverse-proxy config, install script", done: true },
      ]
    : [
        { phase: "1", text: "Server web, login, dashboard langsung, proses, port, riwayat", done: true },
        { phase: "2", text: "Alat penyimpanan, pembersih Linux, paket apt", done: true },
        { phase: "3", text: "Layanan, log, dan keamanan: systemd, journal, SSH, ufw, cron", done: true },
        { phase: "4", text: "Deployment: unit systemd, konfigurasi reverse proxy, skrip instalasi", done: true },
      ];

  return (
    <div className="space-y-3.5 pb-6">
      <div className="pb-3 border-b border-slate-800">
        <h2 className="flex items-center gap-2 text-lg font-bold text-slate-50 tracking-tight">
          <HelpCircle className="w-5 h-5 text-cyan-400" />
          {en ? "Help & Guide" : "Bantuan & Panduan"}
        </h2>
        <p className="text-xs text-slate-400 mt-0.5">
          {en
            ? "MyDevice for Linux — a self-hosted server monitor with a web UI."
            : "MyDevice untuk Linux — monitor server self-hosted dengan antarmuka web."}{" "}
          <span className="font-mono text-slate-500">mydevice-server v{serverVersion}</span>
        </p>
      </div>

      {/* Pages */}
      <div className="grid grid-cols-1 md:grid-cols-3 gap-3.5">
        {modules.map((m) => {
          const Icon = m.icon;
          return (
            <div key={m.title} className={CARD}>
              <div className="flex items-center gap-2 text-xs font-semibold text-slate-100">
                <Icon className="w-4 h-4 text-cyan-400" />
                {m.title}
              </div>
              <p className="text-xs text-slate-400 mt-2 leading-relaxed">{m.desc}</p>
            </div>
          );
        })}
      </div>

      <div className="grid grid-cols-1 lg:grid-cols-2 gap-3.5">
        {/* Glossary */}
        <div className={`${CARD} space-y-3`}>
          <div className="flex items-center gap-2 text-xs font-semibold text-slate-100">
            <BookOpen className="w-4 h-4 text-slate-400" />
            {en ? "Terms used in this app" : "Istilah di aplikasi ini"}
          </div>
          <dl className="space-y-2.5">
            {glossary.map(([term, text]) => (
              <div key={term}>
                <dt className="text-xs font-semibold text-slate-200">{term}</dt>
                <dd className="text-xs text-slate-400 leading-relaxed mt-0.5">{text}</dd>
              </div>
            ))}
          </dl>
        </div>

        <div className="space-y-3.5">
          {/* Account & security */}
          <div className={`${CARD} space-y-2.5`}>
            <div className="flex items-center gap-2 text-xs font-semibold text-slate-100">
              <KeyRound className="w-4 h-4 text-emerald-400" />
              {en ? "Account & security" : "Akun & keamanan"}
            </div>
            <ul className="space-y-2 text-xs text-slate-400 leading-relaxed list-disc pl-4">
              <li>
                {en ? "Set or change the login on the server with " : "Atur atau ganti login di server dengan "}
                <Code>sudo mydevice-server set-password</Code>
                {en
                  ? ". Open sessions are signed out within a minute."
                  : ". Sesi yang terbuka dikeluarkan dalam waktu satu menit."}
              </li>
              <li>
                {en
                  ? "A session ends after 12 hours without activity, after 7 days in any case, and when the server restarts."
                  : "Sesi berakhir setelah 12 jam tanpa aktivitas, paling lama 7 hari, dan saat server dinyalakan ulang."}
              </li>
              <li>
                {en
                  ? "After 5 failed logins from one address, that address is blocked for 15 minutes."
                  : "Setelah 5 kali gagal login dari satu alamat, alamat itu diblokir selama 15 menit."}
              </li>
              <li>
                {en
                  ? "The server listens on 127.0.0.1:8787 by default. Put it behind an HTTPS reverse proxy (Caddy or Nginx) before opening it to the internet — never expose it over plain HTTP."
                  : "Server secara bawaan mendengarkan di 127.0.0.1:8787. Letakkan di balik reverse proxy HTTPS (Caddy atau Nginx) sebelum dibuka ke internet — jangan pernah diekspos lewat HTTP biasa."}
              </li>
            </ul>
          </div>

          {/* Shortcuts */}
          <div className={`${CARD} space-y-2`}>
            <div className="flex items-center gap-2 text-xs font-semibold text-slate-100">
              <Keyboard className="w-4 h-4 text-slate-400" />
              {en ? "Keyboard shortcuts" : "Pintasan keyboard"}
            </div>
            {[
              ["Ctrl + K", en ? "Open the command palette" : "Buka command palette"],
              ["Esc", en ? "Close a dialog" : "Tutup dialog"],
            ].map(([keys, text]) => (
              <div key={keys} className="flex items-center justify-between gap-3 text-xs">
                <span className="text-slate-400">{text}</span>
                <kbd className="px-2 py-0.5 rounded bg-slate-950 border border-slate-700 font-mono text-[10px] text-slate-200 shrink-0">
                  {keys}
                </kbd>
              </div>
            ))}
          </div>

          {/* Roadmap */}
          <div className={`${CARD} space-y-2`}>
            <div className="flex items-center gap-2 text-xs font-semibold text-slate-100">
              <Map className="w-4 h-4 text-slate-400" />
              {en ? "Roadmap" : "Rencana pengembangan"}
            </div>
            {roadmap.map((item) => (
              <div key={item.phase} className="flex items-start gap-2 text-xs">
                <span
                  className={`shrink-0 mt-0.5 px-1.5 rounded text-[10px] font-bold border ${
                    item.done
                      ? "bg-emerald-500/10 text-emerald-400 border-emerald-500/30"
                      : "bg-slate-950 text-slate-500 border-slate-800"
                  }`}
                >
                  {en ? "Phase" : "Fase"} {item.phase}
                </span>
                <span className={item.done ? "text-slate-200" : "text-slate-400"}>{item.text}</span>
              </div>
            ))}
          </div>
        </div>
      </div>

      {/* Credits */}
      <div className={`${CARD} flex flex-wrap items-center justify-between gap-3`}>
        <div className="flex items-start gap-2.5 min-w-0">
          <ShieldCheck className="w-4 h-4 text-emerald-400 shrink-0 mt-0.5" />
          <p className="text-xs text-slate-400 leading-relaxed">
            {en
              ? "No telemetry: this page talks only to your own server. Based on the open-source Windows app MyDevice by Mosyahi (MIT License)."
              : "Tanpa telemetri: halaman ini hanya berkomunikasi dengan server Anda sendiri. Berbasis aplikasi Windows open-source MyDevice karya Mosyahi (Lisensi MIT)."}
          </p>
        </div>
        <a
          href={UPSTREAM_URL}
          target="_blank"
          rel="noopener noreferrer"
          className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-slate-950 hover:bg-slate-800 border border-slate-800 text-[11px] font-medium text-slate-300 cursor-pointer shrink-0"
        >
          <ExternalLink className="w-3.5 h-3.5" />
          {en ? "Original project" : "Proyek asli"}
        </a>
      </div>
    </div>
  );
};
