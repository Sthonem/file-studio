import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { open as dialogOpen, save as dialogSave } from '@tauri-apps/plugin-dialog';
import type {
  ArchiveCreateParams,
  ArchiveCreateResult,
  ArchiveExtractParams,
  ArchiveExtractResult,
  ArchiveInspectResult,
  ArchiveTestResult,
  BatchOpResult,
  BatchRenameRule,
  CleanerCategory,
  CleanupExecutionResult,
  DirectoryListing,
  DiskXRayResult,
  DocumentStudioInfo,
  DriveInfo,
  DuplicateScanResult,
  EmptyFolderItem,
  FileHashResult,
  FileLockInfo,
  FolderDiffResult,
  McpConfigSnippet,
  PortEntry,
  QuickAccessItem,
  QuickLookPreview,
  RecycleBinInfo,
  RenamePreviewItem,
  SearchIndexInfo,
  SearchResponse,
  SelfCheckReport,
  StartupTarget,
  SystemInfo,
  SystemSnapshot,
  TaskProgressPayload,
  ZeroByteFileItem,
} from '../types';

export const tauriApi = {
  getDrives: () => invoke<DriveInfo[]>('get_drives'),
  getQuickAccess: () => invoke<QuickAccessItem[]>('get_quick_access'),
  getSystemInfo: () => invoke<SystemInfo>('get_system_info'),
  getStartupPath: () => invoke<string | null>('get_startup_path'),
  getStartupTarget: () => invoke<StartupTarget | null>('get_startup_target'),

  inspectArchiveDetails: (archivePath: string, password?: string | null) =>
    invoke<ArchiveInspectResult>('inspect_archive_details', {
      archivePath,
      password: password || null,
    }),
  createAdvancedArchive: (params: ArchiveCreateParams) =>
    invoke<ArchiveCreateResult>('create_advanced_archive', { params }),
  extractArchiveAdvanced: (params: ArchiveExtractParams) =>
    invoke<ArchiveExtractResult>('extract_archive_advanced', { params }),
  extractArchiveEntryForPreview: (
    archivePath: string,
    entryName: string,
    password?: string | null
  ) =>
    invoke<string>('extract_archive_entry_for_preview', {
      archivePath,
      entryName,
      password: password || null,
    }),
  testArchiveIntegrity: (archivePath: string, password?: string | null) =>
    invoke<ArchiveTestResult>('test_archive_integrity', {
      archivePath,
      password: password || null,
    }),
  convertArchiveFormat: (
    archivePath: string,
    targetFormat: 'zip' | '7z' | 'tar.gz',
    level: number,
    sourcePassword?: string | null,
    targetPassword?: string | null
  ) =>
    invoke<ArchiveCreateResult>('convert_archive_format', {
      archivePath,
      targetFormat,
      level,
      sourcePassword: sourcePassword || null,
      targetPassword: targetPassword || null,
    }),

  listDirectory: (path: string, showHidden: boolean) =>
    invoke<DirectoryListing>('list_directory', { path, showHidden }),
  createFolder: (parent: string, name: string) =>
    invoke<string>('create_folder', { parent, name }),
  renameItem: (path: string, newName: string) =>
    invoke<string>('rename_item', { path, newName }),
  copyItems: (sources: string[], destDir: string) =>
    invoke<BatchOpResult>('copy_items', { sources, destDir }),
  moveItems: (sources: string[], destDir: string) =>
    invoke<BatchOpResult>('move_items', { sources, destDir }),
  trashItems: (paths: string[]) => invoke<BatchOpResult>('trash_items', { paths }),
  permanentDeleteItems: (paths: string[], confirmed: boolean) =>
    invoke<BatchOpResult>('permanent_delete_items', { paths, confirmed }),
  previewBatchRename: (paths: string[], rule: BatchRenameRule) =>
    invoke<RenamePreviewItem[]>('preview_batch_rename', { paths, rule }),
  applyBatchRename: (pairs: Array<{ originalPath: string; newPath: string }>) =>
    invoke<BatchOpResult>('apply_batch_rename', { pairs }),

  openItem: (path: string) => invoke<void>('open_item', { path }),
  revealInExplorer: (path: string) => invoke<void>('reveal_in_explorer', { path }),

  detectDocumentStudio: (customPath?: string | null) =>
    invoke<DocumentStudioInfo>('detect_document_studio', { customPath: customPath || null }),
  sendToDocumentStudio: (
    action: 'open' | 'print' | 'merge' | 'to-pdf' | 'direct-print',
    paths: string[],
    customPath?: string | null
  ) => invoke<string>('send_to_document_studio', { action, paths, customPath: customPath || null }),

  createZipArchive: (sources: string[], destZip?: string | null) =>
    invoke<string>('create_zip_archive', { sources, destZip: destZip || null }),
  extractZipArchive: (zipPath: string, destDir?: string | null) =>
    invoke<string>('extract_zip_archive', { zipPath, destDir: destDir || null }),
  extractArchive: (archivePath: string, destDir?: string | null) =>
    invoke<string>('extract_archive', { archivePath, destDir: destDir || null }),
  compareFolders: (leftDir: string, rightDir: string, recursive = true) =>
    invoke<FolderDiffResult>('compare_folders', { leftDir, rightDir, recursive }),
  getShellContextMenuStatus: () => invoke<boolean>('get_shell_context_menu_status'),
  setShellContextMenu: (enabled: boolean) =>
    invoke<boolean>('set_shell_context_menu', { enabled }),

  inspectFilePreview: (path: string, allowCloudDownload = false, sheetName?: string | null) =>
    invoke<QuickLookPreview>('inspect_file_preview', {
      path,
      allowCloudDownload,
      sheetName: sheetName || null,
    }),
  computeFileHash: (path: string) => invoke<FileHashResult>('compute_file_hash', { path }),

  searchFiles: (params: {
    roots: string[];
    query: string;
    mode: 'name' | 'content' | 'both';
    useRegex: boolean;
    caseSensitive: boolean;
    extensions: string[];
    minSize?: number | null;
    maxSize?: number | null;
    modifiedDays?: number | null;
    includeHidden: boolean;
    maxResults?: number | null;
  }) => invoke<SearchResponse>('search_files', { params }),
  buildSearchIndex: (roots: string[]) =>
    invoke<SearchIndexInfo>('build_search_index', { roots }),
  getSearchIndexStatus: () => invoke<SearchIndexInfo>('get_search_index_status'),
  clearSearchIndex: () => invoke<void>('clear_search_index'),

  scanDiskUsage: (rootPath: string, maxTreeDepth = 4) =>
    invoke<DiskXRayResult>('scan_disk_usage', { rootPath, maxTreeDepth }),

  scanCleanerCategories: () => invoke<CleanerCategory[]>('scan_cleaner_categories'),
  scanEmptyFolders: (rootPath: string) =>
    invoke<EmptyFolderItem[]>('scan_empty_folders', { rootPath }),
  scanZeroByteFiles: (rootPath: string) =>
    invoke<ZeroByteFileItem[]>('scan_zero_byte_files', { rootPath }),
  scanDuplicates: (roots: string[], minSizeBytes = 1024, includeHidden = false) =>
    invoke<DuplicateScanResult>('scan_duplicates', { roots, minSizeBytes, includeHidden }),
  executeCleanup: (paths: string[], useRecycleBin = true) =>
    invoke<CleanupExecutionResult>('execute_cleanup', { paths, useRecycleBin }),
  getRecycleBinInfo: () => invoke<RecycleBinInfo>('get_recycle_bin_info'),
  emptyRecycleBin: (confirmed: boolean) =>
    invoke<CleanupExecutionResult>('empty_recycle_bin', { confirmed }),

  getSystemSnapshot: () => invoke<SystemSnapshot>('get_system_snapshot'),
  killProcess: (pid: number) => invoke<string>('kill_process', { pid }),
  getListeningPorts: () => invoke<PortEntry[]>('get_listening_ports'),
  findFileLocks: (path: string) => invoke<FileLockInfo[]>('find_file_locks', { path }),
  runSelfCheck: () => invoke<SelfCheckReport>('run_self_check'),
  getMcpConfigSnippet: (readOnly: boolean, allowedRoots: string[]) =>
    invoke<McpConfigSnippet>('get_mcp_config_snippet', { readOnly, allowedRoots }),

  cancelActiveTask: () => invoke<void>('cancel_active_task'),

  onProgress: (cb: (payload: TaskProgressPayload) => void): Promise<UnlistenFn> =>
    listen<TaskProgressPayload>('task:progress', (ev) => cb(ev.payload)),

  pickFolder: async (title?: string): Promise<string | null> => {
    const res = await dialogOpen({ directory: true, multiple: false, title });
    return typeof res === 'string' ? res : null;
  },

  pickFolders: async (title?: string): Promise<string[]> => {
    const res = await dialogOpen({ directory: true, multiple: true, title });
    if (Array.isArray(res)) return res;
    return typeof res === 'string' ? [res] : [];
  },

  pickFile: async (title?: string, extensions?: string[]): Promise<string | null> => {
    const res = await dialogOpen({
      directory: false,
      multiple: false,
      title,
      filters: extensions ? [{ name: 'Files', extensions }] : undefined,
    });
    return typeof res === 'string' ? res : null;
  },

  pickFiles: async (title?: string, extensions?: string[]): Promise<string[]> => {
    const res = await dialogOpen({
      directory: false,
      multiple: true,
      title,
      filters: extensions ? [{ name: 'Files', extensions }] : undefined,
    });
    if (Array.isArray(res)) return res;
    return typeof res === 'string' ? [res] : [];
  },

  saveFile: async (
    title?: string,
    defaultPath?: string,
    extensions?: string[]
  ): Promise<string | null> => {
    const res = await dialogSave({
      title,
      defaultPath,
      filters: extensions ? [{ name: 'Archive', extensions }] : undefined,
    });
    return typeof res === 'string' ? res : null;
  },
};
