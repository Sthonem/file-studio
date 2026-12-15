import React, { useEffect, useMemo, useState } from 'react';
import { ArrowUp, CloudOff, Eye, FolderOpen, HardDrive, PieChart, Shield, Trash2 } from 'lucide-react';
import { tauriApi } from '../api/tauri';
import { useApp } from '../context/AppContext';
import type { DiskXRayResult, TaskProgressPayload, TreeNode } from '../types';
import { formatBytes, formatDateMs, formatDuration } from '../utils/format';
import { computeSquarifiedTreemap } from '../utils/treemap';

type XRayTab = 'map' | 'topFiles' | 'extensions' | 'devFolders';

export const DiskXRayView: React.FC = () => {
  const { t, lang, drives, openQuickLook, openInExplorer, notify } = useApp();
  const [rootPath, setRootPath] = useState('');
  const [scanning, setScanning] = useState(false);
  const [progress, setProgress] = useState<TaskProgressPayload | null>(null);
  const [result, setResult] = useState<DiskXRayResult | null>(null);
  const [zoomStack, setZoomStack] = useState<TreeNode[]>([]);
  const [hovered, setHovered] = useState<TreeNode | null>(null);
  const [tab, setTab] = useState<XRayTab>('map');
  const [tileMenu, setTileMenu] = useState<{ x: number; y: number; node: TreeNode } | null>(null);

  useEffect(() => {
    if (!tileMenu) return;
    const close = () => setTileMenu(null);
    window.addEventListener('click', close);
    return () => window.removeEventListener('click', close);
  }, [tileMenu]);

  useEffect(() => {
    if (!rootPath && drives.length > 0) {
      setRootPath(drives[0].mountPoint);
    }
  }, [drives, rootPath]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void tauriApi.onProgress((p) => {
      if (p.task === 'disk_xray') setProgress(p);
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  const handleScan = async (overridePath?: string) => {
    const target = overridePath || rootPath;
    if (!target) return;
    setScanning(true);
    setProgress(null);
    setHovered(null);
    try {
      const res = await tauriApi.scanDiskUsage(target, 4);
      setResult(res);
      setZoomStack([res.root]);
    } catch (err: any) {
      notify('error', err?.message || String(err));
    } finally {
      setScanning(false);
    }
  };

  const activeNode = zoomStack[zoomStack.length - 1] || result?.root || null;
  const treemapRects = useMemo(() => {
    if (!activeNode) return [];
    return computeSquarifiedTreemap(activeNode.children, 0, 0, 960, 440);
  }, [activeNode]);

  const handleTrashSingle = async (targetPath: string) => {
    try {
      const res = await tauriApi.executeCleanup([targetPath], true);
      if (res.failed.length > 0) notify('error', res.failed[0]);
      else {
        notify('success', t.cleaner.cleanedSummary.replace('{count}', String(res.deletedCount)).replace('{size}', formatBytes(res.freedBytes)));
        void handleScan();
      }
    } catch (err: any) {
      notify('error', err?.message || String(err));
    }
  };

  return (
    <div className="h-full flex flex-col p-5 gap-4 overflow-hidden max-w-7xl mx-auto">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-xl font-extrabold text-slate-900 dark:text-white flex items-center gap-2">
            <PieChart className="w-5 h-5 text-brand" />
            {t.xray.title}
          </h2>
          <p className="text-xs text-slate-500 mt-0.5">{t.xray.subtitle}</p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <input
            type="text"
            value={rootPath}
            onChange={(e) => setRootPath(e.target.value)}
            className="w-72 rounded-xl border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 px-3 py-1.5 text-xs font-mono"
          />
          <button
            type="button"
            onClick={async () => {
              const p = await tauriApi.pickFolder(t.common.selectFolder);
              if (p) setRootPath(p);
            }}
            className="px-3 py-1.5 rounded-xl border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 text-xs font-semibold"
          >
            <FolderOpen className="w-3.5 h-3.5 inline mr-1 text-brand" />
            {t.common.selectFolder}
          </button>
          {scanning ? (
            <button
              type="button"
              onClick={() => void tauriApi.cancelActiveTask()}
              className="px-4 py-1.5 rounded-xl bg-red-600 text-white text-xs font-bold"
            >
              {t.common.cancel}
            </button>
          ) : (
            <button
              type="button"
              disabled={!rootPath}
              onClick={() => void handleScan()}
              className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-xl bg-brand hover:bg-brand-hover disabled:opacity-50 text-white text-xs font-bold"
            >
              <HardDrive className="w-3.5 h-3.5" />
              {t.xray.scanBtn}
            </button>
          )}
        </div>
      </div>

      {scanning && progress && (
        <div className="rounded-xl border border-brand/30 bg-brand-soft px-4 py-2 text-xs font-mono text-brand">
          {progress.scanned} dosya tarandı · {progress.detail}
        </div>
      )}

      {result && (
        <>
          {/* KPI Cards */}
          <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
            <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-3">
              <div className="text-[11px] text-slate-500 font-semibold">{t.xray.localDiskUsed}</div>
              <div className="text-lg font-extrabold text-brand mt-0.5">{formatBytes(result.totalDiskBytes)}</div>
            </div>
            <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-3">
              <div className="text-[11px] text-slate-500 font-semibold flex items-center gap-1">
                <CloudOff className="w-3.5 h-3.5 text-sky-500" />
                {t.xray.cloudStubs}
              </div>
              <div className="text-lg font-extrabold text-sky-600 mt-0.5">
                {result.cloudFileCount} ({formatBytes(result.cloudLogicalBytes)})
              </div>
            </div>
            <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-3">
              <div className="text-[11px] text-slate-500 font-semibold">{t.xray.totalFiles}</div>
              <div className="text-lg font-extrabold text-slate-900 dark:text-white mt-0.5">
                {result.totalFiles.toLocaleString()} / {result.totalDirs.toLocaleString()}
              </div>
            </div>
            <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-3">
              <div className="text-[11px] text-slate-500 font-semibold">{t.xray.scanTime}</div>
              <div className="text-lg font-extrabold font-mono text-slate-900 dark:text-white mt-0.5">{formatDuration(result.elapsedMs, lang)}</div>
            </div>
          </div>

          {/* Tabs */}
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="inline-flex rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-1 text-xs font-bold gap-1">
              {([
                ['map', t.xray.tabMap],
                ['topFiles', `${t.xray.tabTopFiles} (${result.topFiles.length})`],
                ['extensions', t.xray.tabExtensions],
                ['devFolders', `${t.xray.tabDevFolders} (${result.heavyDevFolders.length})`],
              ] as Array<[XRayTab, string]>).map(([id, lbl]) => (
                <button
                  key={id}
                  type="button"
                  onClick={() => setTab(id)}
                  className={`px-3 py-1.5 rounded-lg transition-colors ${
                    tab === id ? 'bg-brand text-white' : 'text-slate-600 dark:text-slate-300 hover:bg-slate-100 dark:hover:bg-slate-800'
                  }`}
                >
                  {lbl}
                </button>
              ))}
            </div>

            {tab === 'map' && zoomStack.length > 1 && (
              <button
                type="button"
                onClick={() => setZoomStack((s) => s.slice(0, -1))}
                className="inline-flex items-center gap-1 px-3 py-1.5 rounded-xl border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 text-xs font-bold"
              >
                <ArrowUp className="w-3.5 h-3.5" />
                {t.xray.zoomUp}
              </button>
            )}
          </div>

          <div className="flex-1 min-h-0 overflow-auto rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4">
            {tab === 'map' && activeNode && (
              <div className="space-y-3">
                <div className="flex items-center justify-between text-xs">
                  <div className="flex flex-wrap items-center gap-1 font-mono text-slate-600 dark:text-slate-300">
                    {zoomStack.map((node, idx) => (
                      <React.Fragment key={`${node.path}-${idx}`}>
                        {idx > 0 && <span>/</span>}
                        <button
                          type="button"
                          onClick={() => setZoomStack((s) => s.slice(0, idx + 1))}
                          className="px-1.5 py-0.5 rounded hover:bg-slate-100 dark:hover:bg-slate-800 font-bold"
                        >
                          {node.name} ({formatBytes(node.diskBytes)})
                        </button>
                      </React.Fragment>
                    ))}
                  </div>
                  {hovered && (
                    <span className="font-mono text-brand font-bold">
                      {hovered.name} · {formatBytes(hovered.diskBytes)} ({hovered.fileCount} {t.common.files})
                    </span>
                  )}
                </div>

                <svg viewBox="0 0 960 440" className="w-full h-[380px] rounded-xl overflow-hidden bg-slate-950/5 dark:bg-slate-950">
                  {treemapRects.map((rect, i) => (
                    <g
                      key={`${rect.node.path}-${i}`}
                      onMouseEnter={() => setHovered(rect.node)}
                      onContextMenu={(e) => {
                        e.preventDefault();
                        setTileMenu({
                          x: Math.min(e.clientX, window.innerWidth - 230),
                          y: Math.min(e.clientY, window.innerHeight - 210),
                          node: rect.node,
                        });
                      }}
                      onClick={() => {
                        if (rect.node.isDir && rect.node.children.length > 0) {
                          setZoomStack((s) => [...s, rect.node]);
                        }
                      }}
                      className={rect.node.isDir && rect.node.children.length > 0 ? 'cursor-pointer' : 'cursor-default'}
                    >
                      <rect
                        x={rect.x + 1}
                        y={rect.y + 1}
                        width={Math.max(0, rect.w - 2)}
                        height={Math.max(0, rect.h - 2)}
                        rx={4}
                        fill={rect.color}
                        fillOpacity={0.86}
                        stroke="rgba(15,23,42,0.4)"
                        strokeWidth={1}
                      />
                      {rect.w > 78 && rect.h > 30 && (
                        <text x={rect.x + 8} y={rect.y + 18} fill="#ffffff" fontSize="11" fontWeight="700">
                          {rect.node.name.slice(0, Math.floor((rect.w - 14) / 7))}
                        </text>
                      )}
                      {rect.w > 78 && rect.h > 46 && (
                        <text x={rect.x + 8} y={rect.y + 34} fill="rgba(255,255,255,0.85)" fontSize="10" fontFamily="monospace">
                          {formatBytes(rect.node.diskBytes)}
                        </text>
                      )}
                    </g>
                  ))}
                </svg>
                <p className="text-[11px] text-slate-400">{t.xray.treemapHint}</p>
              </div>
            )}

            {tab === 'topFiles' && (
              <table className="w-full text-xs text-left border-collapse">
                <thead className="bg-slate-50 dark:bg-slate-800 text-[11px] uppercase text-slate-500">
                  <tr>
                    <th className="py-2 px-3">{t.explorer.nameCol}</th>
                    <th className="py-2 px-3 text-right">{t.explorer.sizeCol}</th>
                    <th className="py-2 px-3">{t.explorer.modifiedCol}</th>
                    <th className="py-2 px-3 text-right"></th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-slate-100 dark:divide-slate-800">
                  {result.topFiles.map((f) => (
                    <tr key={f.path} className="hover:bg-slate-50 dark:hover:bg-slate-800/40">
                      <td className="py-2 px-3 max-w-md">
                        <div className="font-bold truncate flex items-center gap-1.5">
                          <span className="truncate">{f.name}</span>
                          {f.protected && (
                            <span className="px-1.5 py-0.5 rounded bg-amber-100 dark:bg-amber-950 text-amber-700 dark:text-amber-300 text-[10px] font-semibold shrink-0">
                              {t.xray.protectedHint}
                            </span>
                          )}
                        </div>
                        <div className="text-[11px] font-mono text-slate-400 truncate">{f.parent}</div>
                      </td>
                      <td className="py-2 px-3 text-right font-mono font-bold text-brand whitespace-nowrap">{formatBytes(f.size)}</td>
                      <td className="py-2 px-3 font-mono text-slate-500 whitespace-nowrap">{formatDateMs(f.modifiedMs)}</td>
                      <td className="py-2 px-3 text-right whitespace-nowrap space-x-1">
                        <button type="button" onClick={() => openQuickLook(f.path, result.topFiles.map((x) => x.path))} className="p-1.5 rounded-lg border border-slate-200 dark:border-slate-700">
                          <Eye className="w-3.5 h-3.5 text-brand" />
                        </button>
                        <button type="button" onClick={() => void tauriApi.revealInExplorer(f.path)} className="p-1.5 rounded-lg border border-slate-200 dark:border-slate-700">
                          <FolderOpen className="w-3.5 h-3.5" />
                        </button>
                        {f.protected ? (
                          <span
                            title={t.xray.systemProtected}
                            className="inline-flex items-center justify-center p-1.5 rounded-lg border border-amber-200 dark:border-amber-900 bg-amber-50 dark:bg-amber-950/60 text-amber-600 dark:text-amber-400 align-middle"
                          >
                            <Shield className="w-3.5 h-3.5" />
                          </span>
                        ) : (
                          <button type="button" onClick={() => void handleTrashSingle(f.path)} className="p-1.5 rounded-lg border border-red-200 dark:border-red-900 text-red-600">
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}

            {tab === 'extensions' && (
              <table className="w-full text-xs text-left border-collapse">
                <thead className="bg-slate-50 dark:bg-slate-800 text-[11px] uppercase text-slate-500">
                  <tr>
                    <th className="py-2 px-3">Ext</th>
                    <th className="py-2 px-3">{t.explorer.typeCol}</th>
                    <th className="py-2 px-3 text-right">{t.common.files}</th>
                    <th className="py-2 px-3 text-right">{t.explorer.sizeCol}</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-slate-100 dark:divide-slate-800">
                  {result.byExtension.map((ex) => (
                    <tr key={ex.ext}>
                      <td className="py-2 px-3 font-mono font-bold">{ex.ext}</td>
                      <td className="py-2 px-3 text-slate-500">{ex.category}</td>
                      <td className="py-2 px-3 text-right font-mono">{ex.fileCount.toLocaleString()}</td>
                      <td className="py-2 px-3 text-right font-mono font-bold text-brand">{formatBytes(ex.totalBytes)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}

            {tab === 'devFolders' && (
              result.heavyDevFolders.length === 0 ? (
                <div className="py-12 text-center text-xs text-slate-400">{t.xray.devHintEmpty}</div>
              ) : (
                <table className="w-full text-xs text-left border-collapse">
                  <thead className="bg-slate-50 dark:bg-slate-800 text-[11px] uppercase text-slate-500">
                    <tr>
                      <th className="py-2 px-3">{t.explorer.nameCol}</th>
                      <th className="py-2 px-3">{t.explorer.typeCol}</th>
                      <th className="py-2 px-3 text-right">{t.explorer.sizeCol}</th>
                      <th className="py-2 px-3 text-right"></th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-slate-100 dark:divide-slate-800">
                    {result.heavyDevFolders.map((hf) => (
                      <tr key={hf.path} className="hover:bg-slate-50 dark:hover:bg-slate-800/40">
                        <td className="py-2 px-3 max-w-md">
                          <div className="font-bold">{hf.name}</div>
                          <div className="text-[11px] font-mono text-slate-400 truncate">{hf.path}</div>
                        </td>
                        <td className="py-2 px-3">
                          <span className="px-2 py-0.5 rounded bg-amber-100 dark:bg-amber-950 text-amber-800 dark:text-amber-300 text-[10px] font-bold">
                            {hf.kind}
                          </span>
                        </td>
                        <td className="py-2 px-3 text-right font-mono font-bold text-brand whitespace-nowrap">
                          {formatBytes(hf.diskBytes)} ({hf.fileCount})
                        </td>
                        <td className="py-2 px-3 text-right whitespace-nowrap space-x-1">
                          <button type="button" onClick={() => void tauriApi.revealInExplorer(hf.path)} className="p-1.5 rounded-lg border border-slate-200 dark:border-slate-700">
                            <FolderOpen className="w-3.5 h-3.5" />
                          </button>
                          <button type="button" onClick={() => void handleTrashSingle(hf.path)} className="p-1.5 rounded-lg border border-red-200 dark:border-red-900 text-red-600">
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )
            )}
          </div>
        </>
      )}

      {tileMenu && (
        <div
          style={{ left: Math.max(8, tileMenu.x), top: Math.max(8, tileMenu.y) }}
          onClick={(e) => e.stopPropagation()}
          className="fixed z-50 w-56 rounded-xl border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 shadow-2xl py-1.5 text-xs"
        >
          <div className="px-3 py-1 text-[11px] font-bold text-slate-400 truncate border-b border-slate-100 dark:border-slate-800 mb-1">
            {tileMenu.node.name} ({formatBytes(tileMenu.node.diskBytes)})
          </div>
          {tileMenu.node.isDir && tileMenu.node.children.length > 0 && (
            <button
              type="button"
              onClick={() => {
                const n = tileMenu.node;
                setTileMenu(null);
                setZoomStack((s) => [...s, n]);
              }}
              className="w-full text-left px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800 font-semibold"
            >
              {t.xray.zoomIn}
            </button>
          )}
          {tileMenu.node.isDir ? (
            <button
              type="button"
              onClick={() => {
                const p = tileMenu.node.path;
                setTileMenu(null);
                openInExplorer(p);
              }}
              className="w-full text-left px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800 font-semibold text-brand"
            >
              {t.xray.openInExplorer}
            </button>
          ) : (
            <button
              type="button"
              onClick={() => {
                const p = tileMenu.node.path;
                setTileMenu(null);
                openQuickLook(p, [p]);
              }}
              className="w-full text-left px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800 font-semibold"
            >
              {t.explorer.quickLookBtn}
            </button>
          )}
          <button
            type="button"
            onClick={() => {
              const p = tileMenu.node.path;
              setTileMenu(null);
              void tauriApi.revealInExplorer(p);
            }}
            className="w-full text-left px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-slate-800"
          >
            {t.common.reveal}
          </button>
          {!tileMenu.node.protected && (
            <>
              <div className="my-1 border-t border-slate-100 dark:border-slate-800" />
              <button
                type="button"
                onClick={() => {
                  const p = tileMenu.node.path;
                  setTileMenu(null);
                  void handleTrashSingle(p);
                }}
                className="w-full text-left px-3 py-1.5 hover:bg-red-50 dark:hover:bg-red-950/40 text-red-600 font-semibold"
              >
                {t.common.deleteSafe}
              </button>
            </>
          )}
        </div>
      )}
    </div>
  );
};
