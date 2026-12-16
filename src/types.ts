export type AppLang = 'tr' | 'en';
export type AppTheme = 'light' | 'dark';
export type NavPage = 'explorer' | 'archives' | 'search' | 'xray' | 'cleaner' | 'system' | 'settings';

export interface StartupTarget {
  kind: 'dir' | 'archive';
  path: string;
}

export interface ArchiveInspectEntry {
  name: string;
  size: number;
  compressedSize: number;
  isDir: boolean;
  encrypted: boolean;
  modified: string | null;
}

export interface ArchiveInspectResult {
  path: string;
  format: string;
  encrypted: boolean;
  needsPassword: boolean;
  isSplit: boolean;
  splitPartCount: number;
  totalFiles: number;
  totalDirs: number;
  totalUncompressedBytes: number;
  totalCompressedBytes: number;
  archiveFileSize: number;
  compressionRatioPct: number;
  entries: ArchiveInspectEntry[];
  truncated: boolean;
}

export interface ArchiveCreateParams {
  sources: string[];
  destPath: string;
  format: 'zip' | '7z' | 'tar.gz';
  level: number;
  password: string | null;
  splitSizeMb: number | null;
}

export interface ArchiveCreateResult {
  outputPaths: string[];
  totalInputBytes: number;
  totalOutputBytes: number;
  savingsPct: number;
  fileCount: number;
  elapsedMs: number;
}

export interface ArchiveExtractParams {
  archivePath: string;
  destDir: string | null;
  selectedEntries: string[] | null;
  password: string | null;
}

export interface ArchiveExtractResult {
  destDir: string;
  extractedFiles: number;
  elapsedMs: number;
}

export interface ArchiveTestResult {
  ok: boolean;
  checkedFiles: number;
  failedEntries: string[];
  elapsedMs: number;
}

export interface DriveInfo {
  mountPoint: string;
  name: string;
  fileSystem: string;
  kind: string;
  totalBytes: number;
  availableBytes: number;
  usedBytes: number;
}

export interface QuickAccessItem {
  id: string;
  label: string;
  path: string;
}

export interface SystemInfo {
  osName: string;
  osVersion: string;
  hostName: string;
  cpuBrand: string;
  cpuCores: number;
  totalMemoryBytes: number;
  usedMemoryBytes: number;
  appVersion: string;
  arch: string;
  toolchainTarget: string;
}

export interface FileEntry {
  name: string;
  path: string;
  isDir: boolean;
  size: number;
  modifiedMs: number;
  ext: string;
  kind: string;
  cloudOnly: boolean;
  hidden: boolean;
  readonly: boolean;
  protected?: boolean;
}

export interface DirectoryListing {
  path: string;
  parent: string | null;
  entries: FileEntry[];
  totalFiles: number;
  totalDirs: number;
  totalSize: number;
  cloudCount: number;
}

export interface BatchRenameRule {
  find: string;
  replace: string;
  useRegex: boolean;
  caseSensitive: boolean;
  prefix: string;
  suffix: string;
  addCounter: boolean;
  counterStart: number;
  counterPad: number;
  counterPosition: 'prefix' | 'suffix';
  caseMode: 'keep' | 'lower' | 'upper' | 'title';
}

export interface RenamePreviewItem {
  originalPath: string;
  originalName: string;
  newName: string;
  newPath: string;
  changed: boolean;
  conflict: string | null;
}

export interface BatchOpResult {
  okCount: number;
  errors: string[];
}

export interface DocumentStudioInfo {
  installed: boolean;
  exePath: string;
  editionLabel: string;
}

export interface ArchiveEntryItem {
  name: string;
  size: number;
  compressedSize: number;
  isDir: boolean;
}

export interface QuickLookPreview {
  path: string;
  name: string;
  ext: string;
  size: number;
  modifiedMs: number;
  previewKind: 'image' | 'pdf' | 'excel' | 'text' | 'archive' | 'audio' | 'cloud_placeholder' | 'binary';
  cloudOnly: boolean;
  dataUrl: string | null;
  pdfBase64: string | null;
  text: string | null;
  truncated: boolean;
  lineCount: number | null;
  pageCount: number | null;
  sheets: string[];
  activeSheet: string | null;
  tableRows: string[][];
  archiveEntries: ArchiveEntryItem[];
  archiveTotalCount: number | null;
  note: string | null;
}

export interface FileHashResult {
  path: string;
  blake3: string;
  size: number;
}

export interface SearchMatchItem {
  path: string;
  name: string;
  parent: string;
  isDir: boolean;
  size: number;
  modifiedMs: number;
  ext: string;
  kind: string;
  cloudOnly: boolean;
  matchKind: 'name' | 'content' | 'both';
  matchLocation: string;
  snippet: string;
}

export interface SearchResponse {
  items: SearchMatchItem[];
  scannedFiles: number;
  matchedCount: number;
  skippedCloudCount: number;
  skippedScannedPdfCount?: number;
  scannedPdfSamples?: string[];
  warnings?: string[];
  elapsedMs: number;
  truncated: boolean;
  cancelled: boolean;
  incomplete?: boolean;
  coverage?: Record<string, unknown>;
}

export interface TreeNode {
  name: string;
  path: string;
  isDir: boolean;
  diskBytes: number;
  logicalBytes: number;
  fileCount: number;
  cloudCount: number;
  protected?: boolean;
  children: TreeNode[];
}

export interface LargeFileItem {
  name: string;
  path: string;
  parent: string;
  ext: string;
  size: number;
  modifiedMs: number;
  protected?: boolean;
}

export interface SearchIndexInfo {
  indexedRoots: number;
  totalEntries: number;
  elapsedMs: number;
  roots: string[];
}

export interface FolderDiffItem {
  relPath: string;
  status: 'left_only' | 'right_only' | 'modified';
  isDir: boolean;
  leftPath: string | null;
  rightPath: string | null;
  leftSize: number | null;
  rightSize: number | null;
  leftModifiedMs: number | null;
  rightModifiedMs: number | null;
}

export interface FolderDiffResult {
  leftDir: string;
  rightDir: string;
  items: FolderDiffItem[];
  leftOnlyCount: number;
  rightOnlyCount: number;
  modifiedCount: number;
  sameCount: number;
  elapsedMs: number;
}

export interface ZeroByteFileItem {
  path: string;
  name: string;
  parent: string;
  modifiedMs: number;
}

export interface RecycleBinInfo {
  itemCount: number;
  totalBytes: number;
  supported: boolean;
}

export interface ProcessItem {
  pid: number;
  name: string;
  cpuPercent: number;
  memoryBytes: number;
  exePath: string;
  critical: boolean;
}

export interface SystemSnapshot {
  cpuUsagePercent: number;
  totalMemoryBytes: number;
  usedMemoryBytes: number;
  uptimeSecs: number;
  processCount: number;
  processes: ProcessItem[];
}

export interface PortEntry {
  protocol: string;
  localAddress: string;
  port: number;
  pid: number;
  processName: string;
}

export interface FileLockInfo {
  pid: number;
  appName: string;
  serviceName: string;
  appType: string;
}

export interface SelfCheckItem {
  id: string;
  label: string;
  status: 'ok' | 'warn' | 'error';
  detail: string;
}

export interface SelfCheckReport {
  version: string;
  passed: number;
  total: number;
  items: SelfCheckItem[];
}

export interface McpConfigSnippet {
  exePath: string;
  args: string[];
  jsonSnippet: string;
  claudeCliCommand: string;
  toolCount: number;
  readOnly: boolean;
}

export interface ExtBreakdownItem {
  ext: string;
  category: string;
  totalBytes: number;
  fileCount: number;
}

export interface HeavyFolderHint {
  name: string;
  path: string;
  kind: string;
  diskBytes: number;
  fileCount: number;
}

export interface DiskXRayResult {
  root: TreeNode;
  totalDiskBytes: number;
  totalLogicalBytes: number;
  totalFiles: number;
  totalDirs: number;
  cloudFileCount: number;
  cloudLogicalBytes: number;
  topFiles: LargeFileItem[];
  byExtension: ExtBreakdownItem[];
  heavyDevFolders: HeavyFolderHint[];
  elapsedMs: number;
  cancelled: boolean;
}

export interface CleanerTargetItem {
  path: string;
  name: string;
  size: number;
  isDir: boolean;
}

export interface CleanerCategory {
  id: string;
  risk: 'safe' | 'review';
  totalBytes: number;
  itemCount: number;
  items: CleanerTargetItem[];
  allPaths: string[];
}

export interface EmptyFolderItem {
  path: string;
  name: string;
  parent: string;
}

export interface DuplicateFileInfo {
  path: string;
  name: string;
  parent: string;
  modifiedMs: number;
}

export interface DuplicateGroup {
  hash: string;
  size: number;
  reclaimableBytes: number;
  files: DuplicateFileInfo[];
}

export interface DuplicateScanResult {
  groups: DuplicateGroup[];
  totalGroups: number;
  totalDuplicateFiles: number;
  totalReclaimableBytes: number;
  skippedCloudCount: number;
  elapsedMs: number;
  cancelled: boolean;
}

export interface CleanupExecutionResult {
  deletedCount: number;
  freedBytes: number;
  failed: string[];
}

export interface TaskProgressPayload {
  task: string;
  scanned: number;
  matched: number;
  detail: string;
}
