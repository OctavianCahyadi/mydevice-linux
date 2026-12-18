import type {
  ActionMessage,
  AppLanguage,
  HistoryPoint,
  ListeningPort,
  ProcessEntry,
  SessionUser,
  SystemSnapshot,
} from "./types";

/** Fired on `window` when the server rejects the session (expired, revoked or server restarted). */
export const UNAUTHORIZED_EVENT = "mydevice:unauthorized";

/** Must match `CSRF_HEADER_VALUE` in server/src/auth.rs. */
const CSRF_HEADER_VALUE = "mydevice-web";

let requestLanguage: AppLanguage = "en";

/** Language the server uses for its messages (sent on every request). */
export function setApiLanguage(language: AppLanguage): void {
  requestLanguage = language;
}

export class ApiError extends Error {
  /** HTTP status, or 0 when the server could not be reached. */
  readonly status: number;
  readonly retryAfterSecs?: number;

  constructor(status: number, message: string, retryAfterSecs?: number) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.retryAfterSecs = retryAfterSecs;
  }

  /** `String(error)` yields the bare message so it can go straight into a toast. */
  toString(): string {
    return this.message;
  }
}

async function request<T>(method: "GET" | "POST", path: string, body?: unknown): Promise<T> {
  const headers: Record<string, string> = {
    Accept: "application/json",
    "X-Requested-With": CSRF_HEADER_VALUE,
    "X-MyDevice-Lang": requestLanguage,
  };
  if (body !== undefined) headers["Content-Type"] = "application/json";

  let response: Response;
  try {
    response = await fetch(`/api${path}`, {
      method,
      headers,
      body: body !== undefined ? JSON.stringify(body) : undefined,
      credentials: "same-origin",
      cache: "no-store",
    });
  } catch {
    throw new ApiError(
      0,
      requestLanguage === "en"
        ? "Cannot reach the server. Check your connection."
        : "Server tidak dapat dihubungi. Periksa koneksi Anda."
    );
  }

  if (!response.ok) {
    let message = `HTTP ${response.status}`;
    let retryAfterSecs: number | undefined;
    try {
      const data = (await response.json()) as { error?: unknown; retryAfterSecs?: unknown };
      if (typeof data.error === "string" && data.error) message = data.error;
      if (typeof data.retryAfterSecs === "number") retryAfterSecs = data.retryAfterSecs;
    } catch {
      // Non-JSON error body (for example from a reverse proxy): keep the status text.
    }
    // The auth endpoints report 401 to their own callers; everywhere else it means the session is gone.
    if (response.status === 401 && !path.startsWith("/auth/")) {
      window.dispatchEvent(new Event(UNAUTHORIZED_EVENT));
    }
    throw new ApiError(response.status, message, retryAfterSecs);
  }

  if (response.status === 204) return undefined as T;
  return (await response.json()) as T;
}

export const api = {
  login: (username: string, password: string) =>
    request<SessionUser>("POST", "/auth/login", { username, password }),
  logout: () => request<void>("POST", "/auth/logout"),
  me: () => request<SessionUser>("GET", "/auth/me"),

  getSystemSnapshot: () => request<SystemSnapshot>("GET", "/system/snapshot"),
  getTelemetryHistory: (hours: number) =>
    request<HistoryPoint[]>("GET", `/system/history?hours=${encodeURIComponent(hours)}`),

  getProcesses: () => request<ProcessEntry[]>("GET", "/processes"),
  /** `startTime` lets the server refuse the request when the PID was reused by another process. */
  killProcess: (pid: number, killTree: boolean, startTime?: number) =>
    request<ActionMessage>("POST", `/processes/${pid}/kill`, { killTree, startTime }).then(
      (res) => res.message
    ),
  killAppByName: (name: string) =>
    request<ActionMessage>("POST", "/processes/kill-by-name", { name }).then((res) => res.message),

  getListeningPorts: () => request<ListeningPort[]>("GET", "/network/listening"),
};
