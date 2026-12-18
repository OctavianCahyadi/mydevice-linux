import type { NavTab, SecurityCheck } from "../../types";

export type SecurityTab = "overview" | "ssh" | "firewall";

/** Where the "fix it" button of a check leads. */
export type CheckLink =
  | { kind: "tab"; tab: SecurityTab; label: string }
  | { kind: "page"; page: NavTab; label: string };

export interface CheckText {
  title: string;
  /** What was found, in one sentence. */
  state: string;
  /** Why it matters. */
  why: string;
  /** What to do about it; only shown when the check did not pass. */
  fix?: string;
  link?: CheckLink;
}

/**
 * Title, finding, reason and advice for one check. The server only sends the id, the level
 * and the measured value; all wording lives here, in both languages.
 */
export function describeCheck(check: SecurityCheck, en: boolean): CheckText {
  const L = (english: string, indonesian: string) => (en ? english : indonesian);
  const count = Number(check.value) || 0;
  const unknown = L("This could not be read.", "Ini tidak dapat dibaca.");
  const needsRoot = L(
    "Run the server as root to see this.",
    "Jalankan server sebagai root untuk melihatnya."
  );

  switch (check.id) {
    case "firewall": {
      const states: Record<string, string> = {
        active: L(
          "ufw is on and blocks incoming connections unless a rule allows them.",
          "ufw aktif dan memblokir koneksi masuk kecuali ada aturan yang mengizinkan."
        ),
        "allow-by-default": L(
          "ufw is on, but it lets every incoming connection in unless a rule blocks it.",
          "ufw aktif, tetapi mengizinkan semua koneksi masuk kecuali ada aturan yang memblokir."
        ),
        inactive: L("ufw is installed but switched off.", "ufw terpasang tetapi dimatikan."),
        "not-installed": L("No ufw firewall is installed.", "Firewall ufw tidak terpasang."),
      };
      const fixes: Record<string, string> = {
        "allow-by-default": L(
          "Set the default for incoming traffic back to deny: sudo ufw default deny incoming",
          "Kembalikan default trafik masuk ke deny: sudo ufw default deny incoming"
        ),
        inactive: L(
          "Switch it on in the Firewall tab. SSH stays allowed. If your provider already filters traffic (security group, cloud firewall), this is a second layer.",
          "Aktifkan di tab Firewall. SSH tetap diizinkan. Jika penyedia Anda sudah menyaring trafik (security group, cloud firewall), ini menjadi lapisan kedua."
        ),
        "not-installed": L(
          "Install it with: sudo apt install ufw — then open the Firewall tab. If your provider already filters traffic (security group, cloud firewall), this is a second layer.",
          "Pasang dengan: sudo apt install ufw — lalu buka tab Firewall. Jika penyedia Anda sudah menyaring trafik (security group, cloud firewall), ini menjadi lapisan kedua."
        ),
      };
      return {
        title: "Firewall",
        state: states[check.value] ?? unknown,
        why: L(
          "A firewall keeps services you did not mean to publish, such as databases and admin panels, away from the internet.",
          "Firewall menjauhkan layanan yang tidak ingin Anda publikasikan, seperti database dan panel admin, dari internet."
        ),
        fix: fixes[check.value] ?? needsRoot,
        link: { kind: "tab", tab: "firewall", label: L("Open Firewall", "Buka Firewall") },
      };
    }

    case "ssh-root-login": {
      const states: Record<string, string> = {
        yes:
          check.level === "critical"
            ? L("root can sign in over SSH with a password.", "root dapat login lewat SSH dengan kata sandi.")
            : L(
                "root can sign in over SSH (with a key; passwords are off).",
                "root dapat login lewat SSH (dengan kunci; kata sandi dimatikan)."
              ),
        "prohibit-password": L(
          "root can sign in with an SSH key only, never with a password.",
          "root hanya dapat login dengan kunci SSH, tidak dengan kata sandi."
        ),
        "forced-commands-only": L(
          "root can only run commands fixed in its key file.",
          "root hanya dapat menjalankan perintah yang ditetapkan di berkas kuncinya."
        ),
        no: L("root cannot sign in over SSH.", "root tidak dapat login lewat SSH."),
      };
      return {
        title: L("SSH: root sign-in", "SSH: login root"),
        state: check.level === "unknown" ? unknown : states[check.value] ?? check.value,
        why: L(
          "root is the first name every attacker tries, and nothing limits it once it is in.",
          "root adalah nama pertama yang dicoba setiap penyerang, dan tidak ada batasan setelah berhasil masuk."
        ),
        fix:
          check.level === "unknown"
            ? needsRoot
            : L(
                "Make sure another account can sign in and use sudo. Then set PermitRootLogin prohibit-password (or no) in a file under /etc/ssh/sshd_config.d/, test with sudo sshd -t, and reload: sudo systemctl reload ssh",
                "Pastikan akun lain dapat login dan memakai sudo. Lalu atur PermitRootLogin prohibit-password (atau no) di berkas dalam /etc/ssh/sshd_config.d/, uji dengan sudo sshd -t, dan muat ulang: sudo systemctl reload ssh"
              ),
        link: { kind: "tab", tab: "ssh", label: L("Open SSH & sign-ins", "Buka SSH & login") },
      };
    }

    case "ssh-password-auth":
      return {
        title: L("SSH: password sign-in", "SSH: login dengan kata sandi"),
        state:
          check.level === "unknown"
            ? unknown
            : check.value === "no"
            ? L("Only SSH keys are accepted.", "Hanya kunci SSH yang diterima.")
            : L("Passwords are accepted.", "Kata sandi diterima."),
        why: L(
          "Passwords can be guessed, and bots try thousands every day. An SSH key cannot be guessed.",
          "Kata sandi dapat ditebak, dan bot mencoba ribuan setiap hari. Kunci SSH tidak dapat ditebak."
        ),
        fix:
          check.level === "unknown"
            ? needsRoot
            : L(
                "Add your public key to ~/.ssh/authorized_keys and check that key sign-in works. Then set PasswordAuthentication no in a file under /etc/ssh/sshd_config.d/, test with sudo sshd -t, and reload: sudo systemctl reload ssh",
                "Tambahkan kunci publik Anda ke ~/.ssh/authorized_keys dan pastikan login dengan kunci berhasil. Lalu atur PasswordAuthentication no di berkas dalam /etc/ssh/sshd_config.d/, uji dengan sudo sshd -t, dan muat ulang: sudo systemctl reload ssh"
              ),
        link: { kind: "tab", tab: "ssh", label: L("Open SSH & sign-ins", "Buka SSH & login") },
      };

    case "ssh-empty-passwords":
      return {
        title: L("SSH: empty passwords", "SSH: kata sandi kosong"),
        state:
          check.level === "unknown"
            ? unknown
            : check.value === "yes"
            ? L(
                "Accounts without a password may sign in over SSH.",
                "Akun tanpa kata sandi boleh login lewat SSH."
              )
            : L(
                "Accounts without a password cannot sign in over SSH.",
                "Akun tanpa kata sandi tidak dapat login lewat SSH."
              ),
        why: L(
          "An account without a password is open to anyone who knows its name.",
          "Akun tanpa kata sandi terbuka bagi siapa pun yang tahu namanya."
        ),
        fix:
          check.level === "unknown"
            ? needsRoot
            : L(
                "Set PermitEmptyPasswords no in the sshd configuration and reload ssh.",
                "Atur PermitEmptyPasswords no di konfigurasi sshd lalu muat ulang ssh."
              ),
      };

    case "failed-logins":
      return {
        title: L("Failed sign-ins (24 hours)", "Login gagal (24 jam)"),
        state:
          check.level === "unknown"
            ? L("The sign-in log could not be read.", "Log login tidak dapat dibaca.")
            : count === 0
            ? L("No failed SSH sign-in attempts.", "Tidak ada percobaan login SSH yang gagal.")
            : L(
                `${check.value} failed SSH sign-in ${count === 1 ? "attempt" : "attempts"}.`,
                `${check.value} percobaan login SSH gagal.`
              ),
        why: L(
          "A steady stream is normal for a server on the internet. It becomes a risk when passwords are accepted and nothing slows the guessing down.",
          "Aliran yang terus-menerus itu wajar bagi server di internet. Ini menjadi risiko jika kata sandi diterima dan tidak ada yang memperlambat tebakan."
        ),
        fix:
          check.level === "unknown"
            ? needsRoot
            : L(
                "Switch SSH to key-only sign-in, or install fail2ban so that addresses are banned after a few failures.",
                "Ubah SSH menjadi hanya kunci, atau pasang fail2ban agar alamat diblokir setelah beberapa kali gagal."
              ),
        link: { kind: "tab", tab: "ssh", label: L("See the sources", "Lihat sumbernya") },
      };

    case "fail2ban":
      return {
        title: "fail2ban",
        state:
          check.value === "stopped"
            ? L("Installed but not running.", "Terpasang tetapi tidak berjalan.")
            : check.value === "not-installed"
            ? L("Not installed.", "Tidak terpasang.")
            : L(
                `Running. ${count} ${count === 1 ? "address is" : "addresses are"} banned right now.`,
                `Berjalan. ${count} alamat sedang diblokir.`
              ),
        why: L(
          "fail2ban bans an address for a while after it failed to sign in several times.",
          "fail2ban memblokir alamat untuk sementara setelah beberapa kali gagal login."
        ),
        fix:
          check.value === "stopped"
            ? L(
                "Start it on the Services page (fail2ban.service) and look at its log if it fails.",
                "Jalankan di halaman Layanan (fail2ban.service) dan lihat log-nya jika gagal."
              )
            : L(
                "Install it with: sudo apt install fail2ban — the default setup already protects SSH. With key-only sign-in it is optional.",
                "Pasang dengan: sudo apt install fail2ban — pengaturan bawaannya sudah melindungi SSH. Dengan login hanya-kunci, ini opsional."
              ),
        link:
          check.value === "stopped"
            ? { kind: "page", page: "services", label: L("Open Services", "Buka Layanan") }
            : undefined,
      };

    case "public-ports":
      return {
        title: L("Ports open to the internet", "Port yang terbuka ke internet"),
        state:
          count === 0
            ? L("No port answers to other machines.", "Tidak ada port yang menjawab mesin lain.")
            : check.items.length > 0
            ? L(
                `${check.value} ${count === 1 ? "port answers" : "ports answer"} to other machines. ${
                  check.items.length === 1 ? "One of them" : `${check.items.length} of them`
                } should not be open to everyone:`,
                `${check.value} port menjawab mesin lain. ${check.items.length} di antaranya tidak seharusnya terbuka untuk semua orang:`
              )
            : L(
                `${check.value} ${count === 1 ? "port answers" : "ports answer"} to other machines. None of them is a known risky service.`,
                `${check.value} port menjawab mesin lain. Tidak ada yang termasuk layanan berisiko.`
              ),
        why: L(
          "Every open port is a way in. Databases, caches and remote desktops are found by scanners within minutes of going online.",
          "Setiap port terbuka adalah jalan masuk. Database, cache, dan remote desktop ditemukan pemindai dalam hitungan menit setelah online."
        ),
        fix: L(
          "Make the service listen on 127.0.0.1 only, or block the port in the firewall and allow just the addresses that need it.",
          "Buat layanan hanya mendengarkan di 127.0.0.1, atau blokir port di firewall dan izinkan hanya alamat yang membutuhkannya."
        ),
        link: { kind: "page", page: "processes", label: L("Open Processes & Ports", "Buka Proses & Port") },
      };

    case "security-updates":
      return {
        title: L("Security updates", "Pembaruan keamanan"),
        state:
          count === 0
            ? L("No security update is waiting.", "Tidak ada pembaruan keamanan yang menunggu.")
            : L(
                `${check.value} security ${count === 1 ? "update is" : "updates are"} waiting.`,
                `${check.value} pembaruan keamanan menunggu.`
              ),
        why: L(
          "Security updates close holes that are already public. The longer they wait, the more likely someone uses them.",
          "Pembaruan keamanan menutup celah yang sudah diketahui publik. Makin lama ditunda, makin besar kemungkinan dimanfaatkan."
        ),
        fix: L("Install them on the Packages page.", "Pasang di halaman Paket."),
        link: { kind: "page", page: "packages", label: L("Open Packages", "Buka Paket") },
      };

    case "reboot-required":
      return {
        title: L("Restart after updates", "Restart setelah pembaruan"),
        state:
          check.value === "yes"
            ? L(
                "Installed updates only take effect after a restart.",
                "Pembaruan yang terpasang baru berlaku setelah restart."
              )
            : L("No restart is pending.", "Tidak ada restart yang tertunda."),
        why: L(
          "A new kernel or system library is on disk, but the old one keeps running until the server restarts.",
          "Kernel atau pustaka sistem baru sudah ada di disk, tetapi yang lama tetap berjalan sampai server di-restart."
        ),
        fix: L(
          "Restart the server at a quiet time: sudo reboot",
          "Restart server pada waktu sepi: sudo reboot"
        ),
      };

    case "auto-updates":
      return {
        title: L("Automatic security updates", "Pembaruan keamanan otomatis"),
        state:
          check.value === "enabled"
            ? L(
                "unattended-upgrades installs security updates on its own.",
                "unattended-upgrades memasang pembaruan keamanan secara otomatis."
              )
            : check.value === "disabled"
            ? L(
                "unattended-upgrades is installed but switched off.",
                "unattended-upgrades terpasang tetapi dimatikan."
              )
            : L("unattended-upgrades is not installed.", "unattended-upgrades tidak terpasang."),
        why: L(
          "Nobody checks a server every day. Automatic updates close security holes while you are busy with other things.",
          "Tidak ada yang memeriksa server setiap hari. Pembaruan otomatis menutup celah keamanan saat Anda sibuk dengan hal lain."
        ),
        fix:
          check.value === "disabled"
            ? L(
                "Switch it on with: sudo dpkg-reconfigure -plow unattended-upgrades",
                "Aktifkan dengan: sudo dpkg-reconfigure -plow unattended-upgrades"
              )
            : L(
                "Install and switch it on: sudo apt install unattended-upgrades && sudo dpkg-reconfigure -plow unattended-upgrades",
                "Pasang dan aktifkan: sudo apt install unattended-upgrades && sudo dpkg-reconfigure -plow unattended-upgrades"
              ),
      };

    case "uid0-accounts":
      return {
        title: L("Accounts with root rights", "Akun dengan hak root"),
        state:
          count === 0
            ? L("Only root has UID 0.", "Hanya root yang memiliki UID 0.")
            : L(
                `${check.value} ${count === 1 ? "account" : "accounts"} besides root ${
                  count === 1 ? "has" : "have"
                } UID 0, which means full root rights:`,
                `${check.value} akun selain root memiliki UID 0, yang berarti hak root penuh:`
              ),
        why: L(
          "Only root should have UID 0. A second such account is a classic backdoor.",
          "Hanya root yang seharusnya memiliki UID 0. Akun kedua seperti itu adalah pintu belakang klasik."
        ),
        fix: L(
          "If you did not create it yourself, treat the server as broken into: find out how it got there before you remove it.",
          "Jika bukan Anda yang membuatnya, anggap server sudah dibobol: cari tahu asal-usulnya sebelum menghapusnya."
        ),
        link: { kind: "tab", tab: "ssh", label: L("See the accounts", "Lihat akun") },
      };

    case "empty-passwords":
      return {
        title: L("Accounts without a password", "Akun tanpa kata sandi"),
        state:
          check.level === "unknown"
            ? L("The password states could not be read.", "Status kata sandi tidak dapat dibaca.")
            : count === 0
            ? L("Every account has a password or is locked.", "Semua akun memiliki kata sandi atau terkunci.")
            : L(
                `${check.value} ${count === 1 ? "account has" : "accounts have"} an empty password:`,
                `${check.value} akun memiliki kata sandi kosong:`
              ),
        why: L(
          "Anyone who can reach a login prompt, or already runs code on the server, can become that account without knowing anything.",
          "Siapa pun yang dapat mencapai prompt login, atau sudah menjalankan kode di server, dapat menjadi akun itu tanpa mengetahui apa pun."
        ),
        fix:
          check.level === "unknown"
            ? needsRoot
            : L(
                "Lock the account with sudo passwd -l NAME, or give it a password with sudo passwd NAME.",
                "Kunci akun dengan sudo passwd -l NAMA, atau beri kata sandi dengan sudo passwd NAMA."
              ),
        link: { kind: "tab", tab: "ssh", label: L("See the accounts", "Lihat akun") },
      };

    case "suspicious-cron":
      return {
        title: L("Scheduled commands", "Perintah terjadwal"),
        state:
          check.value === "partial"
            ? L(
                "Nothing unusual in the system cron files. The crontabs of single users could not be read without root.",
                "Tidak ada yang janggal di berkas cron sistem. Crontab milik tiap user tidak dapat dibaca tanpa root."
              )
            : count === 0
            ? L("No cron job looks unusual.", "Tidak ada tugas cron yang tampak janggal.")
            : L(
                `${check.value} cron ${count === 1 ? "job looks" : "jobs look"} unusual:`,
                `${check.value} tugas cron tampak janggal:`
              ),
        why: L(
          "Malware often adds a cron job that downloads and runs its code again after a cleanup.",
          "Malware sering menambahkan tugas cron yang mengunduh dan menjalankan kodenya lagi setelah dibersihkan."
        ),
        fix: L(
          "Look at each one under Services → Scheduled tasks. A job you do not know that downloads and runs a script is a strong sign of a break-in.",
          "Periksa satu per satu di Layanan → Tugas terjadwal. Tugas tak dikenal yang mengunduh lalu menjalankan skrip adalah tanda kuat pembobolan."
        ),
        link: { kind: "page", page: "services", label: L("Open Services", "Buka Layanan") },
      };

    case "failed-units":
      return {
        title: L("Failed services", "Layanan yang gagal"),
        state:
          count === 0
            ? L("No service is in the failed state.", "Tidak ada layanan dalam status gagal.")
            : L(
                `${check.value} ${count === 1 ? "service has" : "services have"} failed:`,
                `${check.value} layanan gagal:`
              ),
        why: L(
          "A failed service may be something you rely on without noticing: backups, certificate renewal, protection tools.",
          "Layanan yang gagal mungkin sesuatu yang Anda andalkan tanpa disadari: backup, pembaruan sertifikat, alat perlindungan."
        ),
        fix: L(
          "Open its details on the Services page to read the last log lines, then start it again.",
          "Buka detailnya di halaman Layanan untuk membaca baris log terakhir, lalu jalankan lagi."
        ),
        link: { kind: "page", page: "services", label: L("Open Services", "Buka Layanan") },
      };

    case "webui-bind":
      return {
        title: L("This web page", "Halaman web ini"),
        state:
          check.value === "public"
            ? L(
                "MyDevice listens on a public address over plain HTTP.",
                "MyDevice mendengarkan di alamat publik lewat HTTP biasa."
              )
            : L(
                "MyDevice listens on localhost only; outside access goes through your reverse proxy or an SSH tunnel.",
                "MyDevice hanya mendengarkan di localhost; akses dari luar lewat reverse proxy atau tunnel SSH Anda."
              ),
        why: L(
          "Without HTTPS the password and the session cookie travel unencrypted and can be read on the way.",
          "Tanpa HTTPS, kata sandi dan cookie sesi dikirim tanpa enkripsi dan dapat dibaca di tengah jalan."
        ),
        fix: L(
          "Start the server with --bind 127.0.0.1:8787 (the default) and put Caddy or Nginx with HTTPS in front of it, or reach it through an SSH tunnel.",
          "Jalankan server dengan --bind 127.0.0.1:8787 (bawaan) dan pasang Caddy atau Nginx dengan HTTPS di depannya, atau akses lewat tunnel SSH."
        ),
      };

    default:
      return { title: check.id, state: check.value, why: "" };
  }
}
