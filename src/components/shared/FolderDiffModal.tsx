import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { ArrowLeft, ArrowRight, RefreshCw, SplitSquareHorizontal, X } from 'lucide-react';
import { tauriApi } from '../../api/tauri';
import { useApp } from '../../context/AppContext';
import type { FolderDiffItem, FolderDiffResult } from '../../types';
import { formatBytes, formatDateMs, formatDuration } from '../../utils/format';

interface FolderDiffModalProps {
  leftDir: string;
  rightDir: string;
  onClose: () => void;
  onSynced: () => void;
}

type DiffFilter = 'all' | 'left_only' | 'right_only' | 'modified';

export const FolderDiffModal: React.FC<FolderDiffModalProps> = ({
  leftDir,
  rightDir,
  onClose,
  onSynced,
}) => {
  const { t, lang, notify } = useApp();
  const [recursive, setRecursive] = useState(true);
  const [filter, setFilter] = useState<DiffFilter>('all');
  const [loading, setLoading] = useState(false);
  const [result, setResult] = useState<FolderDiffResult | null>(null);

  const runCompare = useCallback(async () => {
    setLoading(true);
    try {
      const res = await tauriApi.compareFolders(leftDir, rightDir, recursive);
      setResult(res);
    } catch (err: any) {
      notify('error', err?.message || String(err));
    } finally {
      setLoading(false);
    }
  }, [leftDir, rightDir, recursive, notify]);

  useEffect(() => {
    void runCompare();
  }, [runCompare]);

  const filteredItems = useMemo(() => {
    if (!result) return [];
    if (filter === 'all') return result.items;
    return result.items.filter((it) => it.status === filter);
  }, [result, filter]);

  const handleCopyItem = async (item: FolderDiffItem, direction: 'toRight' | 'toLeft') => {
    const src = direction === 'toRight' ? item.leftPath : item.rightPath;
    const dstDir = direction === 'toRight' ? rightDir : leftDir;
    if (!src) return;
    try {
      const res = await tauriApi.copyItems([src], dstDir);
      if (res.errors.length > 0) notify('error', res.errors[0]);
      else {
        notify('success', `${item.relPath} → ${dstDir}`);
        onSynced();
        void runCompare();
      }
    } catch (err: any) {
      notify('error', err?.message || String(err));
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 bg-slate-950/70 backdrop-blur-sm flex items-center justify-center p-4"
      onClick={onClose}
    >
      <div
        className="w-full max-w-5xl max-h-[88vh] flex flex-col rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 shadow-2xl overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="px-4 py-3 border-b border-slate-200 dark:border-slate-800 flex items-center justify-between gap-3 bg-slate-50 dark:bg-slate-950">
          <div className="min-w-0">
            <h3 className="text-sm font-extrabold flex items-center gap-2">
              <SplitSquareHorizontal className="w-4 h-4 text-brand" />
              {t.diff.title}
            </h3>
            <div className="text-[11px] font-mono text-slate-500 mt-0.5 truncate">
              {leftDir} ↔ {rightDir}
            </div>
          </div>
          <div className="flex items-center gap-2 shrink-0">
            <label className="inline-flex items-center gap-1.5 text-xs font-semibold cursor-pointer">
              <input
                type="checkbox"
                checked={recursive}
                onChange={(e) => setRecursive(e.target.checked)}
                className="accent-brand"
              />
              {t.diff.recursive}
            </label>
            <button
              type="button"
              disabled={loading}
              onClick={() => void runCompare()}
              className="p-1.5 rounded-lg border border-slate-200 dark:border-slate-700 hover:bg-slate-100 dark:hover:bg-slate-800"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${loading ? 'animate-spin' : ''}`} />
            </button>
            <button
              type="button"
              onClick={onClose}
              className="p-1.5 rounded-lg text-slate-500 hover:bg-slate-200 dark:hover:bg-slate-800"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {result && (
          <div className="px-4 py-2.5 border-b border-slate-200 dark:border-slate-800 flex flex-wrap items-center justify-between gap-2 text-xs">
            <div className="flex flex-wrap items-center gap-1.5 font-bold">
              {([
                ['all', `${t.diff.allDiffs} (${result.items.length})`],
                ['left_only', `${t.diff.leftOnly} (${result.leftOnlyCount})`],
                ['right_only', `${t.diff.rightOnly} (${result.rightOnlyCount})`],
                ['modified', `${t.diff.modified} (${result.modifiedCount})`],
              ] as Array<[DiffFilter, string]>).map(([id, lbl]) => (
                <button
                  key={id}
                  type="button"
                  onClick={() => setFilter(id)}
                  className={`px-2.5 py-1 rounded-lg transition-colors ${
                    filter === id ? 'bg-brand text-white' : 'bg-slate-100 dark:bg-slate-800 text-slate-600 dark:text-slate-300'
                  }`}
                >
                  {lbl}
                </button>
              ))}
            </div>
            <div className="flex items-center gap-3 text-[11px] font-mono text-slate-500">
              <span>{t.diff.same}: {result.sameCount.toLocaleString()}</span>
              <span>{formatDuration(result.elapsedMs, lang)}</span>
            </div>
          </div>
        )}

        <div className="flex-1 overflow-auto p-4">
          {!result || filteredItems.length === 0 ? (
            <div className="py-12 text-center text-xs text-slate-400">
              {loading ? t.common.loading : t.diff.noDiffs}
            </div>
          ) : (
            <table className="w-full text-xs text-left border-collapse">
              <thead className="bg-slate-50 dark:bg-slate-800 text-[11px] uppercase text-slate-500">
                <tr>
                  <th className="py-2 px-3">{t.explorer.nameCol}</th>
                  <th className="py-2 px-3">{t.batchRename.statusCol}</th>
                  <th className="py-2 px-3 text-right">{t.diff.leftOnly}</th>
                  <th className="py-2 px-3 text-right">{t.diff.rightOnly}</th>
                  <th className="py-2 px-3 text-right"></th>
                </tr>
              </thead>
              <tbody className="divide-y divide-slate-100 dark:divide-slate-800">
                {filteredItems.map((it) => (
                  <tr key={it.relPath} className="hover:bg-slate-50 dark:hover:bg-slate-800/40">
                    <td className="py-2 px-3 font-mono truncate max-w-sm" title={it.relPath}>
                      {it.relPath}
                    </td>
                    <td className="py-2 px-3">
                      <span
                        className={`px-2 py-0.5 rounded-full text-[10px] font-bold ${
                          it.status === 'left_only'
                            ? 'bg-emerald-100 dark:bg-emerald-950 text-emerald-700 dark:text-emerald-300'
                            : it.status === 'right_only'
                              ? 'bg-sky-100 dark:bg-sky-950 text-sky-700 dark:text-sky-300'
                              : 'bg-amber-100 dark:bg-amber-950 text-amber-800 dark:text-amber-300'
                        }`}
                      >
                        {it.status === 'left_only'
                          ? t.diff.leftOnly
                          : it.status === 'right_only'
                            ? t.diff.rightOnly
                            : t.diff.modified}
                      </span>
                    </td>
                    <td className="py-2 px-3 text-right font-mono text-slate-500 whitespace-nowrap">
                      {it.leftSize !== null
                        ? `${formatBytes(it.leftSize)} · ${formatDateMs(it.leftModifiedMs || 0)}`
                        : '-'}
                    </td>
                    <td className="py-2 px-3 text-right font-mono text-slate-500 whitespace-nowrap">
                      {it.rightSize !== null
                        ? `${formatBytes(it.rightSize)} · ${formatDateMs(it.rightModifiedMs || 0)}`
                        : '-'}
                    </td>
                    <td className="py-2 px-3 text-right whitespace-nowrap space-x-1">
                      {it.leftPath && it.status === 'left_only' && (
                        <button
                          type="button"
                          onClick={() => void handleCopyItem(it, 'toRight')}
                          title={t.diff.copyToRight}
                          className="inline-flex items-center gap-1 px-2 py-1 rounded-lg border border-slate-200 dark:border-slate-700 hover:bg-slate-100 dark:hover:bg-slate-800 text-[11px] font-semibold"
                        >
                          <ArrowRight className="w-3 h-3 text-brand" />
                          {t.diff.copyToRight}
                        </button>
                      )}
                      {it.rightPath && it.status === 'right_only' && (
                        <button
                          type="button"
                          onClick={() => void handleCopyItem(it, 'toLeft')}
                          title={t.diff.copyToLeft}
                          className="inline-flex items-center gap-1 px-2 py-1 rounded-lg border border-slate-200 dark:border-slate-700 hover:bg-slate-100 dark:hover:bg-slate-800 text-[11px] font-semibold"
                        >
                          <ArrowLeft className="w-3 h-3 text-brand" />
                          {t.diff.copyToLeft}
                        </button>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      </div>
    </div>
  );
};
