export interface GpuMetric {
  name: string;
  utilizationPercent: number | null;
  memoryUsedMb: number | null;
  memoryTotalMb: number | null;
  temperatureC: number | null;
  source: string;
}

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

export interface BatteryQuickInfo {
  percent: number;
  status: string;
  isCharging: boolean;
  estimatedMinutes: number | null;
}

export interface TempReading {
  label: string;
  celsius: number;
}

export interface SystemSnapshot {
  timestamp: number;
  hostname: string;
  osVersion: string;
  kernelVersion: string;
  uptimeSecs: number;
  username: string;
  isAdmin: boolean;
  cpuBrand: string;
  cpuUsage: number;
  cpuFrequencyMhz: number;
  cpuCores: number[];
  physicalCores: number;
  memoryTotal: number;
  memoryUsed: number;
  memoryAvailable: number;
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
  processCount: number;
  battery: BatteryQuickInfo | null;
  gpu: GpuMetric | null;
  temperatures: TempReading[];
  topProcesses: ProcessEntry[];
}

export interface ProcessEntry {
  pid: number;
  parentPid: number | null;
  name: string;
  cpuUsage: number;
  memoryBytes: number;
  diskReadBytes: number;
  diskWrittenBytes: number;
  exePath: string;
  status: string;
}

export interface CleanerCategory {
  id: string;
  name: string;
  description: string;
  paths: string[];
  sizeBytes: number;
  fileCount: number;
  requiresAdmin: boolean;
  riskLevel: string;
  group: "system" | "developer";
}

export interface CleanResult {
  freedBytes: number;
  deletedFiles: number;
  skippedFiles: number;
  details: string[];
}

export interface StorageEntry {
  name: string;
  path: string;
  sizeBytes: number;
  fileCount: number;
  isDir: boolean;
  percent: number;
}

export interface StorageAnalysis {
  rootPath: string;
  totalBytes: number;
  totalFiles: number;
  totalDirs: number;
  elapsedMs: number;
  topChildren: StorageEntry[];
  largestFiles: StorageEntry[];
}

export interface DuplicateGroup {
  hash: string;
  fileSize: number;
  wastedBytes: number;
  files: string[];
}

export interface DuplicateScanResult {
  rootPath: string;
  scannedFiles: number;
  totalWastedBytes: number;
  elapsedMs: number;
  groups: DuplicateGroup[];
}

export interface DevJunkItem {
  path: string;
  projectName: string;
  kind: string;
  sizeBytes: number;
  modifiedDaysAgo: number;
}

export interface DevJunkScanResult {
  rootPath: string;
  totalBytes: number;
  elapsedMs: number;
  items: DevJunkItem[];
}

export interface InstalledApp {
  name: string;
  publisher: string;
  version: string;
  installDate: string;
  sizeKb: number;
  uninstallString: string;
  installLocation: string;
}

export interface SecurityCheckItem {
  id: string;
  title: string;
  status: "ok" | "warning" | "critical" | "unknown";
  summary: string;
  detail: string;
}

export interface SecurityAuditReport {
  score: number;
  isAdmin: boolean;
  checkedAt: string;
  checks: SecurityCheckItem[];
}

export interface StartupItem {
  id: string;
  name: string;
  command: string;
  location: string;
  scope: string;
  canDelete: boolean;
  impact: "High" | "Medium" | "Low";
  impactReason: string;
}

export interface NetworkConnection {
  protocol: string;
  localAddress: string;
  localPort: string;
  remoteAddress: string;
  remotePort: string;
  state: string;
  pid: number;
  processName: string;
}

export interface SuspiciousProcess {
  pid: number;
  name: string;
  exePath: string;
  riskLevel: "high" | "medium";
  reasons: string[];
  signatureStatus: string;
  hasExternalConnection: boolean;
}

export interface ScheduledTaskItem {
  name: string;
  taskPath: string;
  state: string;
  execute: string;
  arguments: string;
  author: string;
}

export interface PrivacyAccessEntry {
  device: "Camera" | "Microphone";
  appName: string;
  appPath: string;
  isActiveNow: boolean;
  lastUsedAt: string;
}

export interface NetworkDiagnostics {
  wifiConnected: boolean;
  ssid: string;
  signalPercent: number | null;
  radioType: string;
  rxMbps: string;
  txMbps: string;
  gateway: string;
  dnsServers: string[];
  pingCloudflareMs: number | null;
  pingGoogleMs: number | null;
}

export interface SystemEventItem {
  time: string;
  logName: string;
  level: string;
  provider: string;
  eventId: number;
  message: string;
}

export interface VirusTotalSummary {
  found: boolean;
  malicious: number;
  suspicious: number;
  harmless: number;
  undetected: number;
  message: string;
}

export interface FileSecurityReport {
  path: string;
  fileName: string;
  sizeBytes: number;
  md5: string;
  sha1: string;
  sha256: string;
  blake3: string;
  signatureStatus: string;
  signer: string;
  virustotalUrl: string;
  vtResult: VirusTotalSummary | null;
}

export interface HardwareSpec {
  computerName: string;
  manufacturer: string;
  model: string;
  cpu: string;
  gpu: string[];
  motherboard: string;
  bios: string;
  ramSummary: string;
  osName: string;
  osBuild: string;
  ipv4Addresses: string[];
}

export interface DiskHealthInfo {
  friendlyName: string;
  mediaType: string;
  busType: string;
  healthStatus: string;
  sizeGb: number;
  temperatureC: number | null;
  wearPercent: number | null;
  powerOnHours: number | null;
  readErrors: number | null;
  writeErrors: number | null;
}

export interface PowerPlanInfo {
  guid: string;
  name: string;
  isActive: boolean;
}

export interface BatteryHealthReport {
  hasBattery: boolean;
  name: string;
  status: string;
  chargePercent: number;
  designCapacityMwh: number | null;
  fullChargeCapacityMwh: number | null;
  healthPercent: number | null;
  cycleCount: number | null;
  powerPlan: string;
  dischargeRateMw?: number | null;
  chargeRateMw?: number | null;
  voltageMv?: number | null;
  remainingCapacityMwh?: number | null;
  powerWatts?: number | null;
  drainLevel?: "eco" | "normal" | "heavy" | "charging" | "ac" | string;
}

export interface ActionResponse {
  ok: boolean;
  message: string;
  output: string | null;
}

export interface FirewallRuleItem {
  displayName: string;
  program: string;
  direction: string;
  enabled: boolean;
}

export interface LanDevice {
  ip: string;
  mac: string;
  entryType: string;
  interfaceIp: string;
}

export interface PrivacyTweakItem {
  id: string;
  title: string;
  description: string;
  isHardened: boolean;
  statusLabel: string;
}

export interface UpdateCheckResult {
  currentVersion: string;
  latestVersion: string;
  hasUpdate: boolean;
  releaseUrl: string;
  message: string;
}

export interface GithubCommunityStats {
  totalDownloads: number;
  latestReleaseDownloads: number;
  latestTag: string;
  releasesCount: number;
  stars: number;
}

export interface RamTrimResult {
  freedBytes: number;
  trimmedProcesses: number;
  beforePercent: number;
  afterPercent: number;
}

export interface AppBandwidthEntry {
  name: string;
  exePath: string;
  pids: number[];
  activeConnections: number;
  bytesPerSec: number;
  totalBytes: number;
  remoteHosts: string[];
}

export interface HistoryPoint {
  timestamp: number;
  cpuPercent: number;
  ramPercent: number;
  gpuPercent: number;
  netBytesPerSec: number;
  diskBytesPerSec: number;
}

export interface WatchdogEvent {
  id: number;
  time: string;
  severity: "warning" | "info";
  title: string;
  detail: string;
}

export type NavTab = "dashboard" | "processes" | "storage" | "security" | "tools" | "help";

export type AccentTheme = "cyan" | "emerald" | "amber" | "violet";

export type AppLanguage = "id" | "en";

export interface AppSettings {
  theme: AccentTheme;
  lightMode: boolean;
  language: AppLanguage;
  pollIntervalMs: number;
  alertsEnabled: boolean;
  watchdogEnabled: boolean;
  ramAlertThreshold: number;
  diskLowGbThreshold: number;
  cpuAlertThreshold: number;
  compactMode: boolean;
  autoCleanEnabled: boolean;
  autoCleanIntervalDays: number;
  autoCleanLowDiskGb: number;
  lastAutoCleanAt: number | null;
  lastAutoCleanFreed: number;
  trayTempIcon: boolean;
}

export interface ToastMessage {
  id: number;
  type: "success" | "error" | "info";
  text: string;
}

export interface DiagnosticFinding {
  id: string;
  severity: "critical" | "warning" | "ok";
  category: "cpu" | "thermal" | "ram" | "disk" | "startup";
  title: string;
  explanation: string;
  actionId: string | null;
  actionLabel: string | null;
  actionTarget: string | null;
}

export interface DiagnosticReport {
  healthScore: number;
  verdict: string;
  summary: string;
  cpuUsage: number;
  ramPercent: number;
  maxTempC: number | null;
  diskIoMbps: number;
  generatedAt: string;
  findings: DiagnosticFinding[];
}

export interface AutoBoosterRule {
  id: string;
  label: string;
  exeName: string;
  category: "game" | "work" | "custom";
  enabled: boolean;
}

export interface AutoBoosterConfig {
  enabled: boolean;
  autoHighPerformance: boolean;
  autoTrimRam: boolean;
  autoShowHud: boolean;
  muteAlerts: boolean;
  rules: AutoBoosterRule[];
}

export interface FileLockerProcess {
  pid: number;
  name: string;
  appName: string;
  serviceName: string;
  appType: string;
  exePath: string;
  isCritical: boolean;
  restartable: boolean;
}

export interface FileLockReport {
  targetPath: string;
  isDir: boolean;
  scannedFiles: number;
  truncated: boolean;
  elapsedMs: number;
  lockers: FileLockerProcess[];
}

export interface WingetOutdatedApp {
  name: string;
  id: string;
  installedVersion: string;
  availableVersion: string;
  source: string;
}

export interface WingetUpgradeList {
  wingetAvailable: boolean;
  wingetVersion: string;
  elapsedMs: number;
  message: string;
  apps: WingetOutdatedApp[];
}

export interface HostsEntry {
  lineNumber: number;
  ip: string;
  domains: string[];
  classification: "local" | "adblock" | "suspicious" | string;
  reason: string;
}

export interface HostsReport {
  hostsPath: string;
  totalEntries: number;
  localCount: number;
  adblockCount: number;
  suspiciousCount: number;
  isAdmin: boolean;
  entries: HostsEntry[];
}

export interface DnsPresetBenchmark {
  id: string;
  name: string;
  tagline: string;
  primary: string;
  secondary: string;
  latencyMs: number | null;
  isFastest: boolean;
}

export interface NetworkAdapterDns {
  alias: string;
  description: string;
  currentDns: string[];
  activePresetId: string;
}

export interface DnsStatusReport {
  isAdmin: boolean;
  elapsedMs: number;
  adapters: NetworkAdapterDns[];
  presets: DnsPresetBenchmark[];
}

export interface WakeLockEntry {
  category: string;
  callerType: string;
  name: string;
  path: string;
  reason: string;
}

export interface WakeLockReport {
  isAdmin: boolean;
  requiresAdmin: boolean;
  activeCount: number;
  elapsedMs: number;
  message: string;
  entries: WakeLockEntry[];
}
