import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  Archive,
  ChevronLeft,
  ChevronRight,
  CloudOff,
  ExternalLink,
  FileSpreadsheet,
  FileText,
  FolderOpen,
  Hash,
  Music,
  Send,
  X,
} from 'lucide-react';
import * as pdfjsLib from 'pdfjs-dist';
import pdfWorkerUrl from 'pdfjs-dist/build/pdf.worker.min.mjs?url';
import { tauriApi } from '../../api/tauri';
import { useApp } from '../../context/AppContext';
import type { FileHashResult, QuickLookPreview } from '../../types';
import { formatBytes, formatDateMs } from '../../utils/format';

pdfjsLib.GlobalWorkerOptions.workerSrc = pdfWorkerUrl;

function base64ToUint8Array(b64: string): Uint8Array {
  const raw = atob(b64);
  const out = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) {
    out[i] = raw.charCodeAt(i);
  }
  return out;
}

function renderMarkdownSafe(md: string): React.ReactNode {
  const lines = md.split(/\r?\n/);
  const nodes: React.ReactNode[] = [];
  let inCode = false;
  let codeBuf: string[] = [];

  lines.forEach((line, idx) => {
    if (line.trim().startsWith('```')) {
      if (inCode) {
        nodes.push(
          <pre key={`code-${idx}`} className="p-3 rounded-xl bg-slate-900 text-slate-100 text-xs font-mono overflow-x-auto my-2">
            {codeBuf.join('\n')}
          </pre>
        );
        codeBuf = [];
        inCode = false;
      } else {
        inCode = true;
      }
      return;
    }
    if (inCode) {
      codeBuf.push(line);
      return;
    }
    if (/^---+$/.test(line.trim())) {
      nodes.push(<hr key={idx} className="my-3 border-slate-200 dark:border-slate-700" />);
    } else if (line.startsWith('### ')) {
      nodes.push(<h4 key={idx} className="text-sm font-bold mt-3 mb-1">{line.slice(4)}</h4>);
    } else if (line.startsWith('## ')) {
      nodes.push(<h3 key={idx} className="text-base font-extrabold mt-4 mb-1.5">{line.slice(3)}</h3>);
    } else if (line.startsWith('# ')) {
      nodes.push(<h2 key={idx} className="text-lg font-extrabold mt-4 mb-2 border-b border-slate-200 dark:border-slate-800 pb-1">{line.slice(2)}</h2>);
    } else if (/^\s*[-*]\s+/.test(line)) {
      nodes.push(<div key={idx} className="pl-4 text-xs leading-relaxed">• {line.replace(/^\s*[-*]\s+/, '')}</div>);
    } else if (line.trim() === '') {
      nodes.push(<div key={idx} className="h-2" />);
    } else {
      nodes.push(<p key={idx} className="text-xs leading-relaxed">{line}</p>);
    }
  });

  if (inCode && codeBuf.length > 0) {
    nodes.push(
      <pre key="code-tail" className="p-3 rounded-xl bg-slate-900 text-slate-100 text-xs font-mono overflow-x-auto my-2">
        {codeBuf.join('\n')}
      </pre>
    );
  }
  return <div className="space-y-0.5 text-slate-800 dark:text-slate-200">{nodes}</div>;
}

export const QuickLookModal: React.FC = () => {
  const {
    t,
    quickLook,
    openQuickLook,
    closeQuickLook,
    openInArchiveStudio,
    docStudioInfo,
    sendToDocumentStudio,
    notify,
  } = useApp();
  const [preview, setPreview] = useState<QuickLookPreview | null>(null);
  const [loading, setLoading] = useState(false);
  const [errMsg, setErrMsg] = useState('');
  const [hashRes, setHashRes] = useState<FileHashResult | null>(null);
  const [mdRaw, setMdRaw] = useState(false);
  const [pdfPage, setPdfPage] = useState(1);
  const [pdfTotalPages, setPdfTotalPages] = useState(0);
  const pdfDocRef = useRef<any>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  const loadPreview = useCallback(async (filePath: string, allowCloud = false, sheetName?: string) => {
    setLoading(true);
    setErrMsg('');
    setHashRes(null);
    setPdfPage(1);
    setPdfTotalPages(0);
    pdfDocRef.current = null;
    try {
      const res = await tauriApi.inspectFilePreview(filePath, allowCloud, sheetName);
      setPreview(res);
    } catch (err: any) {
      setErrMsg(err?.message || String(err));
      setPreview(null);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (!quickLook) {
      setPreview(null);
      return;
    }
    void loadPreview(quickLook.path, false);
  }, [quickLook, loadPreview]);

  // Render PDF page via bundled pdfjs-dist worker
  useEffect(() => {
    if (!preview || preview.previewKind !== 'pdf' || !preview.pdfBase64) return;
    let cancelled = false;

    const renderPdf = async () => {
      try {
        if (!pdfDocRef.current) {
          const bytes = base64ToUint8Array(preview.pdfBase64!);
          const loadingTask = pdfjsLib.getDocument({ data: bytes });
          const doc = await loadingTask.promise;
          if (cancelled) return;
          pdfDocRef.current = doc;
          setPdfTotalPages(doc.numPages);
        }
        const doc = pdfDocRef.current;
        const pageNo = Math.max(1, Math.min(pdfPage, doc.numPages));
        const page = await doc.getPage(pageNo);
        if (cancelled) return;
        const canvas = canvasRef.current;
        if (!canvas) return;
        const viewport = page.getViewport({ scale: 1.35 });
        const ctx = canvas.getContext('2d');
        if (!ctx) return;
        canvas.width = Math.ceil(viewport.width);
        canvas.height = Math.ceil(viewport.height);
        await page.render({ canvasContext: ctx, viewport }).promise;
      } catch {
        // Fallback to extracted text snippet cleanly
      }
    };

    void renderPdf();
    return () => {
      cancelled = true;
    };
  }, [preview, pdfPage]);

  const currentIdx = quickLook ? quickLook.siblings.indexOf(quickLook.path) : -1;
  const hasPrev = Boolean(quickLook && currentIdx > 0);
  const hasNext = Boolean(quickLook && currentIdx >= 0 && currentIdx < quickLook.siblings.length - 1);

  const stepSibling = useCallback(
    (delta: -1 | 1) => {
      if (!quickLook) return;
      const idx = quickLook.siblings.indexOf(quickLook.path);
      if (idx < 0) return;
      const nextIdx = idx + delta;
      if (nextIdx >= 0 && nextIdx < quickLook.siblings.length) {
        openQuickLook(quickLook.siblings[nextIdx], quickLook.siblings);
      }
    },
    [quickLook, openQuickLook]
  );

  useEffect(() => {
    if (!quickLook) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' || e.key === ' ') {
        e.preventDefault();
        closeQuickLook();
      } else if (e.key === 'ArrowLeft' && hasPrev) {
        e.preventDefault();
        stepSibling(-1);
      } else if (e.key === 'ArrowRight' && hasNext) {
        e.preventDefault();
        stepSibling(1);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [quickLook, closeQuickLook, hasPrev, hasNext, stepSibling]);

  if (!quickLook) return null;

  const handleComputeHash = async () => {
    try {
      const h = await tauriApi.computeFileHash(quickLook.path);
      setHashRes(h);
    } catch (err: any) {
      notify('error', err?.message || String(err));
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 bg-slate-950/75 backdrop-blur-sm flex items-center justify-center p-4"
      onClick={closeQuickLook}
    >
      <div
        className="w-full max-w-5xl max-h-[90vh] flex flex-col rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 shadow-2xl overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="px-4 py-3 border-b border-slate-200 dark:border-slate-800 flex items-center justify-between gap-3 bg-slate-50 dark:bg-slate-950">
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-2">
              <span className="text-xs font-extrabold uppercase tracking-wider px-2 py-0.5 rounded bg-brand-soft text-brand">
                {t.quickLook.title}
              </span>
              <h3 className="text-sm font-bold text-slate-900 dark:text-white truncate">{preview?.name || quickLook.path}</h3>
            </div>
            {preview && (
              <div className="text-[11px] text-slate-500 font-mono mt-0.5 flex flex-wrap gap-3">
                <span>{formatBytes(preview.size)}</span>
                <span>{formatDateMs(preview.modifiedMs)}</span>
                {preview.pageCount !== null && <span>{preview.pageCount} s.</span>}
                {preview.lineCount !== null && <span>{preview.lineCount} satır</span>}
                <span className="truncate max-w-md">{preview.path}</span>
              </div>
            )}
          </div>

          <div className="flex items-center gap-1.5 shrink-0">
            {hasPrev && (
              <button
                type="button"
                onClick={() => stepSibling(-1)}
                title={t.quickLook.prevFile}
                className="p-1.5 rounded-lg border border-slate-200 dark:border-slate-700 hover:bg-slate-100 dark:hover:bg-slate-800"
              >
                <ChevronLeft className="w-4 h-4" />
              </button>
            )}
            {hasNext && (
              <button
                type="button"
                onClick={() => stepSibling(1)}
                title={t.quickLook.nextFile}
                className="p-1.5 rounded-lg border border-slate-200 dark:border-slate-700 hover:bg-slate-100 dark:hover:bg-slate-800"
              >
                <ChevronRight className="w-4 h-4" />
              </button>
            )}
            {preview?.previewKind === 'archive' && (
              <button
                type="button"
                onClick={() => {
                  const target = preview.path;
                  closeQuickLook();
                  openInArchiveStudio(target);
                }}
                className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-amber-600 hover:bg-amber-700 text-white text-xs font-bold"
              >
                <Archive className="w-3.5 h-3.5" />
                {t.explorer.openInArchiveStudio}
              </button>
            )}
            <button
              type="button"
              onClick={() => void tauriApi.openItem(quickLook.path)}
              className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border border-slate-200 dark:border-slate-700 text-xs font-semibold hover:bg-slate-100 dark:hover:bg-slate-800"
            >
              <ExternalLink className="w-3.5 h-3.5" />
              {t.common.open}
            </button>
            <button
              type="button"
              onClick={() => void tauriApi.revealInExplorer(quickLook.path)}
              className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border border-slate-200 dark:border-slate-700 text-xs font-semibold hover:bg-slate-100 dark:hover:bg-slate-800"
            >
              <FolderOpen className="w-3.5 h-3.5" />
              {t.common.reveal}
            </button>
            {docStudioInfo.installed && (
              <button
                type="button"
                onClick={() => void sendToDocumentStudio('open', [quickLook.path])}
                className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-brand hover:bg-brand-hover text-white text-xs font-bold"
              >
                <Send className="w-3.5 h-3.5" />
                Document Studio
              </button>
            )}
            <button
              type="button"
              onClick={closeQuickLook}
              className="p-1.5 rounded-lg text-slate-500 hover:bg-slate-200 dark:hover:bg-slate-800"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Body */}
        <div className="flex-1 overflow-auto p-4 bg-slate-50 dark:bg-slate-950/60">
          {loading && <div className="py-16 text-center text-sm text-slate-500">{t.common.loading}</div>}
          {!loading && errMsg && (
            <div className="p-4 rounded-xl bg-red-50 dark:bg-red-950/40 border border-red-200 dark:border-red-900 text-xs text-red-700 dark:text-red-300">
              {errMsg}
            </div>
          )}

          {!loading && !errMsg && preview?.previewKind === 'cloud_placeholder' && (
            <div className="max-w-lg mx-auto my-10 rounded-2xl border border-sky-200 dark:border-sky-900 bg-sky-50 dark:bg-sky-950/40 p-6 text-center space-y-3">
              <CloudOff className="w-10 h-10 text-sky-600 mx-auto" />
              <h4 className="font-bold text-slate-900 dark:text-white">{t.quickLook.cloudWarningTitle}</h4>
              <p className="text-xs text-slate-600 dark:text-slate-300">{t.quickLook.cloudWarningDesc}</p>
              <button
                type="button"
                onClick={() => void loadPreview(quickLook.path, true)}
                className="px-4 py-2 rounded-xl bg-sky-600 hover:bg-sky-700 text-white text-xs font-bold"
              >
                {t.quickLook.downloadAndPreview}
              </button>
            </div>
          )}

          {!loading && !errMsg && preview?.previewKind === 'image' && preview.dataUrl && (
            <div className="flex justify-center items-center min-h-[300px]">
              <img
                src={preview.dataUrl}
                alt={preview.name}
                className="max-w-full max-h-[68vh] rounded-xl shadow border border-slate-200 dark:border-slate-800 object-contain"
              />
            </div>
          )}

          {!loading && !errMsg && preview?.previewKind === 'pdf' && (
            <div className="space-y-3">
              {preview.pdfBase64 ? (
                <>
                  {pdfTotalPages > 1 && (
                    <div className="flex items-center justify-center gap-3 text-xs">
                      <button
                        type="button"
                        disabled={pdfPage <= 1}
                        onClick={() => setPdfPage((p) => Math.max(1, p - 1))}
                        className="px-2.5 py-1 rounded-lg border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 disabled:opacity-40"
                      >
                        ←
                      </button>
                      <span className="font-mono font-semibold">
                        {t.quickLook.pageOf.replace('{page}', String(pdfPage)).replace('{total}', String(pdfTotalPages))}
                      </span>
                      <button
                        type="button"
                        disabled={pdfPage >= pdfTotalPages}
                        onClick={() => setPdfPage((p) => Math.min(pdfTotalPages, p + 1))}
                        className="px-2.5 py-1 rounded-lg border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 disabled:opacity-40"
                      >
                        →
                      </button>
                    </div>
                  )}
                  <div className="flex justify-center">
                    <canvas
                      ref={canvasRef}
                      className="max-w-full rounded-xl shadow border border-slate-200 dark:border-slate-800 bg-white"
                    />
                  </div>
                </>
              ) : (
                <pre className="p-4 rounded-xl bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 text-xs font-mono whitespace-pre-wrap">
                  {preview.text || preview.note || t.quickLook.noPreview}
                </pre>
              )}
            </div>
          )}

          {!loading && !errMsg && preview?.previewKind === 'excel' && (
            <div className="space-y-3">
              {preview.sheets.length > 0 && (
                <div className="flex flex-wrap items-center gap-1.5">
                  <FileSpreadsheet className="w-4 h-4 text-emerald-600" />
                  <span className="text-xs font-bold text-slate-600 dark:text-slate-300">{t.quickLook.sheetLabel}</span>
                  {preview.sheets.map((s) => (
                    <button
                      key={s}
                      type="button"
                      onClick={() => void loadPreview(quickLook.path, false, s)}
                      className={`px-2.5 py-1 rounded-lg text-xs font-semibold ${
                        preview.activeSheet === s
                          ? 'bg-emerald-600 text-white'
                          : 'bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-700'
                      }`}
                    >
                      {s}
                    </button>
                  ))}
                </div>
              )}
              <div className="overflow-auto rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900">
                <table className="w-full text-[11px] font-mono border-collapse">
                  <tbody>
                    {preview.tableRows.map((row, ri) => (
                      <tr key={ri} className={ri === 0 ? 'bg-slate-100 dark:bg-slate-800 font-bold' : 'border-t border-slate-100 dark:border-slate-800'}>
                        {row.map((cell, ci) => (
                          <td key={ci} className="px-2.5 py-1.5 border-r border-slate-100 dark:border-slate-800 max-w-[220px] truncate" title={cell}>
                            {cell}
                          </td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
              {preview.truncated && <div className="text-[11px] text-amber-600">{t.quickLook.truncatedNote}</div>}
            </div>
          )}

          {!loading && !errMsg && preview?.previewKind === 'text' && (
            <div className="space-y-2">
              <div className="flex items-center justify-between gap-2">
                {preview.truncated ? (
                  <div className="text-[11px] text-amber-600 font-semibold">{t.quickLook.truncatedNote}</div>
                ) : (
                  <div />
                )}
                {preview.ext === '.md' && (
                  <div className="inline-flex rounded-lg border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 p-0.5 text-[11px] font-bold">
                    <button
                      type="button"
                      onClick={() => setMdRaw(false)}
                      className={`px-2.5 py-0.5 rounded ${!mdRaw ? 'bg-brand text-white' : 'text-slate-500'}`}
                    >
                      {t.quickLook.markdownRendered}
                    </button>
                    <button
                      type="button"
                      onClick={() => setMdRaw(true)}
                      className={`px-2.5 py-0.5 rounded ${mdRaw ? 'bg-brand text-white' : 'text-slate-500'}`}
                    >
                      {t.quickLook.markdownRaw}
                    </button>
                  </div>
                )}
              </div>
              {preview.ext === '.md' && !mdRaw ? (
                <div className="p-5 rounded-xl bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800">
                  {renderMarkdownSafe(preview.text || '')}
                </div>
              ) : (
                <pre className="p-4 rounded-xl bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 text-xs font-mono whitespace-pre-wrap break-words leading-relaxed">
                  {preview.text || ''}
                </pre>
              )}
            </div>
          )}

          {!loading && !errMsg && preview?.previewKind === 'audio' && preview.dataUrl && (
            <div className="max-w-lg mx-auto my-12 rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-6 text-center space-y-4">
              <Music className="w-10 h-10 text-brand mx-auto" />
              <div className="text-sm font-bold truncate">{preview.name}</div>
              <audio controls src={preview.dataUrl} className="w-full" />
            </div>
          )}

          {!loading && !errMsg && preview?.previewKind === 'archive' && (
            <div className="space-y-2">
              <div className="flex items-center gap-2 text-xs font-bold text-slate-700 dark:text-slate-200">
                <Archive className="w-4 h-4 text-amber-600" />
                {t.quickLook.archiveCount.replace('{count}', String(preview.archiveTotalCount || preview.archiveEntries.length))}
              </div>
              <div className="overflow-auto rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900">
                <table className="w-full text-xs">
                  <thead className="bg-slate-50 dark:bg-slate-800 text-[11px] text-slate-500">
                    <tr>
                      <th className="text-left px-3 py-2">{t.explorer.nameCol}</th>
                      <th className="text-right px-3 py-2">{t.explorer.sizeCol}</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-slate-100 dark:divide-slate-800">
                    {preview.archiveEntries.map((ent, idx) => (
                      <tr key={idx}>
                        <td className="px-3 py-1.5 font-mono">{ent.name}</td>
                        <td className="px-3 py-1.5 text-right font-mono text-slate-500">
                          {ent.isDir ? '-' : formatBytes(ent.size)}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </div>
          )}

          {!loading && !errMsg && preview?.previewKind === 'binary' && (
            <div className="max-w-md mx-auto my-10 rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-6 text-center space-y-3">
              <FileText className="w-10 h-10 text-slate-400 mx-auto" />
              <p className="text-xs text-slate-500">{preview.note || t.quickLook.noPreview}</p>
            </div>
          )}
        </div>

        {/* Footer with on-demand BLAKE3 hash */}
        <div className="px-4 py-2 border-t border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 flex items-center justify-between gap-2 text-xs">
          <div className="flex items-center gap-2 min-w-0">
            <button
              type="button"
              onClick={() => void handleComputeHash()}
              className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg border border-slate-200 dark:border-slate-700 hover:bg-slate-100 dark:hover:bg-slate-800 font-semibold"
            >
              <Hash className="w-3.5 h-3.5 text-brand" />
              {t.quickLook.computeHash}
            </button>
            {hashRes && <span className="font-mono text-[11px] text-slate-600 dark:text-slate-300 truncate">{hashRes.blake3}</span>}
          </div>
          <span className="text-[11px] text-slate-400">Esc / Space</span>
        </div>
      </div>
    </div>
  );
};
