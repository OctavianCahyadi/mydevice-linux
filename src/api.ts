import type {
  ActionMessage,
  AllowPort,
  AppLanguage,
  CleanResult,
  CleanerCategoryId,
  CleanerScan,
  DeleteFileResult,
  FirewallRule,
  FirewallView,
  HistoryPoint,
  InstalledOverview,
  JobView,
  LargeFile,
  ListeningPort,
  LogQuery,
  LogsResult,
  NewFirewallRule,
  PackageAction,
  PackagePlan,
  ProcessEntry,
  ScanView,
  ScheduledOverview,
  SecurityOverview,
  ServiceUnit,
  ServicesOverview,
  SessionUser,
  SshOverview,
  SystemSnapshot,
  UnitAction,
  UnitDetail,
  UpdatesOverview,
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

  getInstalledPackages: () => request<InstalledOverview>("GET", "/packages/installed"),
  getPackageUpdates: () => request<UpdatesOverview>("GET", "/packages/updates"),
  /** Simulates the operation on the server; nothing is changed. */
  planPackages: (action: PackageAction, packages: string[] = []) =>
    request<PackagePlan>("POST", "/packages/plan", { action, packages }),
  /**
   * Starts the operation as a background job. `confirmedRemovals` are the removals the
   * administrator saw in the plan; the server refuses when its own list has more.
   */
  runPackages: (action: PackageAction, packages: string[] = [], confirmedRemovals: string[] = []) =>
    request<JobView>("POST", "/packages/run", { action, packages, confirmedRemovals }),

  /** Most recent background job, or null when none ran since the server started. */
  getLatestJob: () => request<JobView | null>("GET", "/jobs/latest"),
  getJob: (id: string, since: number) =>
    request<JobView>("GET", `/jobs/${encodeURIComponent(id)}?since=${encodeURIComponent(since)}`),

  scanCleaner: () => request<CleanerScan>("GET", "/cleaner/scan"),
  runCleaner: (categoryIds: CleanerCategoryId[]) =>
    request<CleanResult>("POST", "/cleaner/run", { categoryIds }),

  startStorageScan: (path: string) => request<ScanView>("POST", "/storage/scan", { path }),
  getStorageScan: (id: string) =>
    request<ScanView>("GET", `/storage/scan/${encodeURIComponent(id)}`),
  cancelStorageScan: (id: string) =>
    request<ScanView>("POST", `/storage/scan/${encodeURIComponent(id)}/cancel`),
  /** Size and modification time prove to the server it is still the file from the scan. */
  deleteFile: (file: LargeFile) =>
    request<DeleteFileResult>("POST", "/storage/delete-file", {
      path: file.path,
      size: file.size,
      modified: file.modified,
    }),

  getServices: () => request<ServicesOverview>("GET", "/services"),
  getServiceDetail: (unit: string) =>
    request<UnitDetail>("GET", `/services/detail?unit=${encodeURIComponent(unit)}`),
  /** Returns the unit as it is after the action. */
  runServiceAction: (unit: string, action: UnitAction) =>
    request<ServiceUnit>("POST", "/services/action", { unit, action }),
  getScheduled: () => request<ScheduledOverview>("GET", "/scheduled"),

  getLogs: (query: LogQuery) => {
    const params = new URLSearchParams({ since: query.since });
    if (query.unit) params.set("unit", query.unit);
    if (query.priority !== undefined) params.set("priority", String(query.priority));
    if (query.search) params.set("search", query.search);
    if (query.limit) params.set("limit", String(query.limit));
    return request<LogsResult>("GET", `/logs?${params.toString()}`);
  },

  getFirewall: () => request<FirewallView>("GET", "/firewall"),
  /** `allow` ports get an allow rule before the firewall is switched on. */
  enableFirewall: (allow: AllowPort[]) =>
    request<ActionMessage>("POST", "/firewall/enable", { allow }).then((res) => res.message),
  disableFirewall: () =>
    request<ActionMessage>("POST", "/firewall/disable").then((res) => res.message),
  addFirewallRule: (rule: NewFirewallRule) =>
    request<ActionMessage>("POST", "/firewall/rules", rule).then((res) => res.message),
  /** The signature proves to the server it is still the rule the page showed. */
  deleteFirewallRule: (rule: FirewallRule) =>
    request<ActionMessage>("POST", "/firewall/rules/delete", {
      index: rule.index,
      signature: rule.signature,
    }).then((res) => res.message),

  getSecurityOverview: () => request<SecurityOverview>("GET", "/security/overview"),
  getSshOverview: () => request<SshOverview>("GET", "/security/ssh"),
};
