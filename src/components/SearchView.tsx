import React, { useEffect, useState } from 'react';
import { AlertTriangle, CloudOff, Eye, FolderOpen, FolderPlus, Search, Send, X, Zap } from 'lucide-react';
import { tauriApi } from '../api/tauri';
import { useApp } from '../context/AppContext';
import type { SearchIndexInfo, SearchResponse, TaskProgressPayload } from '../types';
import { formatBytes, formatDateMs, formatDuration } from '../utils/format';

export const SearchView: React.FC = () => {
  const { t, lang, quickAccess, showHidden, openQuickLook, sendToDocumentStudio, docStudioInfo, notify } = useApp();
  const [roots, setRoots] = useState<string[]>([]);
  const [query, setQuery] = useState('');
  const [mode, setMode] = useState<'name' | 'content' | 'both'>('both');
  const [extText, setExtText] = useState('');
  const [daysText, setDaysText] = useState('');
  const [minKbText, setMinKbText] = useState('');
  const [useRegex, setUseRegex] = useState(false);

  const [searching, setSearching] = useState(false);
  const [indexing, setIndexing] = useState(false);
  const [indexInfo, setIndexInfo] = useState<SearchIndexInfo | null>(null);
  const [progress, setProgress] = useState<TaskProgressPayload | null>(null);
  const [result, setResult] = useState<SearchResponse | null>(null);

  useEffect(() => {
    if (roots.length === 0 && quickAccess.length > 0) {
      const docs = quickAccess.find((q) => q.id === 'documents') || quickAccess[0];
      if (docs) setRoots([docs.path]);
    }
  }, [quickAccess, roots.length]);

  useEffect(() => {
    void tauriApi
      .getSearchIndexStatus()
      .then((info) => {
        if (info && info.totalEntries > 0) setIndexInfo(info);
      })
      .catch(() => {});
  }, []);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void tauriApi.onProgress((p) => {
      if (p.task === 'search') setProgress(p);
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  const handleAddRoot = async () => {
    const picked = await tauriApi.pickFolders(t.search.addRoot);
    if (picked.length > 0) {
      setRoots((prev) => Array.from(new Set([...prev, ...picked])));
    }
  };

  const handleBuildIndex = async () => {
    if (roots.length === 0) return;
    setIndexing(true);
    setProgress(null);
    try {
      const info = await tauriApi.buildSearchIndex(roots);
      setIndexInfo(info);
    } catch (err: any) {
      notify('error', err?.message || String(err));
    } finally {
      setIndexing(false);
    }
  };

  const handleSearch = async () => {
    if (roots.length === 0) return;
    setSearching(true);
    setProgress(null);
    try {
      const extensions = extText
        .split(/[,\s]+/)
        .map((x) => x.trim().replace(/^\./, ''))
        .filter(Boolean);
      const minKb = Number(minKbText.trim());
      const modDays = Number(daysText.trim());
      const res = await tauriApi.searchFiles({
        roots,
        query,
        mode,
        useRegex,
        caseSensitive: false,
        extensions,
        minSize: Number.isFinite(minKb) && minKb > 0 ? Math.round(minKb * 1024) : null,
        maxSize: null,
        modifiedDays: Number.isFinite(modDays) && modDays > 0 ? Math.round(modDays) : null,
        includeHidden: showHidden,
        maxResults: 500,
      });
      setResult(res);
    } catch (err: any) {
      notify('error', err?.message || String(err));
    } finally {
      setSearching(false);
    }
  };

  const fileSiblings = (result?.items || []).filter((i) => !i.isDir).map((i) => i.path);

  return (
    <div className="h-full flex flex-col p-5 gap-4 overflow-hidden max-w-7xl mx-auto">
      <div>
        <h2 className="text-xl font-extrabold text-slate-900 dark:text-white flex items-center gap-2">
          <Search className="w-5 h-5 text-brand" />
          {t.search.title}
        </h2>
        <p className="text-xs text-slate-500 mt-0.5">{t.search.subtitle}</p>
      </div>

      {/* Controls */}
      <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 space-y-3">
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-xs font-bold text-slate-500">{t.search.rootsLabel}:</span>
          {roots.map((r) => (
            <span key={r} className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-slate-100 dark:bg-slate-800 text-xs font-mono">
              {r}
              <button type="button" onClick={() => setRoots((prev) => prev.filter((x) => x !== r))} className="hover:text-red-500">
                <X className="w-3 h-3" />
              </button>
            </span>
          ))}
          <button
            type="button"
            onClick={() => void handleAddRoot()}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg border border-slate-200 dark:border-slate-700 text-xs font-semibold hover:bg-slate-50 dark:hover:bg-slate-800"
          >
            <FolderPlus className="w-3.5 h-3.5 text-brand" />
            {t.search.addRoot}
          </button>
          <button
            type="button"
            disabled={roots.length === 0 || indexing || searching}
            onClick={() => void handleBuildIndex()}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg border border-teal-200 dark:border-teal-800 bg-teal-50/70 dark:bg-teal-950/40 text-teal-700 dark:text-teal-300 text-xs font-semibold hover:bg-teal-100/70 disabled:opacity-50"
          >
            <Zap className="w-3.5 h-3.5" />
            {indexing ? t.search.indexing : t.search.buildIndexBtn}
          </button>
          {indexInfo && indexInfo.totalEntries > 0 && (
            <>
              <span className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-emerald-100 dark:bg-emerald-950 text-emerald-700 dark:text-emerald-300 text-[11px] font-bold">
                {indexInfo.elapsedMs > 0
                  ? t.search.indexReady
                      .replace('{count}', indexInfo.totalEntries.toLocaleString())
                      .replace('{time}', formatDuration(indexInfo.elapsedMs, lang))
                  : t.search.indexedRootsLabel
                      .replace('{roots}', String(indexInfo.indexedRoots))
                      .replace('{count}', indexInfo.totalEntries.toLocaleString())}
              </span>
              <button
                type="button"
                onClick={async () => {
                  try {
                    await tauriApi.clearSearchIndex();
                    setIndexInfo(null);
                  } catch (err: any) {
                    notify('error', err?.message || String(err));
                  }
                }}
                className="px-2 py-1 rounded-lg border border-slate-200 dark:border-slate-700 text-[11px] text-slate-500 hover:text-red-600"
              >
                {t.search.clearIndexBtn}
              </button>
            </>
          )}
        </div>

        <div className="flex flex-wrap gap-2">
          <input
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => e.key === 'Enter' && void handleSearch()}
            placeholder={t.search.queryPlaceholder}
            className="flex-1 min-w-[260px] rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-3.5 py-2 text-sm"
          />
          <div className="inline-flex rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 p-1 text-xs font-semibold">
            {([
              ['name', t.search.modeName],
              ['content', t.search.modeContent],
              ['both', t.search.modeBoth],
            ] as const).map(([k, lbl]) => (
              <button
                key={k}
                type="button"
                onClick={() => setMode(k)}
                className={`px-3 py-1 rounded-lg transition-colors ${
                  mode === k ? 'bg-brand text-white' : 'text-slate-600 dark:text-slate-300'
                }`}
              >
                {lbl}
              </button>
            ))}
          </div>
          {searching ? (
            <button
              type="button"
              onClick={() => void tauriApi.cancelActiveTask()}
              className="px-4 py-2 rounded-xl bg-red-600 hover:bg-red-700 text-white text-xs font-bold"
            >
              {t.common.cancel}
            </button>
          ) : (
            <button
              type="button"
              disabled={roots.length === 0}
              onClick={() => void handleSearch()}
              className="inline-flex items-center gap-1.5 px-5 py-2 rounded-xl bg-brand hover:bg-brand-hover disabled:opacity-50 text-white text-xs font-bold"
            >
              <Search className="w-4 h-4" />
              {t.search.startBtn}
            </button>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-3 text-xs">
          <input
            type="text"
            value={extText}
            onChange={(e) => setExtText(e.target.value)}
            placeholder={t.search.extLabel}
            className="w-48 rounded-lg border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-2.5 py-1.5"
          />
          <input
            type="number"
            min={0}
            value={daysText}
            onChange={(e) => setDaysText(e.target.value)}
            placeholder={t.search.daysLabel}
            className="w-28 rounded-lg border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-2.5 py-1.5"
          />
          <input
            type="number"
            min={0}
            value={minKbText}
            onChange={(e) => setMinKbText(e.target.value)}
            placeholder={t.search.minSizeKb}
            className="w-32 rounded-lg border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-2.5 py-1.5"
          />
          <label className="inline-flex items-center gap-1.5 cursor-pointer font-semibold">
            <input type="checkbox" checked={useRegex} onChange={(e) => setUseRegex(e.target.checked)} className="accent-brand" />
            {t.search.useRegex}
          </label>
        </div>

        {searching && progress && (
          <div className="text-xs text-brand font-mono">
            {progress.scanned} tarandı · {progress.matched} eşleşme · {progress.detail}
          </div>
        )}

        {result && (
          <div className="flex flex-wrap items-center gap-4 text-xs text-slate-600 dark:text-slate-300 pt-1">
            <span className="font-bold text-brand">{t.search.statsMatched.replace('{count}', String(result.matchedCount))}</span>
            <span>{t.search.statsScanned.replace('{count}', String(result.scannedFiles))}</span>
            <span className="font-mono">{formatDuration(result.elapsedMs, lang)}</span>
            {result.skippedCloudCount > 0 && (
              <span className="inline-flex items-center gap-1 text-sky-600 dark:text-sky-400 font-semibold">
                <CloudOff className="w-3.5 h-3.5" />
                {t.search.statsCloudSkipped.replace('{count}', String(result.skippedCloudCount))}
              </span>
            )}
            {(result.skippedScannedPdfCount || 0) > 0 && (
              <span
                title={(result.scannedPdfSamples || []).join('\n')}
                className="inline-flex items-center gap-1 text-amber-600 dark:text-amber-400 font-semibold"
              >
                <AlertTriangle className="w-3.5 h-3.5" />
                {t.search.statsScannedPdfSkipped.replace('{count}', String(result.skippedScannedPdfCount))}
              </span>
            )}
          </div>
        )}
      </div>

      {/* Results Table */}
      <div className="flex-1 min-h-0 overflow-auto rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900">
        <table className="w-full text-xs text-left border-collapse">
          <thead className="sticky top-0 bg-slate-50 dark:bg-slate-800 border-b border-slate-200 dark:border-slate-700 text-[11px] font-bold uppercase text-slate-500">
            <tr>
              <th className="py-2.5 px-3">{t.explorer.nameCol}</th>
              <th className="py-2.5 px-3">{t.search.locationCol}</th>
              <th className="py-2.5 px-3 text-right">{t.explorer.sizeCol}</th>
              <th className="py-2.5 px-3">{t.explorer.modifiedCol}</th>
              <th className="py-2.5 px-3 text-right"></th>
            </tr>
          </thead>
          <tbody className="divide-y divide-slate-100 dark:divide-slate-800">
            {!result || result.items.length === 0 ? (
              <tr>
                <td colSpan={5} className="py-16 text-center text-slate-400">
                  {t.common.noData}
                </td>
              </tr>
            ) : (
              result.items.map((item) => (
                <tr key={item.path} className="hover:bg-slate-50 dark:hover:bg-slate-800/40">
                  <td className="py-2 px-3 max-w-[260px]">
                    <div className="font-bold text-slate-900 dark:text-white truncate">{item.name}</div>
                    <div className="text-[11px] font-mono text-slate-400 truncate" title={item.parent}>
                      {item.parent}
                    </div>
                  </td>
                  <td className="py-2 px-3 max-w-[420px]">
                    <span className="inline-block px-1.5 py-0.5 rounded bg-brand-soft text-brand text-[10px] font-bold mr-1.5">
                      {item.matchLocation}
                    </span>
                    {item.snippet && <span className="text-slate-600 dark:text-slate-300 break-words">{item.snippet}</span>}
                  </td>
                  <td className="py-2 px-3 text-right font-mono text-slate-500 whitespace-nowrap">
                    {item.isDir ? '-' : formatBytes(item.size)}
                  </td>
                  <td className="py-2 px-3 font-mono text-slate-500 whitespace-nowrap">{formatDateMs(item.modifiedMs)}</td>
                  <td className="py-2 px-3 text-right whitespace-nowrap space-x-1">
                    {!item.isDir && (
                      <button
                        type="button"
                        onClick={() => openQuickLook(item.path, fileSiblings)}
                        className="p-1.5 rounded-lg border border-slate-200 dark:border-slate-700 hover:bg-slate-100 dark:hover:bg-slate-800"
                        title={t.explorer.quickLookBtn}
                      >
                        <Eye className="w-3.5 h-3.5 text-brand" />
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() => void tauriApi.revealInExplorer(item.path)}
                      className="p-1.5 rounded-lg border border-slate-200 dark:border-slate-700 hover:bg-slate-100 dark:hover:bg-slate-800"
                      title={t.common.reveal}
                    >
                      <FolderOpen className="w-3.5 h-3.5" />
                    </button>
                    {docStudioInfo.installed && !item.isDir && (
                      <button
                        type="button"
                        onClick={() => void sendToDocumentStudio('open', [item.path])}
                        className="p-1.5 rounded-lg border border-slate-200 dark:border-slate-700 hover:bg-slate-100 dark:hover:bg-slate-800"
                        title={t.explorer.docStudioMenu}
                      >
                        <Send className="w-3.5 h-3.5 text-brand" />
                      </button>
                    )}
                  </td>
                </tr>
              ))
            )}
          </tbody>
        </table>
      </div>
    </div>
  );
};
