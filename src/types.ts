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

// Client-side state.

export type NavTab = "dashboard" | "processes" | "help";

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
