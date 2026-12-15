import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Archive,
  ArchiveRestore,
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  ChevronRight,
  ClipboardCopy,
  Cloud,
  Copy,
  Edit3,
  Eye,
  File,
  FileSpreadsheet,
  FileText,
  Folder,
  FolderOpen,
  FolderPlus,
  HardDrive,
  Hash,
  Home,
  Image as ImageIcon,
  Lock,
  MoveRight,
  Plus,
  RefreshCw,
  Send,
  SplitSquareHorizontal,
  Trash2,
  X,
} from 'lucide-react';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { tauriApi } from '../api/tauri';
import { useApp } from '../context/AppContext';
import type { DirectoryListing, FileEntry } from '../types';
import { formatBytes, formatDateMs, splitBreadcrumbs } from '../utils/format';
import { BatchRenameModal } from './shared/BatchRenameModal';
import { FolderDiffModal } from './shared/FolderDiffModal';

const isExtractableArchive = (name: string) =>
  /\.(zip|7z|rar|tar|tar\.gz|tgz|tar\.bz2|tbz2|tar\.xz|txz|tar\.zst|tzst|iso|cab|001)$/i.test(name);

interface TabState {
  id: string;
  path: string;
  history: string[];
  historyIdx: number;
}

type SortKey = 'name' | 'size' | 'kind' | 'modifiedMs';

function EntryIcon({ entry }: { entry: FileEntry }) {
  if (entry.isDir) return <Folder className="w-4 h-4 text-amber-500 shrink-0" />;
  switch (entry.kind) {
    case 'pdf':
      return <FileText className="w-4 h-4 text-red-500 shrink-0" />;
    case 'excel':
      return <FileSpreadsheet className="w-4 h-4 text-emerald-600 shrink-0" />;
    case 'word':
      return <FileText className="w-4 h-4 text-blue-600 shrink-0" />;
    case 'image':
      return <ImageIcon className="w-4 h-4 text-purple-500 shrink-0" />;
    case 'archive':
      return <Archive className="w-4 h-4 text-amber-600 shrink-0" />;
    default:
      return <File className="w-4 h-4 text-slate-400 shrink-0" />;
  }
}

export const ExplorerView: React.FC = () => {
  const {
    t,
    drives,
    quickAccess,
    showHidden,
    setShowHidden,
    dualPane,
    setDualPane,
    openQuickLook,
    docStudioInfo,
    sendToDocumentStudio,
    pendingExplorerPath,
    clearPendingExplorerPath,
    openInArchiveStudio,
    openArchiveCreator,
    openLockInspector,
    notify,
  } = useApp();

  const [tabs, setTabs] = useState<TabState[]>([{ id: 'tab-1', path: '', history: [], historyIdx: -1 }]);
  const [activeTabId, setActiveTabId] = useState('tab-1');
  const [activePane, setActivePane] = useState<'left' | 'right'>('left');

  const [leftListing, setLeftListing] = useState<DirectoryListing | null>(null);
  const [rightListing, setRightListing] = useState<DirectoryListing | null>(null);
  const [loadingLeft, setLoadingLeft] = useState(false);
  const [loadingRight, setLoadingRight] = useState(false);

  const [selectedLeft, setSelectedLeft] = useState<string[]>([]);
  const [selectedRight, setSelectedRight] = useState<string[]>([]);
  const [filterLeft, setFilterLeft] = useState('');
  const [filterRight, setFilterRight] = useState('');
  const [sortBy, setSortBy] = useState<SortKey>('name');
  const [sortAsc, setSortAsc] = useState(true);

  const [leftPathDraft, setLeftPathDraft] = useState('');
  const [rightPathDraft, setRightPathDraft] = useState('');

  const [batchRenameOpen, setBatchRenameOpen] = useState(false);
  const [docMenuOpen, setDocMenuOpen] = useState(false);
  const [newFolderModal, setNewFolderModal] = useState<null | 'left' | 'right'>(null);
  const [newFolderName, setNewFolderName] = useState('');
  const [renameTarget, setRenameTarget] = useState<FileEntry | null>(null);
  const [renameValue, setRenameValue] = useState('');
  const [contextMenu, setContextMenu] = useState<{
    x: number;
    y: number;
    pane: 'left' | 'right';
    entry: FileEntry;
    targetPaths: string[];
  } | null>(null);
  const [dragOverTarget, setDragOverTarget] = useState<string | null>(null);
  const [clipboard, setClipboard] = useState<{ mode: 'copy' | 'cut'; paths: string[] } | null>(null);
  const [diffOpen, setDiffOpen] = useState(false);
  const [externalDragHover, setExternalDragHover] = useState(false);

  const activeTab = tabs.find((tb) => tb.id === activeTabId) || tabs[0];
  const initializedRef = useRef(false);
  const leftFilterRef = useRef<HTMLInputElement | null>(null);
  const rightFilterRef = useRef<HTMLInputElement | null>(null);

  const loadPane = useCallback(
    async (pane: 'left' | 'right', targetPath: string, pushHistory = true) => {
      if (!targetPath) return;
      if (pane === 'left') {
        setLoadingLeft(true);
      } else {
        setLoadingRight(true);
      }
      try {
        const res = await tauriApi.listDirectory(targetPath, showHidden);
        if (pane === 'left') {
          setLeftListing(res);
          setLeftPathDraft(res.path);
          setSelectedLeft([]);
          setTabs((prev) =>
            prev.map((tb) => {
              if (tb.id !== activeTabId) return tb;
              if (!pushHistory) return { ...tb, path: res.path };
              const sliced = tb.history.slice(0, tb.historyIdx + 1);
              const nextHist = sliced[sliced.length - 1] === res.path ? sliced : [...sliced, res.path];
              return { ...tb, path: res.path, history: nextHist, historyIdx: nextHist.length - 1 };
            })
          );
        } else {
          setRightListing(res);
          setRightPathDraft(res.path);
          setSelectedRight([]);
        }
      } catch (err: any) {
        notify('error', err?.message || String(err));
      } finally {
        if (pane === 'left') setLoadingLeft(false);
        else setLoadingRight(false);
      }
    },
    [activeTabId, notify, showHidden]
  );

  // Open path requested from Disk X-Ray or external jump
  useEffect(() => {
    if (pendingExplorerPath) {
      const target = pendingExplorerPath;
      clearPendingExplorerPath();
      initializedRef.current = true;
      void loadPane('left', target, true);
    }
  }, [pendingExplorerPath, clearPendingExplorerPath, loadPane]);

  // Initialize starting directories (check CLI startup argument first)
  useEffect(() => {
    if (initializedRef.current) return;
    const initialLeft = quickAccess[0]?.path || drives[0]?.mountPoint || '';
    const initialRight = quickAccess[1]?.path || initialLeft;
    if (!initialLeft) return;
    initializedRef.current = true;
    void (async () => {
      let startLeft = initialLeft;
      try {
        const startup = await tauriApi.getStartupPath();
        if (startup) startLeft = startup;
      } catch {
        // ignore startup path lookup failure
      }
      void loadPane('left', startLeft, true);
      void loadPane('right', initialRight, false);
    })();
  }, [quickAccess, drives, loadPane]);

  // Reload active pane(s) when showHidden changes
  useEffect(() => {
    if (!initializedRef.current) return;
    if (leftListing?.path) void loadPane('left', leftListing.path, false);
    if (dualPane && rightListing?.path) void loadPane('right', rightListing.path, false);
  }, [showHidden]);

  const sortAndFilter = useCallback(
    (entries: FileEntry[] | undefined, q: string): FileEntry[] => {
      const list = entries || [];
      const needle = q.trim().toLowerCase();
      const filtered = needle ? list.filter((e) => e.name.toLowerCase().includes(needle)) : list;
      return [...filtered].sort((a, b) => {
        if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;
        let cmp = 0;
        if (sortBy === 'name') cmp = a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' });
        else if (sortBy === 'size') cmp = a.size - b.size;
        else if (sortBy === 'kind') cmp = a.kind.localeCompare(b.kind);
        else cmp = a.modifiedMs - b.modifiedMs;
        return sortAsc ? cmp : -cmp;
      });
    },
    [sortBy, sortAsc]
  );

  const leftEntries = useMemo(() => sortAndFilter(leftListing?.entries, filterLeft), [leftListing, filterLeft, sortAndFilter]);
  const rightEntries = useMemo(() => sortAndFilter(rightListing?.entries, filterRight), [rightListing, filterRight, sortAndFilter]);

  const currentSelected = activePane === 'left' ? selectedLeft : selectedRight;
  const currentEntries = activePane === 'left' ? leftEntries : rightEntries;
  const currentListing = activePane === 'left' ? leftListing : rightListing;

  const hasProtectedSelection = useMemo(() => {
    if (currentSelected.length === 0) return false;
    const map = new Map(currentEntries.map((e) => [e.path, e]));
    return currentSelected.some((p) => map.get(p)?.protected);
  }, [currentEntries, currentSelected]);

  const localizeQuickAccess = (qaId: string, fallback: string) => {
    if (qaId === 'home') return t.explorer.qaHome;
    if (qaId === 'desktop') return t.explorer.qaDesktop;
    if (qaId === 'documents') return t.explorer.qaDocuments;
    if (qaId === 'downloads') return t.explorer.qaDownloads;
    return fallback;
  };

  const refreshActive = useCallback(() => {
    if (leftListing?.path) void loadPane('left', leftListing.path, false);
    if (dualPane && rightListing?.path) void loadPane('right', rightListing.path, false);
  }, [dualPane, leftListing, rightListing, loadPane]);

  const handleSort = (col: SortKey) => {
    if (sortBy === col) setSortAsc((v) => !v);
    else {
      setSortBy(col);
      setSortAsc(true);
    }
  };

  const toggleSelect = (pane: 'left' | 'right', entryPath: string, multi: boolean) => {
    const setter = pane === 'left' ? setSelectedLeft : setSelectedRight;
    setActivePane(pane);
    setter((prev) => {
      if (!multi) return [entryPath];
      return prev.includes(entryPath) ? prev.filter((x) => x !== entryPath) : [...prev, entryPath];
    });
  };

  const handleTrashSelected = async (overridePaths?: string[]) => {
    const targets = overridePaths || currentSelected;
    if (targets.length === 0) return;
    const allKnown = [...(leftListing?.entries || []), ...(rightListing?.entries || [])];
    const map = new Map(allKnown.map((e) => [e.path, e]));
    if (targets.some((p) => map.get(p)?.protected)) {
      notify('error', t.explorer.protectedBlocked);
      return;
    }
    try {
      const res = await tauriApi.trashItems(targets);
      if (res.errors.length > 0) notify('error', res.errors[0]);
      else notify('success', `${res.okCount} → ${t.common.recycleBin}`);
      refreshActive();
    } catch (err: any) {
      notify('error', err?.message || String(err));
    }
  };

  const handleCreateZip = async (paths: string[]) => {
    if (paths.length === 0) return;
    try {
      const out = await tauriApi.createZipArchive(paths);
      notify('success', out);
      refreshActive();
    } catch (err: any) {
      notify('error', err?.message || String(err));
    }
  };

  const handleExtractArchive = async (archivePath: string) => {
    try {
      const outDir = await tauriApi.extractArchive(archivePath);
      notify('success', outDir);
      refreshActive();
    } catch (err: any) {
      notify('error', err?.message || String(err));
    }
  };

  const handlePasteClipboard = useCallback(async () => {
    if (!clipboard || clipboard.paths.length === 0) return;
    const destDir = activePane === 'left' ? leftListing?.path : rightListing?.path;
    if (!destDir) return;
    try {
      const res =
        clipboard.mode === 'copy'
          ? await tauriApi.copyItems(clipboard.paths, destDir)
          : await tauriApi.moveItems(clipboard.paths, destDir);
      if (res.errors.length > 0) notify('error', res.errors[0]);
      else {
        notify('success', `${res.okCount} ${t.common.files}`);
        if (clipboard.mode === 'cut') setClipboard(null);
      }
      refreshActive();
    } catch (err: any) {
      notify('error', err?.message || String(err));
    }
  }, [clipboard, activePane, leftListing, rightListing, notify, t.common.files, refreshActive]);

  // Listen to OS external file drag-and-drop into active folder
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    try {
      void getCurrentWebview()
        .onDragDropEvent((event) => {
          const kind = event.payload.type;
          if (kind === 'enter' || kind === 'over') {
            setExternalDragHover(true);
          } else if (kind === 'leave') {
            setExternalDragHover(false);
          } else if (kind === 'drop') {
            setExternalDragHover(false);
            const dropped = event.payload.paths || [];
            const targetDir = activePane === 'left' ? leftListing?.path : rightListing?.path;
            if (dropped.length > 0 && targetDir) {
              void tauriApi
                .copyItems(dropped, targetDir)
                .then((res) => {
                  if (res.errors.length > 0) notify('error', res.errors[0]);
                  else notify('success', `${res.okCount} ${t.common.files}`);
                  refreshActive();
                })
                .catch((err: any) => notify('error', err?.message || String(err)));
            }
          }
        })
        .then((fn) => {
          unlisten = fn;
        })
        .catch(() => {});
    } catch {
      // ignore outside Tauri webview (unit tests)
    }
    return () => {
      if (unlisten) unlisten();
    };
  }, [activePane, leftListing, rightListing, notify, t.common.files, refreshActive]);

  const handleCopyPath = async (p: string) => {
    try {
      await navigator.clipboard?.writeText(p);
      notify('info', t.common.copied);
    } catch {
      notify('info', p);
    }
  };

  const handleCopyHash = async (p: string) => {
    try {
      const res = await tauriApi.computeFileHash(p);
      await navigator.clipboard?.writeText(res.blake3);
      notify('success', `BLAKE3: ${res.blake3.slice(0, 16)}…`);
    } catch (err: any) {
      notify('error', err?.message || String(err));
    }
  };

  const handleDropTransfer = async (sources: string[], destDir: string, copyMode: boolean) => {
    if (!destDir || sources.length === 0) return;
    const filtered = sources.filter((s) => s !== destDir);
    if (filtered.length === 0) return;
    try {
      const res = copyMode
        ? await tauriApi.copyItems(filtered, destDir)
        : await tauriApi.moveItems(filtered, destDir);
      if (res.errors.length > 0) notify('error', res.errors[0]);
      else if (res.okCount > 0) notify('success', `${res.okCount} ${t.common.files}`);
      refreshActive();
    } catch (err: any) {
      notify('error', err?.message || String(err));
    }
  };

  useEffect(() => {
    if (!contextMenu) return;
    const closeMenu = () => setContextMenu(null);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setContextMenu(null);
    };
    window.addEventListener('click', closeMenu);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('click', closeMenu);
      window.removeEventListener('keydown', onKey);
    };
  }, [contextMenu]);

  const handleTransferToOtherPane = async (mode: 'copy' | 'move') => {
    if (!dualPane || currentSelected.length === 0) return;
    const targetDir = activePane === 'left' ? rightListing?.path : leftListing?.path;
    if (!targetDir) return;
    try {
      const res =
        mode === 'copy'
          ? await tauriApi.copyItems(currentSelected, targetDir)
          : await tauriApi.moveItems(currentSelected, targetDir);
      if (res.errors.length > 0) notify('error', res.errors[0]);
      else notify('success', `${res.okCount} ${t.common.files}`);
      refreshActive();
    } catch (err: any) {
      notify('error', err?.message || String(err));
    }
  };

  const handleCreateFolderSubmit = async () => {
    const pane = newFolderModal;
    if (!pane || !newFolderName.trim()) return;
    const parent = pane === 'left' ? leftListing?.path : rightListing?.path;
    if (!parent) return;
    try {
      await tauriApi.createFolder(parent, newFolderName.trim());
      setNewFolderModal(null);
      setNewFolderName('');
      refreshActive();
    } catch (err: any) {
      notify('error', err?.message || String(err));
    }
  };

  const handleSingleRenameSubmit = async () => {
    if (!renameTarget || !renameValue.trim()) return;
    try {
      await tauriApi.renameItem(renameTarget.path, renameValue.trim());
      setRenameTarget(null);
      setRenameValue('');
      refreshActive();
    } catch (err: any) {
      notify('error', err?.message || String(err));
    }
  };

  // Global keyboard shortcuts inside Explorer (Space -> QuickLook, F2 -> Rename, Ctrl+C/X/V/A/F)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const tag = (e.target as HTMLElement | null)?.tagName || '';
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'f') {
        e.preventDefault();
        const ref = activePane === 'left' ? leftFilterRef.current : rightFilterRef.current;
        ref?.focus();
        ref?.select();
        return;
      }
      if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return;
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'c' && currentSelected.length > 0) {
        e.preventDefault();
        setClipboard({ mode: 'copy', paths: currentSelected });
        notify('info', t.explorer.copyClipboard);
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'x' && currentSelected.length > 0) {
        e.preventDefault();
        setClipboard({ mode: 'cut', paths: currentSelected });
        notify('info', t.explorer.cutClipboard);
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'v' && clipboard) {
        e.preventDefault();
        void handlePasteClipboard();
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'a') {
        e.preventDefault();
        const allPaths = currentEntries.map((x) => x.path);
        if (activePane === 'left') setSelectedLeft(allPaths);
        else setSelectedRight(allPaths);
      } else if (e.key === 'F2' && currentSelected.length > 0) {
        e.preventDefault();
        if (currentSelected.length === 1) {
          const entry = currentEntries.find((x) => x.path === currentSelected[0]);
          if (entry) {
            setRenameTarget(entry);
            setRenameValue(entry.name);
          }
        } else {
          setBatchRenameOpen(true);
        }
      } else if (e.key === ' ' && currentSelected.length === 1) {
        const entry = currentEntries.find((x) => x.path === currentSelected[0]);
        if (entry && !entry.isDir) {
          e.preventDefault();
          const fileSiblings = currentEntries.filter((x) => !x.isDir).map((x) => x.path);
          openQuickLook(entry.path, fileSiblings);
        }
      } else if (e.key === 'Backspace' && currentListing?.parent) {
        e.preventDefault();
        void loadPane(activePane, currentListing.parent, activePane === 'left');
      } else if (e.key === 'Delete' && currentSelected.length > 0) {
        e.preventDefault();
        void handleTrashSelected();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    activePane,
    clipboard,
    currentEntries,
    currentListing,
    currentSelected,
    handlePasteClipboard,
    loadPane,
    notify,
    openQuickLook,
    t.explorer.copyClipboard,
    t.explorer.cutClipboard,
  ]);

  const addNewTab = () => {
    const id = `tab-${Date.now()}`;
    const startPath = leftListing?.path || quickAccess[0]?.path || '';
    setTabs((prev) => [...prev, { id, path: startPath, history: startPath ? [startPath] : [], historyIdx: startPath ? 0 : -1 }]);
    setActiveTabId(id);
    if (startPath) void loadPane('left', startPath, false);
  };

  const renderPane = (pane: 'left' | 'right') => {
    const listing = pane === 'left' ? leftListing : rightListing;
    const entries = pane === 'left' ? leftEntries : rightEntries;
    const selected = pane === 'left' ? selectedLeft : selectedRight;
    const loading = pane === 'left' ? loadingLeft : loadingRight;
    const filterVal = pane === 'left' ? filterLeft : filterRight;
    const setFilter = pane === 'left' ? setFilterLeft : setFilterRight;
    const draft = pane === 'left' ? leftPathDraft : rightPathDraft;
    const setDraft = pane === 'left' ? setLeftPathDraft : setRightPathDraft;
    const isFocused = activePane === pane;
    const crumbs = splitBreadcrumbs(listing?.path || '');

    return (
      <div
        onClick={() => setActivePane(pane)}
        className={`flex-1 min-w-0 flex flex-col rounded-2xl border bg-white dark:bg-slate-900 overflow-hidden transition-colors ${
          isFocused
            ? 'border-brand/60 shadow-sm'
            : 'border-slate-200 dark:border-slate-800'
        }`}
      >
        {/* Pane Navigation Bar */}
        <div className="p-2.5 border-b border-slate-200 dark:border-slate-800 bg-slate-50/70 dark:bg-slate-950/60 space-y-2">
          <div className="flex items-center gap-1.5">
            {pane === 'left' && (
              <>
                <button
                  type="button"
                  disabled={!activeTab || activeTab.historyIdx <= 0}
                  onClick={() => {
                    const idx = activeTab.historyIdx - 1;
                    const p = activeTab.history[idx];
                    if (p) {
                      setTabs((prev) => prev.map((tb) => (tb.id === activeTab.id ? { ...tb, historyIdx: idx } : tb)));
                      void loadPane('left', p, false);
                    }
                  }}
                  className="p-1.5 rounded-lg border border-slate-200 dark:border-slate-700 disabled:opacity-35 hover:bg-white dark:hover:bg-slate-800"
                >
                  <ArrowLeft className="w-3.5 h-3.5" />
                </button>
                <button
                  type="button"
                  disabled={!activeTab || activeTab.historyIdx >= activeTab.history.length - 1}
                  onClick={() => {
                    const idx = activeTab.historyIdx + 1;
                    const p = activeTab.history[idx];
                    if (p) {
                      setTabs((prev) => prev.map((tb) => (tb.id === activeTab.id ? { ...tb, historyIdx: idx } : tb)));
                      void loadPane('left', p, false);
                    }
                  }}
                  className="p-1.5 rounded-lg border border-slate-200 dark:border-slate-700 disabled:opacity-35 hover:bg-white dark:hover:bg-slate-800"
                >
                  <ArrowRight className="w-3.5 h-3.5" />
                </button>
              </>
            )}
            <button
              type="button"
              disabled={!listing?.parent}
              onClick={() => listing?.parent && void loadPane(pane, listing.parent, pane === 'left')}
              title={t.explorer.up}
              className="p-1.5 rounded-lg border border-slate-200 dark:border-slate-700 disabled:opacity-35 hover:bg-white dark:hover:bg-slate-800"
            >
              <ArrowUp className="w-3.5 h-3.5" />
            </button>
            <input
              type="text"
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && draft.trim()) {
                  void loadPane(pane, draft.trim(), pane === 'left');
                }
              }}
              className="flex-1 min-w-0 rounded-lg border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 px-2.5 py-1 text-xs font-mono"
            />
            <input
              ref={pane === 'left' ? leftFilterRef : rightFilterRef}
              type="text"
              value={filterVal}
              onChange={(e) => setFilter(e.target.value)}
              placeholder={t.common.searchPlaceholder}
              className="w-32 rounded-lg border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 px-2.5 py-1 text-xs"
            />
            <button
              type="button"
              onClick={() => listing?.path && void loadPane(pane, listing.path, false)}
              className="p-1.5 rounded-lg border border-slate-200 dark:border-slate-700 hover:bg-white dark:hover:bg-slate-800"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${loading ? 'animate-spin' : ''}`} />
            </button>
          </div>

          {/* Breadcrumbs */}
          {crumbs.length > 0 && (
            <div className="flex items-center flex-wrap gap-0.5 text-[11px] text-slate-500">
              {crumbs.map((c, i) => (
                <React.Fragment key={c.path}>
                  {i > 0 && <ChevronRight className="w-3 h-3 opacity-60" />}
                  <button
                    type="button"
                    onClick={() => void loadPane(pane, c.path, pane === 'left')}
                    className="px-1.5 py-0.5 rounded hover:bg-slate-200/70 dark:hover:bg-slate-800 hover:text-slate-900 dark:hover:text-white font-medium"
                  >
                    {c.label}
                  </button>
                </React.Fragment>
              ))}
            </div>
          )}
        </div>

        {/* File Table */}
        <div
          className={`flex-1 overflow-auto transition-all ${
            dragOverTarget === `pane-${pane}` ? 'ring-2 ring-inset ring-brand bg-brand-soft/30' : ''
          }`}
          onDragOver={(e) => {
            if (!listing?.path) return;
            if (e.dataTransfer.types.includes('application/x-filestudio-paths')) {
              e.preventDefault();
              e.dataTransfer.dropEffect = e.ctrlKey || e.metaKey ? 'copy' : 'move';
              setDragOverTarget(`pane-${pane}`);
            }
          }}
          onDragLeave={() => {
            if (dragOverTarget === `pane-${pane}`) setDragOverTarget(null);
          }}
          onDrop={(e) => {
            const raw = e.dataTransfer.getData('application/x-filestudio-paths');
            setDragOverTarget(null);
            if (!raw || !listing?.path) return;
            e.preventDefault();
            try {
              const paths = JSON.parse(raw) as string[];
              void handleDropTransfer(paths, listing.path, e.ctrlKey || e.metaKey);
            } catch {
              // ignore malformed drag payload
            }
          }}
        >
          <table className="w-full text-xs text-left border-collapse">
            <thead className="sticky top-0 bg-slate-50 dark:bg-slate-800/90 border-b border-slate-200 dark:border-slate-700 text-[11px] font-bold uppercase text-slate-500 select-none">
              <tr>
                <th className="py-2 px-3 cursor-pointer" onClick={() => handleSort('name')}>
                  {t.explorer.nameCol}
                </th>
                <th className="py-2 px-2.5 text-right cursor-pointer w-24" onClick={() => handleSort('size')}>
                  {t.explorer.sizeCol}
                </th>
                <th className="py-2 px-2.5 cursor-pointer w-20" onClick={() => handleSort('kind')}>
                  {t.explorer.typeCol}
                </th>
                <th className="py-2 px-2.5 cursor-pointer w-36" onClick={() => handleSort('modifiedMs')}>
                  {t.explorer.modifiedCol}
                </th>
              </tr>
            </thead>
            <tbody className="divide-y divide-slate-100 dark:divide-slate-800/70">
              {entries.length === 0 ? (
                <tr>
                  <td colSpan={4} className="py-12 text-center text-slate-400">
                    {t.common.noData}
                  </td>
                </tr>
              ) : (
                entries.map((entry) => {
                  const isSel = selected.includes(entry.path);
                  const isDragOver = dragOverTarget === entry.path;
                  return (
                    <tr
                      key={entry.path}
                      draggable={!entry.protected}
                      onDragStart={(e) => {
                        const dragPaths = selected.includes(entry.path) ? selected : [entry.path];
                        e.dataTransfer.setData('application/x-filestudio-paths', JSON.stringify(dragPaths));
                        e.dataTransfer.effectAllowed = 'copyMove';
                      }}
                      onDragOver={(e) => {
                        if (!entry.isDir) return;
                        if (e.dataTransfer.types.includes('application/x-filestudio-paths')) {
                          e.preventDefault();
                          e.stopPropagation();
                          e.dataTransfer.dropEffect = e.ctrlKey || e.metaKey ? 'copy' : 'move';
                          setDragOverTarget(entry.path);
                        }
                      }}
                      onDragLeave={() => {
                        if (dragOverTarget === entry.path) setDragOverTarget(null);
                      }}
                      onDrop={(e) => {
                        if (!entry.isDir) return;
                        const raw = e.dataTransfer.getData('application/x-filestudio-paths');
                        setDragOverTarget(null);
                        if (!raw) return;
                        e.preventDefault();
                        e.stopPropagation();
                        try {
                          const paths = JSON.parse(raw) as string[];
                          void handleDropTransfer(paths, entry.path, e.ctrlKey || e.metaKey);
                        } catch {
                          // ignore malformed drag payload
                        }
                      }}
                      onContextMenu={(e) => {
                        e.preventDefault();
                        setActivePane(pane);
                        const setter = pane === 'left' ? setSelectedLeft : setSelectedRight;
                        const targetPaths = selected.includes(entry.path) ? selected : [entry.path];
                        if (!selected.includes(entry.path)) {
                          setter([entry.path]);
                        }
                        setContextMenu({
                          x: Math.min(e.clientX, window.innerWidth - 245),
                          y: Math.min(e.clientY, window.innerHeight - 360),
                          pane,
                          entry,
                          targetPaths,
                        });
                      }}
                      onClick={(e) => toggleSelect(pane, entry.path, e.ctrlKey || e.metaKey)}
                      onDoubleClick={() => {
                        if (entry.isDir) {
                          void loadPane(pane, entry.path, pane === 'left');
                        } else if (isExtractableArchive(entry.name)) {
                          openInArchiveStudio(entry.path);
                        } else {
                          void tauriApi.openItem(entry.path);
                        }
                      }}
                      className={`cursor-pointer select-none transition-colors ${
                        isDragOver
                          ? 'bg-brand/20 ring-1 ring-inset ring-brand'
                          : isSel
                            ? 'bg-brand-soft text-slate-900 dark:text-white'
                            : 'hover:bg-slate-50 dark:hover:bg-slate-800/40'
                      }`}
                    >
                      <td className="py-1.5 px-3 max-w-[340px]">
                        <div className="flex items-center gap-2 min-w-0">
                          <EntryIcon entry={entry} />
                          <span className="truncate font-medium">{entry.name}</span>
                          {entry.protected && (
                            <span
                              title={t.xray.systemProtected}
                              className="inline-flex items-center px-1 py-0.5 rounded bg-amber-100 dark:bg-amber-950 text-amber-700 dark:text-amber-300 shrink-0"
                            >
                              <Lock className="w-2.5 h-2.5" />
                            </span>
                          )}
                          {entry.cloudOnly && (
                            <span
                              title={t.common.cloudBadge}
                              className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded bg-sky-100 dark:bg-sky-950 text-sky-700 dark:text-sky-300 text-[10px] font-semibold shrink-0"
                            >
                              <Cloud className="w-3 h-3" />
                            </span>
                          )}
                        </div>
                      </td>
                      <td className="py-1.5 px-2.5 text-right font-mono text-slate-500 whitespace-nowrap">
                        {entry.isDir ? '-' : formatBytes(entry.size)}
                      </td>
                      <td className="py-1.5 px-2.5 text-slate-500 whitespace-nowrap uppercase text-[10px]">
                        {entry.isDir ? 'DIR' : entry.ext.replace('.', '') || entry.kind}
                      </td>
                      <td className="py-1.5 px-2.5 text-slate-500 font-mono whitespace-nowrap">
                        {formatDateMs(entry.modifiedMs)}
                      </td>
                    </tr>
                  );
                })
              )}
            </tbody>
          </table>
        </div>

        {/* Pane Status Footer */}
        <div className="px-3 py-1.5 border-t border-slate-200 dark:border-slate-800 bg-slate-50/60 dark:bg-slate-950/60 flex items-center justify-between text-[11px] text-slate-500">
          <span>
            {listing ? `${listing.totalDirs} ${t.common.folders} · ${listing.totalFiles} ${t.common.files} (${formatBytes(listing.totalSize)})` : ''}
          </span>
          {selected.length > 0 && (
            <span className="font-bold text-brand">
              {t.explorer.selectedSummary.replace('{count}', String(selected.length))}
            </span>
          )}
        </div>
      </div>
    );
  };

  return (
    <div className="h-full flex overflow-hidden">
      {/* Left Quick Access & Drives Sidebar */}
      <aside className="w-56 shrink-0 border-r border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-3 flex flex-col gap-4 overflow-y-auto">
        <div>
          <div className="text-[11px] font-bold uppercase tracking-wider text-slate-400 px-2 mb-1.5">
            {t.explorer.quickAccess}
          </div>
          <div className="space-y-0.5">
            {quickAccess.map((qa) => (
              <button
                key={qa.id}
                type="button"
                onClick={() => void loadPane(activePane, qa.path, activePane === 'left')}
                className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-xl text-xs font-medium text-slate-700 dark:text-slate-200 hover:bg-slate-100 dark:hover:bg-slate-800 text-left"
              >
                <Home className="w-3.5 h-3.5 text-brand shrink-0" />
                <span className="truncate">{localizeQuickAccess(qa.id, qa.label)}</span>
              </button>
            ))}
          </div>
        </div>

        <div>
          <div className="text-[11px] font-bold uppercase tracking-wider text-slate-400 px-2 mb-1.5">
            {t.explorer.drives}
          </div>
          <div className="space-y-2">
            {drives.map((d) => {
              const usedPct = d.totalBytes > 0 ? Math.round((d.usedBytes / d.totalBytes) * 100) : 0;
              return (
                <button
                  key={d.mountPoint}
                  type="button"
                  onClick={() => void loadPane(activePane, d.mountPoint, activePane === 'left')}
                  className="w-full text-left p-2 rounded-xl border border-slate-200 dark:border-slate-800 hover:border-brand transition-colors"
                >
                  <div className="flex items-center gap-2 text-xs font-bold text-slate-800 dark:text-slate-100">
                    <HardDrive className="w-3.5 h-3.5 text-brand shrink-0" />
                    <span className="truncate">{d.mountPoint} {d.name}</span>
                  </div>
                  <div className="h-1.5 rounded-full bg-slate-200 dark:bg-slate-800 overflow-hidden mt-1.5">
                    <div
                      className={`h-full rounded-full ${usedPct > 85 ? 'bg-red-500' : 'bg-brand'}`}
                      style={{ width: `${usedPct}%` }}
                    />
                  </div>
                  <div className="text-[10px] text-slate-500 mt-1">
                    {t.explorer.freeOf.replace('{free}', formatBytes(d.availableBytes)).replace('{total}', formatBytes(d.totalBytes))}
                  </div>
                </button>
              );
            })}
          </div>
        </div>
      </aside>

      {/* Main Explorer Area */}
      <div className="flex-1 min-w-0 flex flex-col p-3 gap-2.5 overflow-hidden">
        {/* Tabs + Toolbar */}
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-1 overflow-x-auto">
            {tabs.map((tb) => {
              const label = tb.path.split(/[\\/]/).filter(Boolean).pop() || tb.path || 'Tab';
              const isAct = tb.id === activeTabId;
              return (
                <div
                  key={tb.id}
                  onClick={() => {
                    setActiveTabId(tb.id);
                    if (tb.path) void loadPane('left', tb.path, false);
                  }}
                  className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl text-xs font-semibold cursor-pointer border ${
                    isAct
                      ? 'bg-white dark:bg-slate-900 border-brand text-brand shadow-sm'
                      : 'bg-slate-100 dark:bg-slate-900/50 border-transparent text-slate-600 dark:text-slate-400'
                  }`}
                >
                  <span className="max-w-[120px] truncate">{label}</span>
                  {tabs.length > 1 && (
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        const rest = tabs.filter((x) => x.id !== tb.id);
                        setTabs(rest);
                        if (isAct && rest[0]) {
                          setActiveTabId(rest[0].id);
                          if (rest[0].path) void loadPane('left', rest[0].path, false);
                        }
                      }}
                      className="hover:text-red-500"
                    >
                      <X className="w-3 h-3" />
                    </button>
                  )}
                </div>
              );
            })}
            <button
              type="button"
              onClick={addNewTab}
              title={t.explorer.newTab}
              className="p-1.5 rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 hover:bg-slate-50 dark:hover:bg-slate-800"
            >
              <Plus className="w-3.5 h-3.5" />
            </button>
          </div>

          <div className="flex flex-wrap items-center gap-1.5">
            <button
              type="button"
              onClick={() => setDualPane(!dualPane)}
              className={`inline-flex items-center gap-1 px-2.5 py-1.5 rounded-xl text-xs font-semibold border ${
                dualPane
                  ? 'border-brand bg-brand-soft text-brand'
                  : 'border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900'
              }`}
            >
              <SplitSquareHorizontal className="w-3.5 h-3.5" />
              {t.explorer.dualPane}
            </button>
            <label className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 text-xs font-semibold cursor-pointer">
              <input
                type="checkbox"
                checked={showHidden}
                onChange={(e) => setShowHidden(e.target.checked)}
                className="accent-brand"
              />
              {t.explorer.showHidden}
            </label>
          </div>
        </div>

        {/* Action Strip */}
        <div className="flex flex-wrap items-center gap-1.5 rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 px-2.5 py-1.5 text-xs">
          <button
            type="button"
            onClick={() => {
              setNewFolderName('');
              setNewFolderModal(activePane);
            }}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg hover:bg-slate-100 dark:hover:bg-slate-800 font-semibold"
          >
            <FolderPlus className="w-3.5 h-3.5 text-amber-500" />
            {t.explorer.newFolder}
          </button>
          <button
            type="button"
            disabled={currentSelected.length !== 1}
            onClick={() => {
              const entry = currentEntries.find((x) => x.path === currentSelected[0]);
              if (entry && !entry.isDir) {
                openQuickLook(entry.path, currentEntries.filter((x) => !x.isDir).map((x) => x.path));
              }
            }}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg hover:bg-slate-100 dark:hover:bg-slate-800 font-semibold disabled:opacity-40"
          >
            <Eye className="w-3.5 h-3.5 text-brand" />
            {t.explorer.quickLookBtn}
          </button>
          <button
            type="button"
            disabled={currentSelected.length === 0}
            onClick={() => {
              if (currentSelected.length === 1) {
                const entry = currentEntries.find((x) => x.path === currentSelected[0]);
                if (entry) {
                  setRenameTarget(entry);
                  setRenameValue(entry.name);
                }
              } else if (currentSelected.length > 1) {
                setBatchRenameOpen(true);
              }
            }}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg hover:bg-slate-100 dark:hover:bg-slate-800 font-semibold disabled:opacity-40"
          >
            <Edit3 className="w-3.5 h-3.5 text-sky-600" />
            {currentSelected.length > 1 ? t.explorer.batchRename : t.explorer.rename}
          </button>
          {dualPane && (
            <>
              <button
                type="button"
                disabled={currentSelected.length === 0}
                onClick={() => void handleTransferToOtherPane('copy')}
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg hover:bg-slate-100 dark:hover:bg-slate-800 font-semibold disabled:opacity-40"
              >
                <Copy className="w-3.5 h-3.5" />
                {t.explorer.copyToOther}
              </button>
              <button
                type="button"
                disabled={currentSelected.length === 0}
                onClick={() => void handleTransferToOtherPane('move')}
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg hover:bg-slate-100 dark:hover:bg-slate-800 font-semibold disabled:opacity-40"
              >
                <MoveRight className="w-3.5 h-3.5" />
                {t.explorer.moveToOther}
              </button>
              <button
                type="button"
                disabled={!leftListing?.path || !rightListing?.path}
                onClick={() => setDiffOpen(true)}
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg hover:bg-slate-100 dark:hover:bg-slate-800 font-semibold text-brand disabled:opacity-40"
              >
                <SplitSquareHorizontal className="w-3.5 h-3.5" />
                {t.explorer.compareFolders}
              </button>
            </>
          )}
          {clipboard && (
            <button
              type="button"
              onClick={() => void handlePasteClipboard()}
              className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-teal-50 dark:bg-teal-950/60 border border-teal-200 dark:border-teal-800 text-teal-700 dark:text-teal-300 font-semibold"
            >
              <ClipboardCopy className="w-3.5 h-3.5" />
              {t.explorer.paste} ({clipboard.paths.length})
            </button>
          )}
          <button
            type="button"
            disabled={currentSelected.length === 0 || hasProtectedSelection}
            onClick={() => void handleTrashSelected()}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg hover:bg-red-50 dark:hover:bg-red-950/40 text-red-600 font-semibold disabled:opacity-40"
          >
            <Trash2 className="w-3.5 h-3.5" />
            {t.common.deleteSafe}
          </button>

          {/* Document Studio Handoff Dropdown */}
          <div className="relative ml-auto">
            <button
              type="button"
              disabled={currentSelected.length === 0}
              onClick={() => setDocMenuOpen((v) => !v)}
              className="inline-flex items-center gap-1.5 px-3 py-1 rounded-lg bg-slate-900 dark:bg-slate-100 text-white dark:text-slate-900 font-bold disabled:opacity-40"
            >
              <Send className="w-3.5 h-3.5" />
              {t.explorer.docStudioMenu}
              {docStudioInfo.installed && <span className="text-[10px] opacity-75">({docStudioInfo.editionLabel})</span>}
            </button>
            {docMenuOpen && currentSelected.length > 0 && (
              <div
                onMouseLeave={() => setDocMenuOpen(false)}
                className="absolute right-0 mt-1 w-56 rounded-xl border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 shadow-xl py-1 z-30"
              >
                {([
                  ['open', t.explorer.docStudioOpen],
                  ['print', t.explorer.docStudioPrint],
                  ['merge', t.explorer.docStudioMerge],
                  ['to-pdf', t.explorer.docStudioToPdf],
                ] as const).map(([act, lbl]) => (
                  <button
                    key={act}
                    type="button"
                    onClick={() => {
                      setDocMenuOpen(false);
                      void sendToDocumentStudio(act, currentSelected);
                    }}
                    className="w-full text-left px-3 py-2 text-xs font-semibold hover:bg-slate-100 dark:hover:bg-slate-800"
                  >
                    {lbl}
                  </button>
                ))}
              </div>
            )}
          </div>
        </div>

        {/* External OS Drag & Drop Banner */}
        {externalDragHover && (
          <div className="px-3 py-2 rounded-xl border-2 border-dashed border-brand bg-brand-soft text-brand text-xs font-bold text-center">
            {t.explorer.dropExternalHint}
          </div>
        )}

        {/* Single or Dual Panes */}
        <div className="flex-1 min-h-0 flex gap-3">
          {renderPane('left')}
          {dualPane && renderPane('right')}
        </div>
      </div>

      {/* New Folder Dialog */}
      {newFolderModal && (
        <div className="fixed inset-0 z-50 bg-slate-950/60 flex items-center justify-center p-4" onClick={() => setNewFolderModal(null)}>
          <div className="w-full max-w-sm rounded-2xl bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 p-4 space-y-3" onClick={(e) => e.stopPropagation()}>
            <h4 className="text-sm font-bold">{t.explorer.newFolderPrompt}</h4>
            <input
              type="text"
              autoFocus
              value={newFolderName}
              onChange={(e) => setNewFolderName(e.target.value)}
              onKeyDown={(e) => e.key === 'Enter' && void handleCreateFolderSubmit()}
              className="w-full rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-3 py-2 text-xs"
            />
            <div className="flex justify-end gap-2">
              <button type="button" onClick={() => setNewFolderModal(null)} className="px-3 py-1.5 rounded-xl border text-xs">
                {t.common.cancel}
              </button>
              <button type="button" onClick={() => void handleCreateFolderSubmit()} className="px-4 py-1.5 rounded-xl bg-brand text-white text-xs font-bold">
                {t.common.apply}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Single Rename Dialog */}
      {renameTarget && (
        <div className="fixed inset-0 z-50 bg-slate-950/60 flex items-center justify-center p-4" onClick={() => setRenameTarget(null)}>
          <div className="w-full max-w-sm rounded-2xl bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 p-4 space-y-3" onClick={(e) => e.stopPropagation()}>
            <h4 className="text-sm font-bold">{t.explorer.rename}</h4>
            <input
              type="text"
              autoFocus
              value={renameValue}
              onChange={(e) => setRenameValue(e.target.value)}
              onKeyDown={(e) => e.key === 'Enter' && void handleSingleRenameSubmit()}
              className="w-full rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-3 py-2 text-xs"
            />
            <div className="flex justify-end gap-2">
              <button type="button" onClick={() => setRenameTarget(null)} className="px-3 py-1.5 rounded-xl border text-xs">
                {t.common.cancel}
              </button>
              <button type="button" onClick={() => void handleSingleRenameSubmit()} className="px-4 py-1.5 rounded-xl bg-brand text-white text-xs font-bold">
                {t.common.apply}
              </button>
            </div>
          </div>
        </div>
      )}

      {diffOpen && leftListing?.path && rightListing?.path && (
        <FolderDiffModal
          leftDir={leftListing.path}
          rightDir={rightListing.path}
          onClose={() => setDiffOpen(false)}
          onSynced={refreshActive}
        />
      )}

      {batchRenameOpen && currentSelected.length > 1 && (
        <BatchRenameModal
          paths={currentSelected}
          onClose={() => setBatchRenameOpen(false)}
          onApplied={refreshActive}
        />
      )}

      {/* Right-Click Context Menu */}
      {contextMenu && (
        <div
          style={{ left: Math.max(8, contextMenu.x), top: Math.max(8, contextMenu.y) }}
          onClick={(e) => e.stopPropagation()}
          className="fixed z-50 w-56 rounded-xl border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 shadow-2xl py-1.5 text-xs"
        >
          <button
            type="button"
            onClick={() => {
              const { entry, pane } = contextMenu;
              setContextMenu(null);
              if (entry.isDir) void loadPane(pane, entry.path, pane === 'left');
              else void tauriApi.openItem(entry.path);
            }}
            className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800 font-semibold text-left"
          >
            <FolderOpen className="w-3.5 h-3.5 text-brand" />
            {t.common.open}
          </button>
          {!contextMenu.entry.isDir && (
            <button
              type="button"
              onClick={() => {
                const { entry, pane } = contextMenu;
                const list = (pane === 'left' ? leftEntries : rightEntries).filter((x) => !x.isDir).map((x) => x.path);
                setContextMenu(null);
                openQuickLook(entry.path, list);
              }}
              className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800 font-semibold text-left"
            >
              <Eye className="w-3.5 h-3.5 text-brand" />
              {t.explorer.quickLookBtn}
            </button>
          )}
          <button
            type="button"
            onClick={() => {
              const { entry } = contextMenu;
              setContextMenu(null);
              void tauriApi.revealInExplorer(entry.path);
            }}
            className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800 text-left"
          >
            <FolderOpen className="w-3.5 h-3.5" />
            {t.common.reveal}
          </button>
          <div className="my-1 border-t border-slate-100 dark:border-slate-800" />
          <button
            type="button"
            onClick={() => {
              const { entry, targetPaths } = contextMenu;
              setContextMenu(null);
              if (targetPaths.length > 1) setBatchRenameOpen(true);
              else {
                setRenameTarget(entry);
                setRenameValue(entry.name);
              }
            }}
            className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800 text-left"
          >
            <Edit3 className="w-3.5 h-3.5 text-sky-600" />
            {contextMenu.targetPaths.length > 1 ? t.explorer.batchRename : t.explorer.rename}
          </button>
          {dualPane && (
            <>
              <button
                type="button"
                onClick={() => {
                  setContextMenu(null);
                  void handleTransferToOtherPane('copy');
                }}
                className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800 text-left"
              >
                <Copy className="w-3.5 h-3.5" />
                {t.explorer.copyToOther}
              </button>
              <button
                type="button"
                onClick={() => {
                  setContextMenu(null);
                  void handleTransferToOtherPane('move');
                }}
                className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800 text-left"
              >
                <MoveRight className="w-3.5 h-3.5" />
                {t.explorer.moveToOther}
              </button>
            </>
          )}
          <button
            type="button"
            onClick={() => {
              const { targetPaths } = contextMenu;
              setContextMenu(null);
              setClipboard({ mode: 'copy', paths: targetPaths });
              notify('info', t.explorer.copyClipboard);
            }}
            className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800 text-left"
          >
            <Copy className="w-3.5 h-3.5" />
            {t.explorer.copyClipboard}
          </button>
          <button
            type="button"
            onClick={() => {
              const { targetPaths } = contextMenu;
              setContextMenu(null);
              setClipboard({ mode: 'cut', paths: targetPaths });
              notify('info', t.explorer.cutClipboard);
            }}
            className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800 text-left"
          >
            <MoveRight className="w-3.5 h-3.5" />
            {t.explorer.cutClipboard}
          </button>
          <button
            type="button"
            onClick={() => {
              const { targetPaths } = contextMenu;
              setContextMenu(null);
              void handleCreateZip(targetPaths);
            }}
            className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800 text-left"
          >
            <Archive className="w-3.5 h-3.5 text-amber-500" />
            {t.explorer.zipCreate}
          </button>
          <button
            type="button"
            onClick={() => {
              const { targetPaths } = contextMenu;
              setContextMenu(null);
              openArchiveCreator(targetPaths);
            }}
            className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800 text-left font-semibold"
          >
            <Archive className="w-3.5 h-3.5 text-brand" />
            {t.explorer.createAdvancedArchive}
          </button>
          {contextMenu.targetPaths.length === 1 && isExtractableArchive(contextMenu.entry.name) && (
            <>
              <button
                type="button"
                onClick={() => {
                  const { entry } = contextMenu;
                  setContextMenu(null);
                  openInArchiveStudio(entry.path);
                }}
                className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800 text-left font-semibold"
              >
                <Archive className="w-3.5 h-3.5 text-brand" />
                {t.explorer.openInArchiveStudio}
              </button>
              <button
                type="button"
                onClick={() => {
                  const { entry } = contextMenu;
                  setContextMenu(null);
                  void handleExtractArchive(entry.path);
                }}
                className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800 text-left"
              >
                <ArchiveRestore className="w-3.5 h-3.5 text-amber-600" />
                {t.explorer.extractArchive}
              </button>
            </>
          )}
          <div className="my-1 border-t border-slate-100 dark:border-slate-800" />
          <button
            type="button"
            onClick={() => {
              const { entry } = contextMenu;
              setContextMenu(null);
              void handleCopyPath(entry.path);
            }}
            className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800 text-left"
          >
            <ClipboardCopy className="w-3.5 h-3.5" />
            {t.explorer.copyPath}
          </button>
          {contextMenu.targetPaths.length === 1 && !contextMenu.entry.isDir && (
            <>
              <button
                type="button"
                onClick={() => {
                  const { entry } = contextMenu;
                  setContextMenu(null);
                  void handleCopyHash(entry.path);
                }}
                className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800 text-left"
              >
                <Hash className="w-3.5 h-3.5" />
                {t.explorer.copyHash}
              </button>
              <button
                type="button"
                onClick={() => {
                  const { entry } = contextMenu;
                  setContextMenu(null);
                  openLockInspector(entry.path);
                }}
                className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800 text-left"
              >
                <Lock className="w-3.5 h-3.5 text-amber-600" />
                {t.explorer.findLocks}
              </button>
            </>
          )}
          {docStudioInfo.installed && (
            <>
              <div className="my-1 border-t border-slate-100 dark:border-slate-800" />
              <button
                type="button"
                onClick={() => {
                  const { targetPaths } = contextMenu;
                  setContextMenu(null);
                  void sendToDocumentStudio('open', targetPaths);
                }}
                className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800 text-left font-semibold"
              >
                <Send className="w-3.5 h-3.5 text-brand" />
                {t.explorer.docStudioOpen}
              </button>
              <button
                type="button"
                onClick={() => {
                  const { targetPaths } = contextMenu;
                  setContextMenu(null);
                  void sendToDocumentStudio('print', targetPaths);
                }}
                className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800 text-left"
              >
                <Send className="w-3.5 h-3.5" />
                {t.explorer.docStudioPrint}
              </button>
            </>
          )}
          {!contextMenu.entry.protected && (
            <>
              <div className="my-1 border-t border-slate-100 dark:border-slate-800" />
              <button
                type="button"
                onClick={() => {
                  const { targetPaths } = contextMenu;
                  setContextMenu(null);
                  void handleTrashSelected(targetPaths);
                }}
                className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-red-50 dark:hover:bg-red-950/40 text-red-600 font-semibold text-left"
              >
                <Trash2 className="w-3.5 h-3.5" />
                {t.common.deleteSafe}
              </button>
            </>
          )}
        </div>
      )}
    </div>
  );
};
