import React, { useCallback, useEffect, useState } from 'react';
import { ChevronDown, ChevronUp, Copy, Eye, FileX2, FolderOpen, FolderPlus, Layers, RefreshCw, Sparkles, Trash2, X } from 'lucide-react';
import { tauriApi } from '../api/tauri';
import { useApp } from '../context/AppContext';
import type {
  CleanerCategory,
  DuplicateScanResult,
  EmptyFolderItem,
  RecycleBinInfo,
  TaskProgressPayload,
  ZeroByteFileItem,
} from '../types';
import { formatBytes, formatDateMs, formatDuration } from '../utils/format';

type CleanerTab = 'system' | 'duplicates' | 'empty' | 'zeroByte';

export const CleanerView: React.FC = () => {
  const { t, lang, quickAccess, showHidden, openQuickLook, notify } = useApp();
  const [tab, setTab] = useState<CleanerTab>('system');
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState<TaskProgressPayload | null>(null);

  // System categories & Recycle Bin
  const [categories, setCategories] = useState<CleanerCategory[]>([]);
  const [selectedPaths, setSelectedPaths] = useState<string[]>([]);
  const [expandedCats, setExpandedCats] = useState<Record<string, boolean>>({});
  const [recycleInfo, setRecycleInfo] = useState<RecycleBinInfo | null>(null);
  const [confirmEmptyRecycle, setConfirmEmptyRecycle] = useState(false);

  // Duplicates
  const [dupRoots, setDupRoots] = useState<string[]>([]);
  const [dupMinKb, setDupMinKb] = useState('10');
  const [dupResult, setDupResult] = useState<DuplicateScanResult | null>(null);
  const [selectedDupPaths, setSelectedDupPaths] = useState<string[]>([]);

  // Empty folders & 0-byte files
  const [emptyRoot, setEmptyRoot] = useState('');
  const [emptyFolders, setEmptyFolders] = useState<EmptyFolderItem[]>([]);
  const [selectedEmptyPaths, setSelectedEmptyPaths] = useState<string[]>([]);
  const [zeroRoot, setZeroRoot] = useState('');
  const [zeroFiles, setZeroFiles] = useState<ZeroByteFileItem[]>([]);
  const [selectedZeroPaths, setSelectedZeroPaths] = useState<string[]>([]);

  useEffect(() => {
    if (dupRoots.length === 0 && quickAccess.length > 0) {
      const docs = quickAccess.find((q) => q.id === 'documents') || quickAccess[0];
      if (docs) {
        setDupRoots([docs.path]);
        setEmptyRoot(docs.path);
        setZeroRoot(docs.path);
      }
    }
  }, [quickAccess, dupRoots.length]);

  const loadRecycleInfo = useCallback(async () => {
    try {
      const info = await tauriApi.getRecycleBinInfo();
      setRecycleInfo(info);
    } catch {
      // ignore if unavailable
    }
  }, []);

  useEffect(() => {
    void loadRecycleInfo();
  }, [loadRecycleInfo]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void tauriApi.onProgress((p) => {
      if (p.task === 'duplicates') setProgress(p);
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  const catLabel = (id: string) => {
    if (id === 'user_temp') return t.cleaner.catUserTemp;
    if (id === 'browser_cache') return t.cleaner.catBrowserCache;
    if (id === 'dev_caches') return t.cleaner.catDevCaches;
    if (id === 'crash_dumps') return t.cleaner.catCrashDumps;
    if (id === 'old_installers') return t.cleaner.catOldInstallers;
    return id;
  };

  const handleScanSystem = async () => {
    setBusy(true);
    try {
      const res = await tauriApi.scanCleanerCategories();
      setCategories(res);
      const defaultSelected = res
        .filter((c) => c.risk === 'safe')
        .flatMap((c) => c.allPaths);
      setSelectedPaths(defaultSelected);
      void loadRecycleInfo();
    } catch (err: any) {
      notify('error', err?.message || String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleCleanSystem = async () => {
    if (selectedPaths.length === 0) return;
    setBusy(true);
    try {
      const res = await tauriApi.executeCleanup(selectedPaths, true);
      notify('success', t.cleaner.cleanedSummary.replace('{count}', String(res.deletedCount)).replace('{size}', formatBytes(res.freedBytes)));
      if (res.failed.length > 0) notify('info', `${res.failed.length} atlandı (kilitli/kullanımda)`);
      await handleScanSystem();
    } catch (err: any) {
      notify('error', err?.message || String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleEmptyRecycleBin = async () => {
    if (!confirmEmptyRecycle) {
      setConfirmEmptyRecycle(true);
      return;
    }
    setBusy(true);
    setConfirmEmptyRecycle(false);
    try {
      const res = await tauriApi.emptyRecycleBin(true);
      notify('success', `${res.deletedCount} → ${formatBytes(res.freedBytes)}`);
      await loadRecycleInfo();
    } catch (err: any) {
      notify('error', err?.message || String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleScanZeroByte = async () => {
    if (!zeroRoot) return;
    setBusy(true);
    try {
      const res = await tauriApi.scanZeroByteFiles(zeroRoot);
      setZeroFiles(res);
      setSelectedZeroPaths(res.map((x) => x.path));
    } catch (err: any) {
      notify('error', err?.message || String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleTrashZeroByte = async () => {
    if (selectedZeroPaths.length === 0) return;
    setBusy(true);
    try {
      const res = await tauriApi.executeCleanup(selectedZeroPaths, true);
      notify('success', t.cleaner.cleanedSummary.replace('{count}', String(res.deletedCount)).replace('{size}', formatBytes(res.freedBytes)));
      await handleScanZeroByte();
    } catch (err: any) {
      notify('error', err?.message || String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleScanDuplicates = async () => {
    if (dupRoots.length === 0) return;
    setBusy(true);
    setProgress(null);
    setSelectedDupPaths([]);
    try {
      const minBytes = Math.max(1, Math.round((Number(dupMinKb) || 1) * 1024));
      const res = await tauriApi.scanDuplicates(dupRoots, minBytes, showHidden);
      setDupResult(res);
    } catch (err: any) {
      notify('error', err?.message || String(err));
    } finally {
      setBusy(false);
    }
  };

  const applyDupPreset = (mode: 'oldest' | 'newest' | 'shortest') => {
    if (!dupResult) return;
    const picked: string[] = [];
    for (const g of dupResult.groups) {
      if (g.files.length < 2) continue;
      let keepIdx = 0;
      if (mode === 'oldest') {
        keepIdx = g.files.reduce((best, cur, i, arr) => (cur.modifiedMs < arr[best].modifiedMs ? i : best), 0);
      } else if (mode === 'newest') {
        keepIdx = g.files.reduce((best, cur, i, arr) => (cur.modifiedMs > arr[best].modifiedMs ? i : best), 0);
      } else {
        keepIdx = g.files.reduce((best, cur, i, arr) => (cur.path.length < arr[best].path.length ? i : best), 0);
      }
      g.files.forEach((f, idx) => {
        if (idx !== keepIdx) picked.push(f.path);
      });
    }
    setSelectedDupPaths(picked);
  };

  const handleTrashDuplicates = async () => {
    if (selectedDupPaths.length === 0) return;
    setBusy(true);
    try {
      const res = await tauriApi.executeCleanup(selectedDupPaths, true);
      notify('success', t.cleaner.cleanedSummary.replace('{count}', String(res.deletedCount)).replace('{size}', formatBytes(res.freedBytes)));
      await handleScanDuplicates();
    } catch (err: any) {
      notify('error', err?.message || String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleScanEmpty = async () => {
    if (!emptyRoot) return;
    setBusy(true);
    try {
      const res = await tauriApi.scanEmptyFolders(emptyRoot);
      setEmptyFolders(res);
      setSelectedEmptyPaths(res.map((x) => x.path));
    } catch (err: any) {
      notify('error', err?.message || String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleTrashEmpty = async () => {
    if (selectedEmptyPaths.length === 0) return;
    setBusy(true);
    try {
      const res = await tauriApi.executeCleanup(selectedEmptyPaths, true);
      notify('success', t.cleaner.cleanedSummary.replace('{count}', String(res.deletedCount)).replace('{size}', formatBytes(res.freedBytes)));
      await handleScanEmpty();
    } catch (err: any) {
      notify('error', err?.message || String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="h-full flex flex-col p-5 gap-4 overflow-hidden max-w-7xl mx-auto">
      <div>
        <h2 className="text-xl font-extrabold text-slate-900 dark:text-white flex items-center gap-2">
          <Sparkles className="w-5 h-5 text-brand" />
          {t.cleaner.title}
        </h2>
        <p className="text-xs text-slate-500 mt-0.5">{t.cleaner.subtitle}</p>
      </div>

      <div className="inline-flex self-start rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-1 text-xs font-bold gap-1">
        {([
          ['system', t.cleaner.tabSystem],
          ['duplicates', t.cleaner.tabDuplicates],
          ['empty', t.cleaner.tabEmpty],
          ['zeroByte', t.cleaner.tabZeroByte],
        ] as Array<[CleanerTab, string]>).map(([id, lbl]) => (
          <button
            key={id}
            type="button"
            onClick={() => setTab(id)}
            className={`px-3.5 py-1.5 rounded-lg transition-colors ${
              tab === id ? 'bg-brand text-white' : 'text-slate-600 dark:text-slate-300 hover:bg-slate-100 dark:hover:bg-slate-800'
            }`}
          >
            {lbl}
          </button>
        ))}
      </div>

      {tab === 'system' && (
        <div className="flex-1 min-h-0 flex flex-col gap-3 overflow-auto">
          {recycleInfo?.supported && (
            <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 px-4 py-3 flex flex-wrap items-center justify-between gap-2 text-xs">
              <div className="flex items-center gap-2.5">
                <Trash2 className="w-4 h-4 text-slate-500" />
                <span className="font-bold">{t.cleaner.recycleBinTitle}:</span>
                <span className="font-mono text-brand font-bold">
                  {t.cleaner.recycleBinStats
                    .replace('{count}', recycleInfo.itemCount.toLocaleString())
                    .replace('{size}', formatBytes(recycleInfo.totalBytes))}
                </span>
              </div>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={() => void loadRecycleInfo()}
                  className="p-1.5 rounded-lg border border-slate-200 dark:border-slate-700 hover:bg-slate-100 dark:hover:bg-slate-800"
                >
                  <RefreshCw className="w-3.5 h-3.5" />
                </button>
                <button
                  type="button"
                  disabled={busy || recycleInfo.itemCount === 0}
                  onMouseLeave={() => setConfirmEmptyRecycle(false)}
                  onClick={() => void handleEmptyRecycleBin()}
                  className={`px-3 py-1.5 rounded-xl text-xs font-bold disabled:opacity-45 ${
                    confirmEmptyRecycle
                      ? 'bg-red-700 text-white'
                      : 'border border-red-200 dark:border-red-900 text-red-600 hover:bg-red-50 dark:hover:bg-red-950/40'
                  }`}
                >
                  {confirmEmptyRecycle
                    ? t.cleaner.emptyRecycleConfirm.replace('{count}', String(recycleInfo.itemCount))
                    : t.cleaner.emptyRecycleBtn}
                </button>
              </div>
            </div>
          )}

          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={busy}
              onClick={() => void handleScanSystem()}
              className="px-4 py-2 rounded-xl bg-brand hover:bg-brand-hover disabled:opacity-50 text-white text-xs font-bold"
            >
              {t.cleaner.scanSystemBtn}
            </button>
            <button
              type="button"
              disabled={busy || selectedPaths.length === 0}
              onClick={() => void handleCleanSystem()}
              className="inline-flex items-center gap-1.5 px-4 py-2 rounded-xl bg-red-600 hover:bg-red-700 disabled:opacity-45 text-white text-xs font-bold"
            >
              <Trash2 className="w-3.5 h-3.5" />
              {t.cleaner.cleanSelectedBtn} ({selectedPaths.length})
            </button>
          </div>

          <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
            {categories.map((cat) => {
              const catPathSet = new Set(cat.allPaths);
              const selectedInCat = selectedPaths.filter((p) => catPathSet.has(p)).length;
              const checked = cat.allPaths.length > 0 && selectedInCat === cat.allPaths.length;
              const isExpanded = Boolean(expandedCats[cat.id]);
              return (
                <div key={cat.id} className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 space-y-2">
                  <div className="flex items-start justify-between gap-2">
                    <label className="inline-flex items-start gap-2 cursor-pointer">
                      <input
                        type="checkbox"
                        checked={checked}
                        onChange={(e) =>
                          setSelectedPaths((prev) =>
                            e.target.checked
                              ? Array.from(new Set([...prev, ...cat.allPaths]))
                              : prev.filter((x) => !catPathSet.has(x))
                          )
                        }
                        className="mt-1 accent-brand"
                      />
                      <div>
                        <div className="text-xs font-bold text-slate-900 dark:text-white">{catLabel(cat.id)}</div>
                        <div className="text-[11px] text-slate-500">
                          {selectedInCat}/{cat.itemCount} {t.common.files} · <span className="font-mono font-bold text-brand">{formatBytes(cat.totalBytes)}</span>
                        </div>
                      </div>
                    </label>
                    <span
                      className={`px-2 py-0.5 rounded-full text-[10px] font-bold shrink-0 ${
                        cat.risk === 'safe'
                          ? 'bg-emerald-100 dark:bg-emerald-950 text-emerald-700 dark:text-emerald-300'
                          : 'bg-amber-100 dark:bg-amber-950 text-amber-800 dark:text-amber-300'
                      }`}
                    >
                      {cat.risk === 'safe' ? t.cleaner.safeBadge : t.cleaner.reviewBadge}
                    </span>
                  </div>
                  {cat.items.length > 0 && (
                    <div className="border-t border-slate-100 dark:border-slate-800 pt-2 space-y-1">
                      <button
                        type="button"
                        onClick={() => setExpandedCats((prev) => ({ ...prev, [cat.id]: !prev[cat.id] }))}
                        className="inline-flex items-center gap-1 text-[11px] font-bold text-brand hover:underline"
                      >
                        {isExpanded ? <ChevronUp className="w-3 h-3" /> : <ChevronDown className="w-3 h-3" />}
                        {isExpanded
                          ? t.cleaner.hideItems
                          : t.cleaner.expandItems.replace('{count}', String(cat.items.length))}
                      </button>
                      <div className={`${isExpanded ? 'max-h-56' : 'max-h-24'} overflow-auto text-[11px] font-mono text-slate-500 space-y-1`}>
                        {(isExpanded ? cat.items : cat.items.slice(0, 5)).map((it) => {
                          const itemChecked = selectedPaths.includes(it.path);
                          return (
                            <label key={it.path} className="flex items-center justify-between gap-2 cursor-pointer hover:text-slate-800 dark:hover:text-slate-200">
                              <span className="inline-flex items-center gap-1.5 min-w-0">
                                <input
                                  type="checkbox"
                                  checked={itemChecked}
                                  onChange={(e) =>
                                    setSelectedPaths((prev) =>
                                      e.target.checked ? [...prev, it.path] : prev.filter((x) => x !== it.path)
                                    )
                                  }
                                  className="accent-brand"
                                />
                                <span className="truncate">{it.name}</span>
                              </span>
                              <span className="shrink-0">{formatBytes(it.size)}</span>
                            </label>
                          );
                        })}
                      </div>
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </div>
      )}

      {tab === 'duplicates' && (
        <div className="flex-1 min-h-0 flex flex-col gap-3 overflow-hidden">
          <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 space-y-3">
            <div className="flex flex-wrap items-center gap-2">
              {dupRoots.map((r) => (
                <span key={r} className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-slate-100 dark:bg-slate-800 text-xs font-mono">
                  {r}
                  <button type="button" onClick={() => setDupRoots((prev) => prev.filter((x) => x !== r))}>
                    <X className="w-3 h-3" />
                  </button>
                </span>
              ))}
              <button
                type="button"
                onClick={async () => {
                  const picked = await tauriApi.pickFolders(t.search.addRoot);
                  if (picked.length > 0) setDupRoots((prev) => Array.from(new Set([...prev, ...picked])));
                }}
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg border border-slate-200 dark:border-slate-700 text-xs font-semibold"
              >
                <FolderPlus className="w-3.5 h-3.5 text-brand" />
                {t.search.addRoot}
              </button>
              <div className="flex items-center gap-1.5 ml-auto text-xs">
                <span className="text-slate-500">{t.cleaner.dupMinSize} (KB):</span>
                <input
                  type="number"
                  min={1}
                  value={dupMinKb}
                  onChange={(e) => setDupMinKb(e.target.value)}
                  className="w-20 rounded-lg border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-2 py-1"
                />
                {busy ? (
                  <button type="button" onClick={() => void tauriApi.cancelActiveTask()} className="px-4 py-1.5 rounded-xl bg-red-600 text-white font-bold">
                    {t.common.cancel}
                  </button>
                ) : (
                  <button type="button" disabled={dupRoots.length === 0} onClick={() => void handleScanDuplicates()} className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-xl bg-brand hover:bg-brand-hover text-white font-bold">
                    <Copy className="w-3.5 h-3.5" />
                    {t.cleaner.dupScanBtn}
                  </button>
                )}
              </div>
            </div>

            {busy && progress && (
              <div className="text-xs font-mono text-brand">{progress.scanned} tarandı · {progress.detail}</div>
            )}

            {dupResult && (
              <div className="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-slate-100 dark:border-slate-800 text-xs">
                <div className="flex items-center gap-3">
                  <span className="font-bold text-brand">
                    {t.cleaner.reclaimable}: {formatBytes(dupResult.totalReclaimableBytes)}
                  </span>
                  <span className="text-slate-500">
                    {t.cleaner.dupGroups.replace('{groups}', String(dupResult.totalGroups)).replace('{files}', String(dupResult.totalDuplicateFiles))}
                  </span>
                  <span className="font-mono text-slate-500">{formatDuration(dupResult.elapsedMs, lang)}</span>
                </div>
                <div className="flex flex-wrap items-center gap-1.5">
                  <button type="button" onClick={() => applyDupPreset('oldest')} className="px-2.5 py-1 rounded-lg border border-slate-200 dark:border-slate-700 font-semibold hover:bg-slate-50 dark:hover:bg-slate-800">
                    {t.cleaner.keepOldest}
                  </button>
                  <button type="button" onClick={() => applyDupPreset('newest')} className="px-2.5 py-1 rounded-lg border border-slate-200 dark:border-slate-700 font-semibold hover:bg-slate-50 dark:hover:bg-slate-800">
                    {t.cleaner.keepNewest}
                  </button>
                  <button type="button" onClick={() => applyDupPreset('shortest')} className="px-2.5 py-1 rounded-lg border border-slate-200 dark:border-slate-700 font-semibold hover:bg-slate-50 dark:hover:bg-slate-800">
                    {t.cleaner.keepShortest}
                  </button>
                  <button
                    type="button"
                    disabled={selectedDupPaths.length === 0 || busy}
                    onClick={() => void handleTrashDuplicates()}
                    className="inline-flex items-center gap-1 px-3 py-1 rounded-lg bg-red-600 hover:bg-red-700 disabled:opacity-40 text-white font-bold"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                    {t.cleaner.cleanSelectedBtn} ({selectedDupPaths.length})
                  </button>
                </div>
              </div>
            )}
          </div>

          <div className="flex-1 min-h-0 overflow-auto space-y-2">
            {(dupResult?.groups || []).map((g) => (
              <div key={g.hash} className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-3 space-y-1.5 text-xs">
                <div className="flex items-center justify-between text-[11px] font-mono text-slate-500">
                  <span>BLAKE3: {g.hash.slice(0, 16)}… · {formatBytes(g.size)}</span>
                  <span className="text-brand font-bold">+{formatBytes(g.reclaimableBytes)}</span>
                </div>
                {g.files.map((f) => {
                  const isSel = selectedDupPaths.includes(f.path);
                  return (
                    <div key={f.path} className="flex items-center justify-between gap-2 py-1 border-t border-slate-100 dark:border-slate-800">
                      <label className="inline-flex items-center gap-2 min-w-0 cursor-pointer flex-1">
                        <input
                          type="checkbox"
                          checked={isSel}
                          onChange={(e) =>
                            setSelectedDupPaths((prev) =>
                              e.target.checked ? [...prev, f.path] : prev.filter((x) => x !== f.path)
                            )
                          }
                          className="accent-red-600"
                        />
                        <span className="font-semibold truncate">{f.name}</span>
                        <span className="text-[11px] font-mono text-slate-400 truncate">{f.parent}</span>
                      </label>
                      <div className="flex items-center gap-1.5 shrink-0">
                        <span className="text-[11px] font-mono text-slate-400">{formatDateMs(f.modifiedMs)}</span>
                        <button type="button" onClick={() => openQuickLook(f.path, g.files.map((x) => x.path))} className="p-1 rounded hover:bg-slate-100 dark:hover:bg-slate-800">
                          <Eye className="w-3.5 h-3.5 text-brand" />
                        </button>
                        <button type="button" onClick={() => void tauriApi.revealInExplorer(f.path)} className="p-1 rounded hover:bg-slate-100 dark:hover:bg-slate-800">
                          <FolderOpen className="w-3.5 h-3.5" />
                        </button>
                      </div>
                    </div>
                  );
                })}
              </div>
            ))}
          </div>
        </div>
      )}

      {tab === 'empty' && (
        <div className="flex-1 min-h-0 flex flex-col gap-3 overflow-hidden">
          <div className="flex flex-wrap items-center gap-2">
            <input
              type="text"
              value={emptyRoot}
              onChange={(e) => setEmptyRoot(e.target.value)}
              className="w-80 rounded-xl border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 px-3 py-1.5 text-xs font-mono"
            />
            <button
              type="button"
              onClick={async () => {
                const p = await tauriApi.pickFolder(t.common.selectFolder);
                if (p) setEmptyRoot(p);
              }}
              className="px-3 py-1.5 rounded-xl border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 text-xs font-semibold"
            >
              {t.common.selectFolder}
            </button>
            <button
              type="button"
              disabled={!emptyRoot || busy}
              onClick={() => void handleScanEmpty()}
              className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-xl bg-brand hover:bg-brand-hover text-white text-xs font-bold"
            >
              <Layers className="w-3.5 h-3.5" />
              {t.cleaner.emptyScanBtn}
            </button>
            {emptyFolders.length > 0 && (
              <button
                type="button"
                disabled={selectedEmptyPaths.length === 0 || busy}
                onClick={() => void handleTrashEmpty()}
                className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-xl bg-red-600 text-white text-xs font-bold ml-auto"
              >
                <Trash2 className="w-3.5 h-3.5" />
                {t.cleaner.cleanSelectedBtn} ({selectedEmptyPaths.length})
              </button>
            )}
          </div>

          <div className="text-xs font-bold text-slate-600 dark:text-slate-300">
            {t.cleaner.emptyCount.replace('{count}', String(emptyFolders.length))}
          </div>

          <div className="flex-1 min-h-0 overflow-auto rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 divide-y divide-slate-100 dark:divide-slate-800">
            {emptyFolders.map((ef) => (
              <label key={ef.path} className="flex items-center gap-2.5 px-4 py-2 text-xs cursor-pointer hover:bg-slate-50 dark:hover:bg-slate-800/40">
                <input
                  type="checkbox"
                  checked={selectedEmptyPaths.includes(ef.path)}
                  onChange={(e) =>
                    setSelectedEmptyPaths((prev) =>
                      e.target.checked ? [...prev, ef.path] : prev.filter((x) => x !== ef.path)
                    )
                  }
                  className="accent-red-600"
                />
                <span className="font-mono text-slate-800 dark:text-slate-200 truncate">{ef.path}</span>
              </label>
            ))}
          </div>
        </div>
      )}

      {tab === 'zeroByte' && (
        <div className="flex-1 min-h-0 flex flex-col gap-3 overflow-hidden">
          <div className="flex flex-wrap items-center gap-2">
            <input
              type="text"
              value={zeroRoot}
              onChange={(e) => setZeroRoot(e.target.value)}
              className="w-80 rounded-xl border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 px-3 py-1.5 text-xs font-mono"
            />
            <button
              type="button"
              onClick={async () => {
                const p = await tauriApi.pickFolder(t.common.selectFolder);
                if (p) setZeroRoot(p);
              }}
              className="px-3 py-1.5 rounded-xl border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 text-xs font-semibold"
            >
              {t.common.selectFolder}
            </button>
            <button
              type="button"
              disabled={!zeroRoot || busy}
              onClick={() => void handleScanZeroByte()}
              className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-xl bg-brand hover:bg-brand-hover text-white text-xs font-bold"
            >
              <FileX2 className="w-3.5 h-3.5" />
              {t.cleaner.zeroByteScanBtn}
            </button>
            {zeroFiles.length > 0 && (
              <button
                type="button"
                disabled={selectedZeroPaths.length === 0 || busy}
                onClick={() => void handleTrashZeroByte()}
                className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-xl bg-red-600 text-white text-xs font-bold ml-auto"
              >
                <Trash2 className="w-3.5 h-3.5" />
                {t.cleaner.cleanSelectedBtn} ({selectedZeroPaths.length})
              </button>
            )}
          </div>

          <div className="text-xs font-bold text-slate-600 dark:text-slate-300">
            {t.cleaner.zeroByteCount.replace('{count}', String(zeroFiles.length))}
          </div>

          <div className="flex-1 min-h-0 overflow-auto rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 divide-y divide-slate-100 dark:divide-slate-800">
            {zeroFiles.map((zf) => (
              <label key={zf.path} className="flex items-center justify-between gap-2.5 px-4 py-2 text-xs cursor-pointer hover:bg-slate-50 dark:hover:bg-slate-800/40">
                <span className="inline-flex items-center gap-2 min-w-0">
                  <input
                    type="checkbox"
                    checked={selectedZeroPaths.includes(zf.path)}
                    onChange={(e) =>
                      setSelectedZeroPaths((prev) =>
                        e.target.checked ? [...prev, zf.path] : prev.filter((x) => x !== zf.path)
                      )
                    }
                    className="accent-red-600"
                  />
                  <span className="font-mono text-slate-800 dark:text-slate-200 truncate">{zf.path}</span>
                </span>
                <span className="text-[11px] font-mono text-slate-400 shrink-0">{formatDateMs(zf.modifiedMs)}</span>
              </label>
            ))}
          </div>
        </div>
      )}
    </div>
  );
};
