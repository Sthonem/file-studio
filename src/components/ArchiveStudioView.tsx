import React, { useCallback, useEffect, useMemo, useState } from 'react';
import {
  Archive,
  ArchiveRestore,
  ArrowUp,
  CheckCircle2,
  ChevronRight,
  Eye,
  File,
  Folder,
  FolderOpen,
  FolderPlus,
  KeyRound,
  Layers,
  Lock,
  Plus,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  Trash2,
  X,
} from 'lucide-react';
import { tauriApi } from '../api/tauri';
import { useApp } from '../context/AppContext';
import type {
  ArchiveCreateResult,
  ArchiveInspectEntry,
  ArchiveInspectResult,
  ArchiveTestResult,
} from '../types';
import { formatBytes } from '../utils/format';

interface DisplayRow {
  key: string; // full normalized archive path (no trailing slash)
  label: string;
  isDir: boolean;
  size: number;
  compressedSize: number;
  encrypted: boolean;
  modified: string | null;
}

export const ArchiveStudioView: React.FC = () => {
  const {
    t,
    notify,
    openQuickLook,
    pendingArchivePath,
    clearPendingArchivePath,
    pendingArchiveCreateSources,
    clearPendingArchiveCreateSources,
  } = useApp();

  const [subTab, setSubTab] = useState<'inspect' | 'create'>('inspect');

  // Inspect & Extract state
  const [archivePath, setArchivePath] = useState('');
  const [inspectPassword, setInspectPassword] = useState('');
  const [inspectResult, setInspectResult] = useState<ArchiveInspectResult | null>(null);
  const [inspectLoading, setInspectLoading] = useState(false);
  const [currentFolder, setCurrentFolder] = useState('');
  const [entryFilter, setEntryFilter] = useState('');
  const [selectedKeys, setSelectedKeys] = useState<string[]>([]);
  const [testResult, setTestResult] = useState<ArchiveTestResult | null>(null);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [convertedPath, setConvertedPath] = useState<string | null>(null);

  // Create state
  const [sources, setSources] = useState<string[]>([]);
  const [createFormat, setCreateFormat] = useState<'zip' | '7z' | 'tar.gz'>('zip');
  const [createLevel, setCreateLevel] = useState<number>(6);
  const [createPassword, setCreatePassword] = useState('');
  const [createPasswordConfirm, setCreatePasswordConfirm] = useState('');
  const [showCreatePassword, setShowCreatePassword] = useState(false);
  const [splitSizeMb, setSplitSizeMb] = useState<number>(0);
  const [destPath, setDestPath] = useState('');
  const [creating, setCreating] = useState(false);
  const [createResult, setCreateResult] = useState<ArchiveCreateResult | null>(null);

  const loadArchive = useCallback(
    async (targetPath: string, pw?: string) => {
      const clean = targetPath.trim();
      if (!clean) return;
      setInspectLoading(true);
      setTestResult(null);
      setConvertedPath(null);
      try {
        const res = await tauriApi.inspectArchiveDetails(clean, pw ?? inspectPassword);
        setArchivePath(clean);
        setInspectResult(res);
        setCurrentFolder('');
        setSelectedKeys([]);
      } catch (err: any) {
        notify('error', err?.message || String(err));
      } finally {
        setInspectLoading(false);
      }
    },
    [inspectPassword, notify]
  );

  useEffect(() => {
    if (pendingArchivePath) {
      const target = pendingArchivePath;
      clearPendingArchivePath();
      setSubTab('inspect');
      void loadArchive(target, '');
    }
  }, [pendingArchivePath, clearPendingArchivePath, loadArchive]);

  useEffect(() => {
    if (pendingArchiveCreateSources && pendingArchiveCreateSources.length > 0) {
      const list = pendingArchiveCreateSources;
      clearPendingArchiveCreateSources();
      setSubTab('create');
      setSources(list);
      setCreateResult(null);
    }
  }, [pendingArchiveCreateSources, clearPendingArchiveCreateSources]);

  const handlePickArchive = async () => {
    const picked = await tauriApi.pickFile(t.archives.pickArchive, [
      'zip',
      '7z',
      'rar',
      'tar',
      'gz',
      'tgz',
      'bz2',
      'tbz2',
      'xz',
      'txz',
      'zst',
      'iso',
      'cab',
      '001',
    ]);
    if (picked) {
      setInspectPassword('');
      void loadArchive(picked, '');
    }
  };

  const displayRows = useMemo<DisplayRow[]>(() => {
    if (!inspectResult) return [];
    const entries: ArchiveInspectEntry[] = inspectResult.entries;
    const q = entryFilter.trim().toLowerCase();

    if (q) {
      return entries
        .filter((e) => e.name.toLowerCase().includes(q))
        .map((e) => ({
          key: e.name,
          label: e.name,
          isDir: e.isDir,
          size: e.size,
          compressedSize: e.compressedSize,
          encrypted: e.encrypted,
          modified: e.modified,
        }));
    }

    const prefix = currentFolder ? `${currentFolder}/` : '';
    const map = new Map<string, DisplayRow>();

    for (const e of entries) {
      if (!e.name) continue;
      if (prefix && !e.name.startsWith(prefix)) continue;
      const rest = prefix ? e.name.slice(prefix.length) : e.name;
      if (!rest) continue;

      const slashIdx = rest.indexOf('/');
      if (slashIdx >= 0) {
        const dirName = rest.slice(0, slashIdx);
        const fullDirKey = prefix ? `${currentFolder}/${dirName}` : dirName;
        const existing = map.get(fullDirKey);
        if (existing) {
          existing.size += e.size;
          existing.compressedSize += e.compressedSize;
          existing.encrypted = existing.encrypted || e.encrypted;
        } else {
          map.set(fullDirKey, {
            key: fullDirKey,
            label: dirName,
            isDir: true,
            size: e.size,
            compressedSize: e.compressedSize,
            encrypted: e.encrypted,
            modified: e.modified,
          });
        }
      } else {
        map.set(e.name, {
          key: e.name,
          label: rest,
          isDir: e.isDir,
          size: e.size,
          compressedSize: e.compressedSize,
          encrypted: e.encrypted,
          modified: e.modified,
        });
      }
    }

    return Array.from(map.values()).sort((a, b) => {
      if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;
      return a.label.localeCompare(b.label, undefined, { numeric: true, sensitivity: 'base' });
    });
  }, [inspectResult, currentFolder, entryFilter]);

  const toggleSelectKey = (key: string) => {
    setSelectedKeys((prev) => (prev.includes(key) ? prev.filter((x) => x !== key) : [...prev, key]));
  };

  const handleExtract = async (selectedOnly: boolean, customDest?: string) => {
    if (!inspectResult) return;
    setBusyAction('extract');
    try {
      const res = await tauriApi.extractArchiveAdvanced({
        archivePath: inspectResult.path,
        destDir: customDest ?? null,
        selectedEntries: selectedOnly && selectedKeys.length > 0 ? selectedKeys : null,
        password: inspectPassword || null,
      });
      notify(
        'success',
        t.archives.extractedSuccess
          .replace('{count}', String(res.extractedFiles))
          .replace('{dir}', res.destDir)
          .replace('{ms}', String(res.elapsedMs))
      );
    } catch (err: any) {
      notify('error', err?.message || String(err));
    } finally {
      setBusyAction(null);
    }
  };

  const handlePickExtractDest = async () => {
    const dir = await tauriApi.pickFolder(t.archives.pickDestExtract);
    if (dir) {
      await handleExtract(selectedKeys.length > 0, dir);
    }
  };

  const handleTestIntegrity = async () => {
    if (!inspectResult) return;
    setBusyAction('test');
    setTestResult(null);
    try {
      const res = await tauriApi.testArchiveIntegrity(inspectResult.path, inspectPassword || null);
      setTestResult(res);
    } catch (err: any) {
      notify('error', err?.message || String(err));
    } finally {
      setBusyAction(null);
    }
  };

  const handleConvert = async (targetFmt: 'zip' | '7z' | 'tar.gz') => {
    if (!inspectResult) return;
    setBusyAction(`convert-${targetFmt}`);
    setConvertedPath(null);
    try {
      const res = await tauriApi.convertArchiveFormat(
        inspectResult.path,
        targetFmt,
        6,
        inspectPassword || null,
        null
      );
      const out = res.outputPaths[0] || '';
      setConvertedPath(out);
      notify('success', t.archives.convertedSuccess.replace('{path}', out));
    } catch (err: any) {
      notify('error', err?.message || String(err));
    } finally {
      setBusyAction(null);
    }
  };

  const handlePreviewEntry = async (entryKey: string) => {
    if (!inspectResult) return;
    setBusyAction(`preview-${entryKey}`);
    try {
      const tempPath = await tauriApi.extractArchiveEntryForPreview(
        inspectResult.path,
        entryKey,
        inspectPassword || null
      );
      openQuickLook(tempPath, []);
    } catch (err: any) {
      notify('error', err?.message || String(err));
    } finally {
      setBusyAction(null);
    }
  };

  const addSourcePaths = (incoming: string[]) => {
    if (incoming.length === 0) return;
    setSources((prev) => {
      const seen = new Set(prev);
      const next = [...prev];
      for (const p of incoming) {
        if (p && !seen.has(p)) {
          seen.add(p);
          next.push(p);
        }
      }
      return next;
    });
  };

  const passwordMismatch =
    createFormat !== 'tar.gz' &&
    createPassword.length > 0 &&
    createPasswordConfirm !== createPassword;

  const handleCreateArchive = async () => {
    if (sources.length === 0 || passwordMismatch) return;
    setCreating(true);
    setCreateResult(null);
    try {
      const res = await tauriApi.createAdvancedArchive({
        sources,
        destPath: destPath.trim(),
        format: createFormat,
        level: createLevel,
        password: createFormat !== 'tar.gz' && createPassword ? createPassword : null,
        splitSizeMb: splitSizeMb > 0 ? splitSizeMb : null,
      });
      setCreateResult(res);
      notify(
        'success',
        t.archives.createdSummary
          .replace('{files}', String(res.fileCount))
          .replace('{input}', formatBytes(res.totalInputBytes))
          .replace('{output}', formatBytes(res.totalOutputBytes))
          .replace('{savings}', String(res.savingsPct))
          .replace('{ms}', String(res.elapsedMs))
      );
    } catch (err: any) {
      notify('error', err?.message || String(err));
    } finally {
      setCreating(false);
    }
  };

  const breadcrumbs = currentFolder ? currentFolder.split('/').filter(Boolean) : [];

  return (
    <div className="h-full flex flex-col overflow-hidden p-5 max-w-6xl mx-auto gap-4">
      {/* Header & Sub-tabs */}
      <div className="flex flex-wrap items-center justify-between gap-3 shrink-0">
        <div>
          <h2 className="text-xl font-extrabold text-slate-900 dark:text-white flex items-center gap-2">
            <Archive className="w-5 h-5 text-brand" />
            {t.archives.title}
          </h2>
          <p className="text-xs text-slate-500 mt-0.5">{t.archives.subtitle}</p>
        </div>

        <div className="inline-flex rounded-xl border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 p-1 gap-1 text-xs font-bold">
          <button
            type="button"
            onClick={() => setSubTab('inspect')}
            className={`inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg transition-colors ${
              subTab === 'inspect' ? 'bg-brand text-white shadow-sm' : 'text-slate-600 dark:text-slate-300'
            }`}
          >
            <FolderOpen className="w-3.5 h-3.5" />
            {t.archives.tabInspect}
          </button>
          <button
            type="button"
            onClick={() => setSubTab('create')}
            className={`inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg transition-colors ${
              subTab === 'create' ? 'bg-brand text-white shadow-sm' : 'text-slate-600 dark:text-slate-300'
            }`}
          >
            <Plus className="w-3.5 h-3.5" />
            {t.archives.tabCreate}
          </button>
        </div>
      </div>

      {subTab === 'inspect' ? (
        <div className="flex-1 min-h-0 flex flex-col gap-3">
          {/* Picker Bar */}
          <div className="flex flex-wrap items-center gap-2 rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-3">
            <input
              type="text"
              value={archivePath}
              onChange={(e) => setArchivePath(e.target.value)}
              onKeyDown={(e) => e.key === 'Enter' && void loadArchive(archivePath)}
              placeholder={t.archives.archivePathPlaceholder}
              className="flex-1 min-w-[240px] rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-3 py-2 text-xs font-mono"
            />
            <button
              type="button"
              onClick={() => void handlePickArchive()}
              className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-brand hover:bg-brand-hover text-white text-xs font-bold"
            >
              <FolderOpen className="w-4 h-4" />
              {t.archives.pickArchive}
            </button>
            <button
              type="button"
              disabled={!archivePath.trim() || inspectLoading}
              onClick={() => void loadArchive(archivePath)}
              className="inline-flex items-center gap-1.5 px-3 py-2 rounded-xl border border-slate-200 dark:border-slate-700 text-xs font-semibold hover:bg-slate-50 dark:hover:bg-slate-800 disabled:opacity-40"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${inspectLoading ? 'animate-spin' : ''}`} />
              {t.common.refresh}
            </button>
          </div>

          {!inspectResult ? (
            <div className="flex-1 rounded-2xl border border-dashed border-slate-300 dark:border-slate-700 bg-white/70 dark:bg-slate-900/50 flex flex-col items-center justify-center p-8 text-center gap-3">
              <Archive className="w-12 h-12 text-brand opacity-80" />
              <h3 className="text-base font-extrabold text-slate-900 dark:text-white">
                {t.archives.openPromptTitle}
              </h3>
              <p className="text-xs text-slate-500 max-w-lg leading-relaxed">
                {t.archives.openPromptDesc}
              </p>
              <p className="text-[11px] font-mono text-slate-400 mt-1">
                {t.archives.supportedFormatsNote}
              </p>
            </div>
          ) : (
            <>
              {/* KPI Strip & Password */}
              <div className="grid grid-cols-2 sm:grid-cols-4 gap-2.5 shrink-0">
                <div className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-3">
                  <div className="text-[10px] uppercase font-bold text-slate-400">{t.archives.formatLabel}</div>
                  <div className="mt-1 flex items-center gap-1.5 flex-wrap">
                    <span className="px-2 py-0.5 rounded bg-brand-soft text-brand text-xs font-extrabold uppercase">
                      {inspectResult.format}
                    </span>
                    {inspectResult.encrypted && (
                      <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-amber-100 dark:bg-amber-950 text-amber-700 dark:text-amber-300 text-[10px] font-bold">
                        <Lock className="w-3 h-3" />
                        {t.archives.encryptedBadge}
                      </span>
                    )}
                    {inspectResult.isSplit && (
                      <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-sky-100 dark:bg-sky-950 text-sky-700 dark:text-sky-300 text-[10px] font-bold">
                        <Layers className="w-3 h-3" />
                        {t.archives.splitBadge.replace('{count}', String(inspectResult.splitPartCount))}
                      </span>
                    )}
                  </div>
                </div>
                <div className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-3">
                  <div className="text-[10px] uppercase font-bold text-slate-400">{t.archives.filesCount}</div>
                  <div className="text-sm font-extrabold font-mono mt-1">
                    {inspectResult.totalFiles} / {inspectResult.totalDirs}
                  </div>
                </div>
                <div className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-3">
                  <div className="text-[10px] uppercase font-bold text-slate-400">{t.archives.uncompressed}</div>
                  <div className="text-sm font-extrabold font-mono mt-1">
                    {formatBytes(inspectResult.totalUncompressedBytes)}
                  </div>
                </div>
                <div className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-3">
                  <div className="text-[10px] uppercase font-bold text-slate-400">
                    {t.archives.compressed} · {t.archives.ratio}
                  </div>
                  <div className="text-sm font-extrabold font-mono mt-1">
                    {formatBytes(inspectResult.archiveFileSize)}{' '}
                    <span className="text-emerald-600 text-xs">({inspectResult.compressionRatioPct}%)</span>
                  </div>
                </div>
              </div>

              {/* Password bar if encrypted or locked */}
              {(inspectResult.encrypted || inspectResult.needsPassword) && (
                <div className="rounded-xl border border-amber-200 dark:border-amber-900 bg-amber-50/70 dark:bg-amber-950/30 p-3 flex flex-wrap items-center gap-2.5 shrink-0">
                  <KeyRound className="w-4 h-4 text-amber-600 shrink-0" />
                  {inspectResult.needsPassword && (
                    <div className="text-xs text-amber-800 dark:text-amber-200 font-semibold mr-2">
                      {t.archives.needsPasswordTitle} — {t.archives.needsPasswordDesc}
                    </div>
                  )}
                  <input
                    type="password"
                    value={inspectPassword}
                    onChange={(e) => setInspectPassword(e.target.value)}
                    onKeyDown={(e) => e.key === 'Enter' && void loadArchive(inspectResult.path, inspectPassword)}
                    placeholder={t.archives.passwordPlaceholder}
                    className="flex-1 min-w-[200px] rounded-lg border border-amber-300 dark:border-amber-800 bg-white dark:bg-slate-900 px-3 py-1.5 text-xs"
                  />
                  <button
                    type="button"
                    onClick={() => void loadArchive(inspectResult.path, inspectPassword)}
                    className="px-3.5 py-1.5 rounded-lg bg-amber-600 hover:bg-amber-700 text-white text-xs font-bold"
                  >
                    {t.archives.unlockBtn}
                  </button>
                </div>
              )}

              {/* Actions Toolbar */}
              <div className="flex flex-wrap items-center gap-2 rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 px-3 py-2 text-xs shrink-0">
                <button
                  type="button"
                  disabled={busyAction !== null || inspectResult.needsPassword}
                  onClick={() => void handleExtract(false)}
                  className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-brand hover:bg-brand-hover text-white font-bold disabled:opacity-40"
                >
                  <ArchiveRestore className="w-3.5 h-3.5" />
                  {t.archives.extractAll}
                </button>
                {selectedKeys.length > 0 && (
                  <button
                    type="button"
                    disabled={busyAction !== null}
                    onClick={() => void handleExtract(true)}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-700 text-white font-bold disabled:opacity-40"
                  >
                    <ArchiveRestore className="w-3.5 h-3.5" />
                    {t.archives.extractSelected.replace('{count}', String(selectedKeys.length))}
                  </button>
                )}
                <button
                  type="button"
                  disabled={busyAction !== null || inspectResult.needsPassword}
                  onClick={() => void handlePickExtractDest()}
                  className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg border border-slate-200 dark:border-slate-700 font-semibold hover:bg-slate-50 dark:hover:bg-slate-800 disabled:opacity-40"
                >
                  <FolderPlus className="w-3.5 h-3.5 text-amber-500" />
                  {t.archives.pickDestExtract}
                </button>
                <button
                  type="button"
                  disabled={busyAction !== null || inspectResult.needsPassword}
                  onClick={() => void handleTestIntegrity()}
                  className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg border border-slate-200 dark:border-slate-700 font-semibold hover:bg-slate-50 dark:hover:bg-slate-800 disabled:opacity-40"
                >
                  <ShieldCheck className="w-3.5 h-3.5 text-emerald-600" />
                  {t.archives.testArchive}
                </button>

                <div className="flex items-center gap-1 ml-auto">
                  <span className="text-[11px] text-slate-400 font-semibold mr-1">{t.archives.convertTo}</span>
                  {(['zip', '7z', 'tar.gz'] as const).map((fmt) => (
                    <button
                      key={fmt}
                      type="button"
                      disabled={busyAction !== null || inspectResult.needsPassword || inspectResult.format === fmt}
                      onClick={() => void handleConvert(fmt)}
                      className="px-2.5 py-1 rounded-lg border border-slate-200 dark:border-slate-700 text-[11px] font-bold uppercase hover:border-brand hover:text-brand disabled:opacity-35"
                    >
                      {fmt}
                    </button>
                  ))}
                </div>
              </div>

              {/* Test / Convert Banners */}
              {testResult && (
                <div
                  className={`rounded-xl px-3.5 py-2.5 text-xs font-bold flex items-center gap-2 border shrink-0 ${
                    testResult.ok
                      ? 'bg-emerald-50 dark:bg-emerald-950/40 border-emerald-200 dark:border-emerald-900 text-emerald-700 dark:text-emerald-300'
                      : 'bg-red-50 dark:bg-red-950/40 border-red-200 dark:border-red-900 text-red-700 dark:text-red-300'
                  }`}
                >
                  {testResult.ok ? <CheckCircle2 className="w-4 h-4 shrink-0" /> : <ShieldAlert className="w-4 h-4 shrink-0" />}
                  <span>
                    {testResult.ok
                      ? t.archives.testPassed
                          .replace('{count}', String(testResult.checkedFiles))
                          .replace('{ms}', String(testResult.elapsedMs))
                      : t.archives.testFailed
                          .replace('{count}', String(testResult.failedEntries.length))
                          .replace('{detail}', testResult.failedEntries[0] || '')}
                  </span>
                </div>
              )}

              {convertedPath && (
                <div className="rounded-xl px-3.5 py-2 text-xs bg-emerald-50 dark:bg-emerald-950/30 border border-emerald-200 dark:border-emerald-900 flex items-center justify-between gap-2 shrink-0">
                  <span className="font-mono truncate">{convertedPath}</span>
                  <div className="flex items-center gap-2 shrink-0">
                    <button
                      type="button"
                      onClick={() => void tauriApi.revealInExplorer(convertedPath)}
                      className="px-2.5 py-1 rounded-lg border border-emerald-300 dark:border-emerald-800 font-bold"
                    >
                      {t.common.reveal}
                    </button>
                    <button
                      type="button"
                      onClick={() => void loadArchive(convertedPath, '')}
                      className="px-2.5 py-1 rounded-lg bg-emerald-600 text-white font-bold"
                    >
                      {t.archives.openConverted}
                    </button>
                  </div>
                </div>
              )}

              {/* Virtual Folder Navigation + Entries Table */}
              <div className="flex-1 min-h-0 flex flex-col rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 overflow-hidden">
                <div className="px-3 py-2 border-b border-slate-200 dark:border-slate-800 bg-slate-50/70 dark:bg-slate-950/60 flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-1 text-xs">
                    {currentFolder && (
                      <button
                        type="button"
                        onClick={() => {
                          const parts = currentFolder.split('/');
                          parts.pop();
                          setCurrentFolder(parts.join('/'));
                        }}
                        className="p-1 rounded border border-slate-200 dark:border-slate-700 mr-1 hover:bg-white dark:hover:bg-slate-800"
                      >
                        <ArrowUp className="w-3.5 h-3.5" />
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() => setCurrentFolder('')}
                      className={`px-2 py-0.5 rounded font-bold ${
                        !currentFolder ? 'bg-brand-soft text-brand' : 'hover:bg-slate-200/70 dark:hover:bg-slate-800'
                      }`}
                    >
                      {t.archives.rootCrumb}
                    </button>
                    {breadcrumbs.map((seg, idx) => {
                      const target = breadcrumbs.slice(0, idx + 1).join('/');
                      return (
                        <React.Fragment key={target}>
                          <ChevronRight className="w-3 h-3 text-slate-400" />
                          <button
                            type="button"
                            onClick={() => setCurrentFolder(target)}
                            className={`px-2 py-0.5 rounded font-semibold ${
                              idx === breadcrumbs.length - 1
                                ? 'bg-brand-soft text-brand'
                                : 'hover:bg-slate-200/70 dark:hover:bg-slate-800'
                            }`}
                          >
                            {seg}
                          </button>
                        </React.Fragment>
                      );
                    })}
                  </div>

                  <input
                    type="text"
                    value={entryFilter}
                    onChange={(e) => setEntryFilter(e.target.value)}
                    placeholder={t.archives.filterPlaceholder}
                    className="w-56 rounded-lg border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 px-2.5 py-1 text-xs"
                  />
                </div>

                <div className="flex-1 overflow-auto">
                  <table className="w-full text-xs text-left border-collapse">
                    <thead className="sticky top-0 bg-slate-50 dark:bg-slate-800/90 border-b border-slate-200 dark:border-slate-700 text-[11px] font-bold uppercase text-slate-500">
                      <tr>
                        <th className="py-2 px-3 w-8">
                          <input
                            type="checkbox"
                            className="accent-brand"
                            checked={
                              displayRows.length > 0 &&
                              displayRows.every((r) => selectedKeys.includes(r.key))
                            }
                            onChange={(e) => {
                              if (e.target.checked) {
                                setSelectedKeys(displayRows.map((r) => r.key));
                              } else {
                                setSelectedKeys([]);
                              }
                            }}
                          />
                        </th>
                        <th className="py-2 px-2">{t.archives.colName}</th>
                        <th className="py-2 px-2 text-right w-28">{t.archives.colSize}</th>
                        <th className="py-2 px-2 text-right w-28">{t.archives.colPacked}</th>
                        <th className="py-2 px-2 w-36">{t.archives.colModified}</th>
                        <th className="py-2 px-3 text-right w-16" />
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-slate-100 dark:divide-slate-800/70">
                      {displayRows.length === 0 ? (
                        <tr>
                          <td colSpan={6} className="py-12 text-center text-slate-400">
                            {t.common.noData}
                          </td>
                        </tr>
                      ) : (
                        displayRows.map((row) => {
                          const checked = selectedKeys.includes(row.key);
                          return (
                            <tr
                              key={row.key}
                              onDoubleClick={() => {
                                if (row.isDir) {
                                  setEntryFilter('');
                                  setCurrentFolder(row.key);
                                } else {
                                  void handlePreviewEntry(row.key);
                                }
                              }}
                              className={`cursor-pointer transition-colors ${
                                checked
                                  ? 'bg-brand-soft/60'
                                  : 'hover:bg-slate-50 dark:hover:bg-slate-800/40'
                              }`}
                            >
                              <td className="py-1.5 px-3" onClick={(e) => e.stopPropagation()}>
                                <input
                                  type="checkbox"
                                  className="accent-brand"
                                  checked={checked}
                                  onChange={() => toggleSelectKey(row.key)}
                                />
                              </td>
                              <td className="py-1.5 px-2 max-w-[360px]">
                                <div className="flex items-center gap-2 min-w-0">
                                  {row.isDir ? (
                                    <Folder className="w-4 h-4 text-amber-500 shrink-0" />
                                  ) : (
                                    <File className="w-4 h-4 text-slate-400 shrink-0" />
                                  )}
                                  <span className="truncate font-medium">{row.label}</span>
                                  {row.encrypted && (
                                    <Lock className="w-3 h-3 text-amber-600 shrink-0" />
                                  )}
                                </div>
                              </td>
                              <td className="py-1.5 px-2 text-right font-mono text-slate-500 whitespace-nowrap">
                                {row.isDir && row.size === 0 ? '-' : formatBytes(row.size)}
                              </td>
                              <td className="py-1.5 px-2 text-right font-mono text-slate-500 whitespace-nowrap">
                                {row.isDir && row.compressedSize === 0 ? '-' : formatBytes(row.compressedSize)}
                              </td>
                              <td className="py-1.5 px-2 font-mono text-slate-400 whitespace-nowrap">
                                {row.modified || '-'}
                              </td>
                              <td className="py-1.5 px-3 text-right">
                                {!row.isDir && (
                                  <button
                                    type="button"
                                    title={t.archives.previewEntry}
                                    disabled={busyAction !== null || inspectResult.needsPassword}
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      void handlePreviewEntry(row.key);
                                    }}
                                    className="p-1 rounded-lg hover:bg-slate-200 dark:hover:bg-slate-700 text-brand disabled:opacity-40"
                                  >
                                    <Eye className="w-3.5 h-3.5" />
                                  </button>
                                )}
                              </td>
                            </tr>
                          );
                        })
                      )}
                    </tbody>
                  </table>
                </div>
              </div>
            </>
          )}
        </div>
      ) : (
        /* Create Archive Tab */
        <div className="flex-1 overflow-auto space-y-4">
          <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="text-xs font-extrabold uppercase tracking-wider text-slate-500">
                {t.archives.sourcesLabel.replace('{count}', String(sources.length))}
              </div>
              <div className="flex flex-wrap items-center gap-2">
                <button
                  type="button"
                  onClick={async () => addSourcePaths(await tauriApi.pickFiles(t.archives.addFiles))}
                  className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-brand hover:bg-brand-hover text-white text-xs font-bold"
                >
                  <Plus className="w-3.5 h-3.5" />
                  {t.archives.addFiles}
                </button>
                <button
                  type="button"
                  onClick={async () => addSourcePaths(await tauriApi.pickFolders(t.archives.addFolders))}
                  className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl border border-slate-200 dark:border-slate-700 text-xs font-bold"
                >
                  <FolderPlus className="w-3.5 h-3.5 text-amber-500" />
                  {t.archives.addFolders}
                </button>
                {sources.length > 0 && (
                  <button
                    type="button"
                    onClick={() => setSources([])}
                    className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-xl text-xs font-semibold text-red-600 hover:bg-red-50 dark:hover:bg-red-950/30"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                    {t.archives.clearSources}
                  </button>
                )}
              </div>
            </div>

            {sources.length === 0 ? (
              <div className="rounded-xl border border-dashed border-slate-200 dark:border-slate-700 p-6 text-center text-xs text-slate-400">
                {t.archives.noSourcesHint}
              </div>
            ) : (
              <div className="max-h-40 overflow-auto divide-y divide-slate-100 dark:divide-slate-800 rounded-xl border border-slate-200 dark:border-slate-800">
                {sources.map((s) => (
                  <div key={s} className="px-3 py-1.5 flex items-center justify-between gap-2 text-xs">
                    <span className="font-mono truncate">{s}</span>
                    <button
                      type="button"
                      onClick={() => setSources((prev) => prev.filter((x) => x !== s))}
                      className="p-1 rounded hover:bg-slate-100 dark:hover:bg-slate-800 text-slate-400 hover:text-red-500"
                    >
                      <X className="w-3.5 h-3.5" />
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>

          <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 grid grid-cols-1 md:grid-cols-2 gap-4 text-xs">
            <div className="space-y-1.5">
              <label className="font-bold text-slate-700 dark:text-slate-200 block">
                {t.archives.createFormatLabel}
              </label>
              <select
                value={createFormat}
                onChange={(e) => setCreateFormat(e.target.value as 'zip' | '7z' | 'tar.gz')}
                className="w-full rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-3 py-2 font-semibold"
              >
                <option value="zip">{t.archives.formatZip}</option>
                <option value="7z">{t.archives.format7z}</option>
                <option value="tar.gz">{t.archives.formatTarGz}</option>
              </select>
            </div>

            <div className="space-y-1.5">
              <label className="font-bold text-slate-700 dark:text-slate-200 block">
                {t.archives.levelLabel}
              </label>
              <select
                value={createLevel}
                onChange={(e) => setCreateLevel(Number(e.target.value))}
                className="w-full rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-3 py-2 font-semibold"
              >
                <option value={0}>{t.archives.levelStore}</option>
                <option value={3}>{t.archives.levelFast}</option>
                <option value={6}>{t.archives.levelNormal}</option>
                <option value={9}>{t.archives.levelUltra}</option>
              </select>
            </div>

            {createFormat !== 'tar.gz' ? (
              <>
                <div className="space-y-1.5">
                  <label className="font-bold text-slate-700 dark:text-slate-200 block">
                    {t.archives.passwordLabel}
                  </label>
                  <div className="flex gap-1.5">
                    <input
                      type={showCreatePassword ? 'text' : 'password'}
                      value={createPassword}
                      onChange={(e) => setCreatePassword(e.target.value)}
                      placeholder="AES-256..."
                      className="flex-1 rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-3 py-2"
                    />
                    <button
                      type="button"
                      onClick={() => setShowCreatePassword((v) => !v)}
                      className="px-2.5 rounded-xl border border-slate-200 dark:border-slate-700"
                    >
                      <Eye className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>
                <div className="space-y-1.5">
                  <label className="font-bold text-slate-700 dark:text-slate-200 block">
                    {t.archives.passwordConfirmLabel}
                  </label>
                  <input
                    type={showCreatePassword ? 'text' : 'password'}
                    value={createPasswordConfirm}
                    onChange={(e) => setCreatePasswordConfirm(e.target.value)}
                    placeholder="AES-256..."
                    className={`w-full rounded-xl border px-3 py-2 bg-slate-50 dark:bg-slate-950 ${
                      passwordMismatch ? 'border-red-500' : 'border-slate-200 dark:border-slate-700'
                    }`}
                  />
                  {passwordMismatch && (
                    <span className="text-[11px] text-red-600 font-semibold">{t.archives.passwordMismatch}</span>
                  )}
                </div>
              </>
            ) : (
              <div className="md:col-span-2 rounded-xl bg-slate-50 dark:bg-slate-950 border border-slate-200 dark:border-slate-800 px-3 py-2 text-slate-500">
                {t.archives.tarNoPasswordHint}
              </div>
            )}

            <div className="space-y-1.5">
              <label className="font-bold text-slate-700 dark:text-slate-200 block">
                {t.archives.splitLabel}
              </label>
              <select
                value={splitSizeMb}
                onChange={(e) => setSplitSizeMb(Number(e.target.value))}
                className="w-full rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-3 py-2 font-semibold"
              >
                <option value={0}>{t.archives.splitNone}</option>
                <option value={10}>{t.archives.split10}</option>
                <option value={25}>{t.archives.split25}</option>
                <option value={50}>{t.archives.split50}</option>
                <option value={100}>{t.archives.split100}</option>
              </select>
            </div>

            <div className="space-y-1.5">
              <label className="font-bold text-slate-700 dark:text-slate-200 block">
                {t.archives.outputPathLabel}
              </label>
              <div className="flex gap-2">
                <input
                  type="text"
                  value={destPath}
                  onChange={(e) => setDestPath(e.target.value)}
                  placeholder={t.archives.outputPathPlaceholder}
                  className="flex-1 rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-3 py-2 font-mono"
                />
                <button
                  type="button"
                  onClick={async () => {
                    const out = await tauriApi.saveFile(t.archives.outputPathLabel, destPath || undefined, [
                      createFormat === 'tar.gz' ? 'gz' : createFormat,
                    ]);
                    if (out) setDestPath(out);
                  }}
                  className="px-3 py-2 rounded-xl border border-slate-200 dark:border-slate-700 font-bold"
                >
                  {t.archives.browseOutput}
                </button>
              </div>
            </div>

            <div className="md:col-span-2 flex items-center justify-between pt-2 border-t border-slate-100 dark:border-slate-800">
              <span className="text-[11px] text-slate-400">{t.archives.supportedFormatsNote}</span>
              <button
                type="button"
                disabled={creating || sources.length === 0 || passwordMismatch}
                onClick={() => void handleCreateArchive()}
                className="inline-flex items-center gap-2 px-5 py-2.5 rounded-xl bg-brand hover:bg-brand-hover text-white font-extrabold shadow-sm disabled:opacity-40"
              >
                <Archive className="w-4 h-4" />
                {creating ? t.archives.creating : t.archives.createBtn}
              </button>
            </div>
          </div>

          {createResult && (
            <div className="rounded-2xl border border-emerald-200 dark:border-emerald-900 bg-emerald-50/70 dark:bg-emerald-950/30 p-4 space-y-2 text-xs">
              <div className="font-extrabold text-emerald-700 dark:text-emerald-300 flex items-center gap-2">
                <CheckCircle2 className="w-4 h-4" />
                {t.archives.createdSummary
                  .replace('{files}', String(createResult.fileCount))
                  .replace('{input}', formatBytes(createResult.totalInputBytes))
                  .replace('{output}', formatBytes(createResult.totalOutputBytes))
                  .replace('{savings}', String(createResult.savingsPct))
                  .replace('{ms}', String(createResult.elapsedMs))}
              </div>
              <div className="space-y-1 font-mono text-[11px] text-slate-600 dark:text-slate-300">
                {createResult.outputPaths.map((p) => (
                  <div key={p} className="truncate">{p}</div>
                ))}
              </div>
              <div className="flex flex-wrap gap-2 pt-1">
                {createResult.outputPaths[0] && (
                  <>
                    <button
                      type="button"
                      onClick={() => void tauriApi.revealInExplorer(createResult.outputPaths[0])}
                      className="px-3 py-1.5 rounded-xl border border-emerald-300 dark:border-emerald-800 font-bold"
                    >
                      {t.common.reveal}
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setSubTab('inspect');
                        setInspectPassword(createFormat !== 'tar.gz' ? createPassword : '');
                        void loadArchive(
                          createResult.outputPaths[0],
                          createFormat !== 'tar.gz' ? createPassword : ''
                        );
                      }}
                      className="px-3 py-1.5 rounded-xl bg-emerald-600 text-white font-bold"
                    >
                      {t.archives.openCreated}
                    </button>
                  </>
                )}
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
};
