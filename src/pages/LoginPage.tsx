import React, { useEffect, useRef, useState } from "react";
import { AlertCircle, Eye, EyeOff, Globe, Info, Lock, LogIn, Moon, Sun, User } from "lucide-react";
import { ApiError, api } from "../api";
import type { AppLanguage, SessionUser } from "../types";

interface LoginPageProps {
  language: AppLanguage;
  lightMode: boolean;
  notice?: "expired" | "signedOut";
  onToggleLanguage: () => void;
  onToggleLightMode: () => void;
  onSignedIn: (user: SessionUser) => void;
}

function formatWait(secs: number, en: boolean): string {
  if (secs >= 60) {
    const mins = Math.ceil(secs / 60);
    return en ? `${mins} min` : `${mins} menit`;
  }
  return en ? `${secs} s` : `${secs} detik`;
}

export const LoginPage: React.FC<LoginPageProps> = ({
  language,
  lightMode,
  notice,
  onToggleLanguage,
  onToggleLightMode,
  onSignedIn,
}) => {
  const en = language === "en";
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [lockedUntil, setLockedUntil] = useState<number | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const passwordRef = useRef<HTMLInputElement>(null);

  // Tick once a second while the server-side lockout is running, to show the countdown.
  useEffect(() => {
    if (lockedUntil === null) return;
    const timer = window.setInterval(() => {
      const current = Date.now();
      setNow(current);
      if (current >= lockedUntil) {
        setLockedUntil(null);
        setError(null);
      }
    }, 1000);
    return () => window.clearInterval(timer);
  }, [lockedUntil]);

  const lockRemainingSecs =
    lockedUntil !== null ? Math.max(0, Math.ceil((lockedUntil - now) / 1000)) : 0;
  const locked = lockRemainingSecs > 0;
  const canSubmit = !submitting && !locked && username.trim() !== "" && password !== "";

  const handleSubmit = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!canSubmit) return;
    setSubmitting(true);
    setError(null);
    try {
      const user = await api.login(username.trim(), password);
      onSignedIn(user);
    } catch (err) {
      setPassword("");
      if (err instanceof ApiError && err.status === 429 && err.retryAfterSecs) {
        setNow(Date.now());
        setLockedUntil(Date.now() + err.retryAfterSecs * 1000);
      }
      setError(String(err));
      passwordRef.current?.focus();
    } finally {
      setSubmitting(false);
    }
  };

  const noticeText =
    notice === "expired"
      ? en
        ? "Your session has ended. Please sign in again."
        : "Sesi Anda telah berakhir. Silakan masuk kembali."
      : notice === "signedOut"
      ? en
        ? "You have been signed out."
        : "Anda telah keluar."
      : null;

  const inputClass =
    "w-full pl-9 pr-3 py-2.5 rounded-lg bg-slate-950 border border-slate-800 text-sm text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-cyan-500/70";

  return (
    <div className="h-dvh w-full overflow-y-auto bg-slate-950 text-slate-100 flex flex-col">
      <div className="flex justify-end gap-1.5 p-3">
        <button
          type="button"
          onClick={onToggleLanguage}
          title="Ganti Bahasa / Switch Language (ID / EN)"
          className="flex items-center gap-1 px-2.5 py-1.5 rounded-md bg-slate-900 hover:bg-slate-800 border border-slate-800 text-[11px] font-bold text-slate-300 cursor-pointer"
        >
          <Globe className="w-3.5 h-3.5 text-slate-400" />
          {language.toUpperCase()}
        </button>
        <button
          type="button"
          onClick={onToggleLightMode}
          title={en ? "Switch light / dark mode" : "Ganti mode terang / gelap"}
          aria-label={en ? "Switch light / dark mode" : "Ganti mode terang / gelap"}
          className="flex items-center px-2.5 py-1.5 rounded-md bg-slate-900 hover:bg-slate-800 border border-slate-800 text-slate-300 cursor-pointer"
        >
          {lightMode ? <Sun className="w-3.5 h-3.5" /> : <Moon className="w-3.5 h-3.5" />}
        </button>
      </div>

      <div className="flex-1 flex items-center justify-center px-4 pb-16">
        <div className="w-full max-w-sm">
          <div className="flex flex-col items-center text-center mb-6">
            <img src="/logo.png" alt="" className="w-14 h-14 object-contain" />
            <h1 className="mt-3 text-xl font-bold tracking-tight text-slate-50">MyDevice</h1>
            <p className="mt-1 text-xs text-slate-400">
              {en
                ? "Server monitor — sign in to continue"
                : "Monitor server — masuk untuk melanjutkan"}
            </p>
          </div>

          <form
            onSubmit={handleSubmit}
            className="rounded-xl bg-slate-900 border border-slate-800 p-5 space-y-3.5 shadow-xl"
          >
            {noticeText && !error && (
              <div className="flex items-start gap-2 rounded-lg bg-slate-950 border border-slate-800 px-3 py-2 text-xs text-slate-300">
                <Info className="w-3.5 h-3.5 text-cyan-400 shrink-0 mt-0.5" />
                <span>{noticeText}</span>
              </div>
            )}

            <label className="block">
              <span className="block text-[11px] font-semibold text-slate-400 mb-1.5">
                {en ? "Username" : "Nama pengguna"}
              </span>
              <span className="relative block">
                <User className="w-4 h-4 text-slate-500 absolute left-3 top-1/2 -translate-y-1/2" />
                <input
                  type="text"
                  name="username"
                  autoComplete="username"
                  autoCapitalize="none"
                  autoCorrect="off"
                  spellCheck={false}
                  autoFocus
                  maxLength={64}
                  value={username}
                  onChange={(e) => setUsername(e.target.value)}
                  className={inputClass}
                />
              </span>
            </label>

            <label className="block">
              <span className="block text-[11px] font-semibold text-slate-400 mb-1.5">
                {en ? "Password" : "Kata sandi"}
              </span>
              <span className="relative block">
                <Lock className="w-4 h-4 text-slate-500 absolute left-3 top-1/2 -translate-y-1/2" />
                <input
                  ref={passwordRef}
                  type={showPassword ? "text" : "password"}
                  name="password"
                  autoComplete="current-password"
                  maxLength={256}
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  className={`${inputClass} pr-10`}
                />
                <button
                  type="button"
                  onClick={() => setShowPassword((prev) => !prev)}
                  aria-label={
                    showPassword
                      ? en
                        ? "Hide password"
                        : "Sembunyikan kata sandi"
                      : en
                      ? "Show password"
                      : "Tampilkan kata sandi"
                  }
                  className="absolute right-2 top-1/2 -translate-y-1/2 p-1.5 rounded text-slate-500 hover:text-slate-200 cursor-pointer"
                >
                  {showPassword ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
                </button>
              </span>
            </label>

            {error && (
              <div
                role="alert"
                className="flex items-start gap-2 rounded-lg bg-rose-500/10 border border-rose-500/30 px-3 py-2 text-xs text-rose-300"
              >
                <AlertCircle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
                <span>
                  {locked
                    ? en
                      ? `Too many login attempts. Try again in ${formatWait(lockRemainingSecs, true)}.`
                      : `Terlalu banyak percobaan masuk. Coba lagi dalam ${formatWait(lockRemainingSecs, false)}.`
                    : error}
                </span>
              </div>
            )}

            <button
              type="submit"
              disabled={!canSubmit}
              className="w-full flex items-center justify-center gap-2 py-2.5 rounded-lg bg-blue-600 hover:bg-blue-500 disabled:opacity-50 disabled:cursor-not-allowed text-sm font-semibold text-white cursor-pointer transition"
            >
              <LogIn className="w-4 h-4" />
              {submitting ? (en ? "Signing in..." : "Sedang masuk...") : en ? "Sign in" : "Masuk"}
            </button>
          </form>

          <p className="mt-4 text-center text-[11px] text-slate-500 leading-relaxed">
            {en ? "Forgot the password? Run " : "Lupa kata sandi? Jalankan "}
            <code className="px-1 py-0.5 rounded bg-slate-900 border border-slate-800 font-mono text-slate-300">
              mydevice-server set-password
            </code>
            {en ? " on the server." : " di server."}
          </p>
        </div>
      </div>
    </div>
  );
};
