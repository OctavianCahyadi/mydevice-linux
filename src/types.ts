// Wire models returned by mydevice-server (see server/src/models.rs).

export interface DiskEntry {
  name: string;
  mountPoint: string;
  fileSystem: string;
  kind: string;
  totalSpace: number;
  availableSpace: number;
  usedSpace: number;
  usedPercent: number;
  isRemovable: boolean;
}

export interface NetInterface {
  name: string;
  /** IPv4 addresses first, then global IPv6 addresses (CIDR notation). */
  addresses: string[];
  isUp: boolean;
  /** False for bridges, tunnels and other software interfaces. */
  isPhysical: boolean;
  rxBytesPerSec: number;
  txBytesPerSec: number;
  totalRx: number;
  totalTx: number;
}

export interface GpuMetric {
  name: string;
  utilizationPercent: number | null;
  memoryUsedMb: number | null;
  memoryTotalMb: number | null;
  temperatureC: number | null;
  source: string;
}

export interface TempReading {
  label: string;
  celsius: number;
}

export interface ProcessEntry {
  pid: number;
  parentPid: number | null;
  name: string;
  /** Share of the whole machine (0–100), not of a single core. */
  cpuUsage: number;
  memoryBytes: number;
  diskReadBytes: number;
  diskWrittenBytes: number;
  exePath: string;
  command: string;
  user: string;
  status: string;
  /** Seconds since the Unix epoch; sent back on kill to detect PID reuse. */
  startTime: number;
  /** True when the server refuses to terminate this process. */
  isProtected: boolean;
}

export interface SystemSnapshot {
  timestamp: number;
  hostname: string;
  osVersion: string;
  kernelVersion: string;
  uptimeSecs: number;
  /** OS account the server process runs as (not the web login). */
  username: string;
  isRoot: boolean;
  cpuBrand: string;
  cpuUsage: number;
  cpuFrequencyMhz: number;
  cpuCores: number[];
  physicalCores: number;
  /** 1, 5 and 15 minute load averages. */
  loadAverage: [number, number, number];
  memoryTotal: number;
  memoryUsed: number;
  memoryAvailable: number;
  memoryFree: number;
  memoryPercent: number;
  swapTotal: number;
  swapUsed: number;
  disks: DiskEntry[];
  diskReadBytesPerSec: number;
  diskWriteBytesPerSec: number;
  netRxBytesPerSec: number;
  netTxBytesPerSec: number;
  netTotalRx: number;
  netTotalTx: number;
  networkInterfaces: NetInterface[];
  processCount: number;
  gpu: GpuMetric | null;
  temperatures: TempReading[];
  topProcesses: ProcessEntry[];
}

export interface HistoryPoint {
  timestamp: number;
  cpuPercent: number;
  ramPercent: number;
  loadAvg1: number;
  netBytesPerSec: number;
  diskBytesPerSec: number;
}

export interface ListeningPort {
  protocol: string;
  localAddress: string;
  localPort: number;
  /** "LISTEN" for TCP, "BOUND" for UDP. */
  state: string;
  /** 0 when the owning process is not visible to the server account. */
  pid: number;
  processName: string;
  /** True when bound to a wildcard or non-loopback address. */
  isExposed: boolean;
  /** True when the server refuses to terminate the owning process. */
  isProtected: boolean;
}

export interface SessionUser {
  username: string;
  serverVersion: string;
}

export interface ActionMessage {
  message: string;
}

// Packages (APT) — server/src/packages.rs

export type PackageAction = "refresh" | "upgradeAll" | "upgrade" | "remove" | "autoremove";

export interface InstalledPackage {
  name: string;
  version: string;
  sizeBytes: number;
  section: string;
  summary: string;
  /** Installed on request, not pulled in as a dependency. */
  isManual: boolean;
  /** True when the server refuses to remove this package. */
  isProtected: boolean;
}

export interface InstalledOverview {
  /** False on systems without APT; the other fields are empty then. */
  supported: boolean;
  /** True when the server runs as root and may change packages. */
  canManage: boolean;
  packages: InstalledPackage[];
  totalBytes: number;
}

export interface PlanChange {
  name: string;
  /** null for a new installation. */
  fromVersion: string | null;
  toVersion: string;
  isSecurity: boolean;
}

export interface PlanRemoval {
  name: string;
  version: string;
  sizeBytes: number;
  isProtected: boolean;
}

export interface UpdatesOverview {
  supported: boolean;
  canManage: boolean;
  upgrades: PlanChange[];
  securityCount: number;
  autoremovable: PlanRemoval[];
  autoremovableBytes: number;
  /** Unix seconds of the last `apt-get update`; null if never. */
  lastRefresh: number | null;
  rebootRequired: boolean;
  rebootPackages: string[];
  error: string | null;
}

/** Result of simulating a package operation; nothing was changed. */
export interface PackagePlan {
  action: PackageAction;
  command: string;
  upgrades: PlanChange[];
  installs: PlanChange[];
  removals: PlanRemoval[];
  freedBytes: number;
  /** Protected packages the operation would remove; the server refuses when not empty. */
  blocked: string[];
  error: string | null;
}

// Background jobs — server/src/jobs.rs

export type JobStatus = "running" | "succeeded" | "failed";

export interface JobView {
  id: string;
  kind: string;
  /** Command as run on the server, without its fixed non-interactive options. */
  title: string;
  status: JobStatus;
  exitCode: number | null;
  startedBy: string;
  startedAt: number;
  finishedAt: number | null;
  /** Output lines from the requested position on. */
  lines: string[];
  /** Pass as `since` on the next poll. */
  nextLine: number;
  truncated: boolean;
}

// Cleaner — server/src/cleaner.rs

export type CleanerCategoryId =
  | "apt-cache"
  | "journal"
  | "tmp"
  | "rotated-logs"
  | "crash"
  | "dev-caches";

export interface CleanerCategory {
  id: CleanerCategoryId;
  sizeBytes: number;
  itemCount: number;
  /** False when the category does not exist on this system. */
  available: boolean;
  /** False when the server account lacks the permission. */
  canClean: boolean;
  /** Safe on any server; pre-selected. */
  recommended: boolean;
  locations: string[];
}

export interface CleanerScan {
  categories: CleanerCategory[];
  isRoot: boolean;
  /** Age in days before "old file" categories pick a file up. */
  minAgeDays: number;
}

export interface CleanOutcome {
  id: string;
  freedBytes: number;
  removedItems: number;
  failedItems: number;
  error: string | null;
}

export interface CleanResult {
  freedBytes: number;
  removedItems: number;
  failedItems: number;
  categories: CleanOutcome[];
}

// Storage analyzer — server/src/storage.rs

export type StorageEntryKind = "dir" | "file" | "symlink" | "other" | "mount";

export interface StorageEntry {
  name: string;
  path: string;
  kind: StorageEntryKind;
  /** Disk space used, including everything below a directory. */
  bytes: number;
  fileCount: number;
  unreadable: boolean;
}

export interface LargeFile {
  path: string;
  /** Disk space used. */
  bytes: number;
  /** Apparent size and modification time (Unix seconds); sent back when deleting. */
  size: number;
  modified: number;
  deletable: boolean;
  /** Running process that has the file open, e.g. "postgres (PID 812)". */
  inUseBy: string | null;
}

export interface StorageAnalysis {
  path: string;
  parent: string | null;
  totalBytes: number;
  fileCount: number;
  dirCount: number;
  unreadableDirs: number;
  entries: StorageEntry[];
  otherEntries: number;
  otherBytes: number;
  largestFiles: LargeFile[];
}

export type ScanStatus = "running" | "done" | "cancelled" | "failed";

export interface ScanView {
  id: string;
  path: string;
  status: ScanStatus;
  filesScanned: number;
  bytesScanned: number;
  elapsedMs: number;
  result: StorageAnalysis | null;
  error: string | null;
}

export interface DeleteFileResult {
  message: string;
  freedBytes: number;
}

// Client-side state.

export type NavTab = "dashboard" | "processes" | "storage" | "packages" | "help";

export type AccentTheme = "cyan" | "emerald" | "amber" | "violet";

export type AppLanguage = "id" | "en";

export interface AppSettings {
  theme: AccentTheme;
  lightMode: boolean;
  language: AppLanguage;
  pollIntervalMs: number;
  alertsEnabled: boolean;
  ramAlertThreshold: number;
  cpuAlertThreshold: number;
  /** Alert when any mounted partition is fuller than this percentage. */
  diskAlertPercent: number;
  compactMode: boolean;
}

export type ToastType = "success" | "error" | "info";

export interface ToastMessage {
  id: number;
  type: ToastType;
  text: string;
}

export type ToastFn = (type: ToastType, text: string) => void;
