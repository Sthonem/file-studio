import React, { useEffect, useState } from 'react';
import { Check, X } from 'lucide-react';
import { tauriApi } from '../../api/tauri';
import { useApp } from '../../context/AppContext';
import type { BatchRenameRule, RenamePreviewItem } from '../../types';

interface Props {
  paths: string[];
  onClose: () => void;
  onApplied: () => void;
}

export const BatchRenameModal: React.FC<Props> = ({ paths, onClose, onApplied }) => {
  const { t, notify } = useApp();
  const [rule, setRule] = useState<BatchRenameRule>({
    find: '',
    replace: '',
    useRegex: false,
    caseSensitive: false,
    prefix: '',
    suffix: '',
    addCounter: false,
    counterStart: 1,
    counterPad: 2,
    counterPosition: 'suffix',
    caseMode: 'keep',
  });
  const [preview, setPreview] = useState<RenamePreviewItem[]>([]);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let active = true;
    const run = async () => {
      try {
        const res = await tauriApi.previewBatchRename(paths, rule);
        if (active) {
          setPreview(res);
          setError('');
        }
      } catch (err: any) {
        if (active) setError(err?.message || String(err));
      }
    };
    void run();
    return () => {
      active = false;
    };
  }, [paths, rule]);

  const hasConflict = preview.some((p) => Boolean(p.conflict));
  const changedItems = preview.filter((p) => p.changed && !p.conflict);

  const handleApply = async () => {
    if (hasConflict || changedItems.length === 0) return;
    setBusy(true);
    try {
      const res = await tauriApi.applyBatchRename(
        changedItems.map((i) => ({ originalPath: i.originalPath, newPath: i.newPath }))
      );
      if (res.errors.length > 0) {
        notify('error', res.errors[0]);
      } else {
        notify('success', `${res.okCount} ${t.common.files}`);
      }
      onApplied();
      onClose();
    } catch (err: any) {
      notify('error', err?.message || String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 bg-slate-950/70 backdrop-blur-sm flex items-center justify-center p-4" onClick={onClose}>
      <div
        className="w-full max-w-4xl max-h-[88vh] flex flex-col rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 shadow-2xl overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="px-5 py-3.5 border-b border-slate-200 dark:border-slate-800 flex items-center justify-between">
          <h3 className="text-sm font-extrabold text-slate-900 dark:text-white">
            {t.batchRename.title.replace('{count}', String(paths.length))}
          </h3>
          <button type="button" onClick={onClose} className="p-1.5 rounded-lg hover:bg-slate-100 dark:hover:bg-slate-800">
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="p-4 border-b border-slate-200 dark:border-slate-800 grid grid-cols-2 md:grid-cols-4 gap-3 text-xs">
          <div>
            <label className="block font-semibold text-slate-500 mb-1">{t.batchRename.find}</label>
            <input
              type="text"
              value={rule.find}
              onChange={(e) => setRule((r) => ({ ...r, find: e.target.value }))}
              className="w-full rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-2.5 py-1.5"
            />
          </div>
          <div>
            <label className="block font-semibold text-slate-500 mb-1">{t.batchRename.replace}</label>
            <input
              type="text"
              value={rule.replace}
              onChange={(e) => setRule((r) => ({ ...r, replace: e.target.value }))}
              className="w-full rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-2.5 py-1.5"
            />
          </div>
          <div>
            <label className="block font-semibold text-slate-500 mb-1">{t.batchRename.prefix}</label>
            <input
              type="text"
              value={rule.prefix}
              onChange={(e) => setRule((r) => ({ ...r, prefix: e.target.value }))}
              className="w-full rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-2.5 py-1.5"
            />
          </div>
          <div>
            <label className="block font-semibold text-slate-500 mb-1">{t.batchRename.suffix}</label>
            <input
              type="text"
              value={rule.suffix}
              onChange={(e) => setRule((r) => ({ ...r, suffix: e.target.value }))}
              className="w-full rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-2.5 py-1.5"
            />
          </div>

          <div className="flex items-center gap-3">
            <label className="inline-flex items-center gap-1.5 cursor-pointer">
              <input
                type="checkbox"
                checked={rule.useRegex}
                onChange={(e) => setRule((r) => ({ ...r, useRegex: e.target.checked }))}
                className="accent-brand"
              />
              {t.batchRename.useRegex}
            </label>
            <label className="inline-flex items-center gap-1.5 cursor-pointer">
              <input
                type="checkbox"
                checked={rule.caseSensitive}
                onChange={(e) => setRule((r) => ({ ...r, caseSensitive: e.target.checked }))}
                className="accent-brand"
              />
              {t.batchRename.caseSensitive}
            </label>
          </div>

          <div>
            <label className="block font-semibold text-slate-500 mb-1">{t.batchRename.caseMode}</label>
            <select
              value={rule.caseMode}
              onChange={(e) => setRule((r) => ({ ...r, caseMode: e.target.value as BatchRenameRule['caseMode'] }))}
              className="w-full rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-2.5 py-1.5"
            >
              <option value="keep">{t.batchRename.caseKeep}</option>
              <option value="lower">{t.batchRename.caseLower}</option>
              <option value="upper">{t.batchRename.caseUpper}</option>
              <option value="title">{t.batchRename.caseTitle}</option>
            </select>
          </div>

          <div className="col-span-2 flex flex-wrap items-center gap-3">
            <label className="inline-flex items-center gap-1.5 cursor-pointer font-semibold">
              <input
                type="checkbox"
                checked={rule.addCounter}
                onChange={(e) => setRule((r) => ({ ...r, addCounter: e.target.checked }))}
                className="accent-brand"
              />
              {t.batchRename.addCounter}
            </label>
            {rule.addCounter && (
              <>
                <input
                  type="number"
                  min={0}
                  value={rule.counterStart}
                  onChange={(e) => setRule((r) => ({ ...r, counterStart: Math.max(0, Number(e.target.value) || 0) }))}
                  className="w-16 rounded-lg border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-2 py-1"
                  title={t.batchRename.startNum}
                />
                <input
                  type="number"
                  min={1}
                  max={6}
                  value={rule.counterPad}
                  onChange={(e) => setRule((r) => ({ ...r, counterPad: Math.max(1, Math.min(6, Number(e.target.value) || 2)) }))}
                  className="w-14 rounded-lg border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-2 py-1"
                  title={t.batchRename.digits}
                />
                <select
                  value={rule.counterPosition}
                  onChange={(e) => setRule((r) => ({ ...r, counterPosition: e.target.value as 'prefix' | 'suffix' }))}
                  className="rounded-lg border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-2 py-1"
                >
                  <option value="suffix">{t.batchRename.posSuffix}</option>
                  <option value="prefix">{t.batchRename.posPrefix}</option>
                </select>
              </>
            )}
          </div>
        </div>

        {error && <div className="px-4 py-2 bg-red-50 text-red-700 text-xs">{error}</div>}

        <div className="flex-1 overflow-auto p-4">
          <table className="w-full text-xs text-left border-collapse">
            <thead className="bg-slate-50 dark:bg-slate-800 text-[11px] font-bold uppercase text-slate-500">
              <tr>
                <th className="py-2 px-3">{t.batchRename.origCol}</th>
                <th className="py-2 px-3">{t.batchRename.newCol}</th>
                <th className="py-2 px-3">{t.batchRename.statusCol}</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-slate-100 dark:divide-slate-800">
              {preview.map((row) => (
                <tr key={row.originalPath}>
                  <td className="py-1.5 px-3 font-mono text-slate-500">{row.originalName}</td>
                  <td className={`py-1.5 px-3 font-mono font-semibold ${row.changed ? 'text-brand' : 'text-slate-600 dark:text-slate-300'}`}>
                    {row.newName}
                  </td>
                  <td className="py-1.5 px-3">
                    {row.conflict ? (
                      <span className="text-red-600 font-bold">{row.conflict}</span>
                    ) : row.changed ? (
                      <span className="text-emerald-600 font-semibold">{t.batchRename.ready}</span>
                    ) : (
                      <span className="text-slate-400">{t.batchRename.unchanged}</span>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>

        <div className="px-5 py-3 border-t border-slate-200 dark:border-slate-800 flex justify-end gap-2">
          <button
            type="button"
            onClick={onClose}
            className="px-4 py-2 rounded-xl border border-slate-200 dark:border-slate-700 text-xs font-semibold"
          >
            {t.common.cancel}
          </button>
          <button
            type="button"
            disabled={busy || hasConflict || changedItems.length === 0}
            onClick={() => void handleApply()}
            className="inline-flex items-center gap-1.5 px-4 py-2 rounded-xl bg-brand hover:bg-brand-hover disabled:opacity-50 text-white text-xs font-bold"
          >
            <Check className="w-3.5 h-3.5" />
            {t.batchRename.applyBtn} ({changedItems.length})
          </button>
        </div>
      </div>
    </div>
  );
};
