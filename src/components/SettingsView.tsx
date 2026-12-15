import React, { useEffect, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  ClipboardCopy,
  Cpu,
  FolderOpen,
  FolderPlus,
  Keyboard,
  Monitor,
  Moon,
  MousePointerClick,
  Settings,
  ShieldCheck,
  Sun,
  Terminal,
  X,
} from 'lucide-react';
import { tauriApi } from '../api/tauri';
import { useApp } from '../context/AppContext';
import type { McpConfigSnippet, SelfCheckReport, SystemInfo } from '../types';
import { formatBytes } from '../utils/format';

export const SettingsView: React.FC = () => {
  const { t, lang, setLang, theme, setTheme, docStudioPath, setDocStudioPath, docStudioInfo, notify } = useApp();
  const [sysInfo, setSysInfo] = useState<SystemInfo | null>(null);
  const [shellMenuEnabled, setShellMenuEnabled] = useState(false);
  const [selfCheck, setSelfCheck] = useState<SelfCheckReport | null>(null);
  const [checking, setChecking] = useState(false);
  const [mcpReadOnly, setMcpReadOnly] = useState(true);
  const [mcpRoots, setMcpRoots] = useState<string[]>([]);
  const [mcpSnippet, setMcpSnippet] = useState<McpConfigSnippet | null>(null);

  useEffect(() => {
    void tauriApi.getSystemInfo().then(setSysInfo).catch(() => {});
    void tauriApi.getShellContextMenuStatus().then(setShellMenuEnabled).catch(() => {});
  }, []);

  useEffect(() => {
    void tauriApi
      .getMcpConfigSnippet(mcpReadOnly, mcpRoots)
      .then(setMcpSnippet)
      .catch(() => {});
  }, [mcpReadOnly, mcpRoots]);

  return (
    <div className="h-full overflow-auto p-6 max-w-4xl mx-auto space-y-5">
      <h2 className="text-xl font-extrabold text-slate-900 dark:text-white flex items-center gap-2">
        <Settings className="w-5 h-5 text-brand" />
        {t.settings.title}
      </h2>

      <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
        <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 space-y-2.5">
          <div className="text-xs font-bold text-slate-700 dark:text-slate-200">{t.settings.language}</div>
          <div className="inline-flex rounded-xl border border-slate-200 dark:border-slate-700 p-1 gap-1 text-xs font-bold">
            {(['tr', 'en'] as const).map((code) => (
              <button
                key={code}
                type="button"
                onClick={() => setLang(code)}
                className={`px-4 py-1.5 rounded-lg uppercase ${lang === code ? 'bg-brand text-white' : 'text-slate-500'}`}
              >
                {code}
              </button>
            ))}
          </div>
        </div>

        <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 space-y-2.5">
          <div className="text-xs font-bold text-slate-700 dark:text-slate-200">{t.settings.theme}</div>
          <div className="inline-flex rounded-xl border border-slate-200 dark:border-slate-700 p-1 gap-1 text-xs font-bold">
            <button
              type="button"
              onClick={() => setTheme('light')}
              className={`inline-flex items-center gap-1.5 px-4 py-1.5 rounded-lg ${theme === 'light' ? 'bg-brand text-white' : 'text-slate-500'}`}
            >
              <Sun className="w-3.5 h-3.5" />
              {t.settings.light}
            </button>
            <button
              type="button"
              onClick={() => setTheme('dark')}
              className={`inline-flex items-center gap-1.5 px-4 py-1.5 rounded-lg ${theme === 'dark' ? 'bg-brand text-white' : 'text-slate-500'}`}
            >
              <Moon className="w-3.5 h-3.5" />
              {t.settings.dark}
            </button>
          </div>
        </div>
      </div>

      {/* Document Studio Integration */}
      <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 space-y-3">
        <div className="text-sm font-bold text-slate-900 dark:text-white">{t.settings.docStudioBridge}</div>
        <div className="text-xs">
          {docStudioInfo.installed ? (
            <span className="text-emerald-600 font-semibold">
              {t.settings.docStudioDetected} <span className="font-mono">{docStudioInfo.exePath}</span>
            </span>
          ) : (
            <span className="text-amber-600 font-semibold">{t.settings.docStudioMissing}</span>
          )}
        </div>
        <div className="flex gap-2">
          <input
            type="text"
            value={docStudioPath}
            onChange={(e) => setDocStudioPath(e.target.value)}
            placeholder="C:\Users\...\AppData\Local\Programs\Document Studio\Document Studio.exe"
            className="flex-1 rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-3 py-2 text-xs font-mono"
          />
          <button
            type="button"
            onClick={async () => {
              const p = await tauriApi.pickFile(t.settings.pickExe, ['exe']);
              if (p) setDocStudioPath(p);
            }}
            className="inline-flex items-center gap-1.5 px-3 py-2 rounded-xl border border-slate-200 dark:border-slate-700 text-xs font-bold"
          >
            <FolderOpen className="w-4 h-4 text-brand" />
            {t.settings.pickExe}
          </button>
        </div>
      </div>

      {/* Windows Explorer Right-Click Menu */}
      <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 flex flex-wrap items-center justify-between gap-3">
        <div className="space-y-1">
          <div className="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
            <MousePointerClick className="w-4 h-4 text-brand" />
            {t.settings.shellMenuTitle}
            <span
              className={`px-2 py-0.5 rounded-full text-[10px] font-bold ${
                shellMenuEnabled
                  ? 'bg-emerald-100 dark:bg-emerald-950 text-emerald-700 dark:text-emerald-300'
                  : 'bg-slate-100 dark:bg-slate-800 text-slate-500'
              }`}
            >
              {shellMenuEnabled ? t.settings.shellMenuEnabled : t.settings.shellMenuDisabled}
            </span>
          </div>
          <p className="text-xs text-slate-500">{t.settings.shellMenuDesc}</p>
        </div>
        <button
          type="button"
          onClick={async () => {
            try {
              const next = await tauriApi.setShellContextMenu(!shellMenuEnabled);
              setShellMenuEnabled(next);
            } catch (err: any) {
              notify('error', err?.message || String(err));
            }
          }}
          className={`px-4 py-2 rounded-xl text-xs font-bold border transition-colors ${
            shellMenuEnabled
              ? 'border-red-200 dark:border-red-900 text-red-600 hover:bg-red-50 dark:hover:bg-red-950/40'
              : 'border-brand bg-brand text-white hover:bg-brand-hover'
          }`}
        >
          {t.settings.shellMenuEnable}
        </button>
      </div>

      {/* AI / MCP Server Card */}
      <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
            <Cpu className="w-4 h-4 text-brand" />
            <span>{t.settings.mcpTitle}</span>
            {mcpSnippet && (
              <span className="px-2 py-0.5 rounded-full bg-brand-soft text-brand text-[10px] font-bold">
                {t.settings.mcpBadge.replace('{count}', String(mcpSnippet.toolCount))}
              </span>
            )}
          </div>
          {mcpSnippet && (
            <div className="flex flex-wrap items-center gap-2">
              <button
                type="button"
                onClick={() => {
                  void navigator.clipboard?.writeText(mcpSnippet.jsonSnippet);
                  notify('success', t.common.copied);
                }}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-brand hover:bg-brand-hover text-white text-xs font-bold"
              >
                <ClipboardCopy className="w-3.5 h-3.5" />
                {t.settings.mcpCopyJson}
              </button>
              <button
                type="button"
                onClick={() => {
                  void navigator.clipboard?.writeText(mcpSnippet.claudeCliCommand);
                  notify('success', t.common.copied);
                }}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl border border-slate-200 dark:border-slate-700 text-xs font-bold hover:bg-slate-50 dark:hover:bg-slate-800"
              >
                <Terminal className="w-3.5 h-3.5 text-brand" />
                {t.settings.mcpCopyCli}
              </button>
            </div>
          )}
        </div>

        <p className="text-xs text-slate-500">{t.settings.mcpDesc}</p>

        <div className="grid grid-cols-1 md:grid-cols-2 gap-3 text-xs">
          <label className="flex items-start gap-2.5 p-3 rounded-xl border border-slate-200 dark:border-slate-800 bg-slate-50/70 dark:bg-slate-950/60 cursor-pointer">
            <input
              type="checkbox"
              checked={mcpReadOnly}
              onChange={(e) => setMcpReadOnly(e.target.checked)}
              className="mt-0.5 accent-brand"
            />
            <div>
              <div className="font-bold text-slate-800 dark:text-slate-100">{t.settings.mcpReadOnlyLabel}</div>
              <div className="text-[11px] text-slate-500 mt-0.5">{t.settings.mcpReadOnlyHint}</div>
            </div>
          </label>

          <div className="p-3 rounded-xl border border-slate-200 dark:border-slate-800 bg-slate-50/70 dark:bg-slate-950/60 space-y-2">
            <div className="flex items-center justify-between gap-2">
              <span className="font-bold text-slate-800 dark:text-slate-100">{t.settings.mcpRootsLabel}</span>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={async () => {
                    const picked = await tauriApi.pickFolder(t.settings.mcpAddRoot);
                    if (picked && !mcpRoots.includes(picked)) {
                      setMcpRoots((prev) => [...prev, picked]);
                    }
                  }}
                  className="inline-flex items-center gap-1 px-2 py-1 rounded-lg bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-700 text-[11px] font-bold"
                >
                  <FolderPlus className="w-3 h-3 text-brand" />
                  {t.settings.mcpAddRoot}
                </button>
                {mcpRoots.length > 0 && (
                  <button
                    type="button"
                    onClick={() => setMcpRoots([])}
                    className="px-2 py-1 rounded-lg text-[11px] text-red-600 font-semibold hover:bg-red-50 dark:hover:bg-red-950/40"
                  >
                    {t.settings.mcpClearRoots}
                  </button>
                )}
              </div>
            </div>
            {mcpRoots.length > 0 && (
              <div className="flex flex-wrap gap-1.5">
                {mcpRoots.map((r) => (
                  <span
                    key={r}
                    className="inline-flex items-center gap-1 px-2 py-0.5 rounded-lg bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-700 font-mono text-[10px]"
                  >
                    <span className="max-w-[200px] truncate">{r}</span>
                    <button
                      type="button"
                      onClick={() => setMcpRoots((prev) => prev.filter((x) => x !== r))}
                      className="text-slate-400 hover:text-red-500"
                    >
                      <X className="w-3 h-3" />
                    </button>
                  </span>
                ))}
              </div>
            )}
          </div>
        </div>

        {mcpSnippet && (
          <pre className="p-3 rounded-xl bg-slate-900 text-slate-100 text-[11px] font-mono overflow-x-auto leading-relaxed">
            {mcpSnippet.jsonSnippet}
          </pre>
        )}
      </div>

      {/* System Info */}
      {sysInfo && (
        <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 space-y-3">
          <div className="text-sm font-bold flex items-center gap-2">
            <Monitor className="w-4 h-4 text-brand" />
            {t.settings.systemInfo}
          </div>
          <div className="grid grid-cols-2 md:grid-cols-3 gap-3 text-xs">
            <div><span className="text-slate-400 block">Version</span><span className="font-mono font-bold">{sysInfo.appVersion} ({sysInfo.toolchainTarget})</span></div>
            <div><span className="text-slate-400 block">OS</span><span className="font-mono font-bold">{sysInfo.osName} {sysInfo.osVersion}</span></div>
            <div><span className="text-slate-400 block">CPU</span><span className="font-mono font-bold">{sysInfo.cpuCores} cores · {sysInfo.cpuBrand}</span></div>
            <div><span className="text-slate-400 block">RAM</span><span className="font-mono font-bold">{formatBytes(sysInfo.usedMemoryBytes)} / {formatBytes(sysInfo.totalMemoryBytes)}</span></div>
            <div><span className="text-slate-400 block">Host</span><span className="font-mono font-bold">{sysInfo.hostName}</span></div>
            <div><span className="text-slate-400 block">Arch</span><span className="font-mono font-bold">{sysInfo.arch}</span></div>
          </div>
        </div>
      )}

      {/* Self-Check Diagnostics */}
      <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="text-sm font-bold flex items-center gap-2">
            <ShieldCheck className="w-4 h-4 text-brand" />
            {t.settings.selfCheckTitle}
            {selfCheck && (
              <span className="px-2 py-0.5 rounded-full bg-emerald-100 dark:bg-emerald-950 text-emerald-700 dark:text-emerald-300 text-[11px] font-bold">
                {t.settings.selfCheckSummary
                  .replace('{passed}', String(selfCheck.passed))
                  .replace('{total}', String(selfCheck.total))}
              </span>
            )}
          </div>
          <div className="flex items-center gap-2">
            {selfCheck && (
              <button
                type="button"
                onClick={() => {
                  void navigator.clipboard?.writeText(JSON.stringify(selfCheck, null, 2));
                  notify('info', t.common.copied);
                }}
                className="inline-flex items-center gap-1 px-3 py-1.5 rounded-xl border border-slate-200 dark:border-slate-700 text-xs font-semibold"
              >
                <ClipboardCopy className="w-3.5 h-3.5" />
                {t.settings.selfCheckCopy}
              </button>
            )}
            <button
              type="button"
              disabled={checking}
              onClick={async () => {
                setChecking(true);
                try {
                  const rep = await tauriApi.runSelfCheck();
                  setSelfCheck(rep);
                } catch (err: any) {
                  notify('error', err?.message || String(err));
                } finally {
                  setChecking(false);
                }
              }}
              className="px-4 py-1.5 rounded-xl bg-brand hover:bg-brand-hover text-white text-xs font-bold"
            >
              {t.settings.selfCheckBtn}
            </button>
          </div>
        </div>
        {selfCheck && (
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2 text-xs">
            {selfCheck.items.map((it) => (
              <div
                key={it.id}
                className="flex items-start justify-between gap-2 p-2.5 rounded-xl border border-slate-100 dark:border-slate-800 bg-slate-50/70 dark:bg-slate-950/60"
              >
                <div className="min-w-0">
                  <div className="font-bold flex items-center gap-1.5">
                    {it.status === 'ok' ? (
                      <CheckCircle2 className="w-3.5 h-3.5 text-emerald-600 shrink-0" />
                    ) : (
                      <AlertTriangle className="w-3.5 h-3.5 text-amber-500 shrink-0" />
                    )}
                    <span>{it.label}</span>
                  </div>
                  <div className="text-[11px] font-mono text-slate-500 truncate mt-0.5">{it.detail}</div>
                </div>
              </div>
            ))}
          </div>
        )}
      </div>

      {/* Shortcuts */}
      <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 space-y-2 text-xs">
        <div className="text-sm font-bold flex items-center gap-2">
          <Keyboard className="w-4 h-4 text-brand" />
          {t.settings.shortcuts}
        </div>
        <div className="grid grid-cols-2 md:grid-cols-3 gap-2 text-slate-600 dark:text-slate-300 font-mono">
          <div><kbd className="px-1.5 py-0.5 rounded bg-slate-100 dark:bg-slate-800">Space</kbd> — {t.explorer.quickLookBtn}</div>
          <div><kbd className="px-1.5 py-0.5 rounded bg-slate-100 dark:bg-slate-800">← / →</kbd> — QuickLook Next/Prev</div>
          <div><kbd className="px-1.5 py-0.5 rounded bg-slate-100 dark:bg-slate-800">F2</kbd> — {t.explorer.rename}</div>
          <div><kbd className="px-1.5 py-0.5 rounded bg-slate-100 dark:bg-slate-800">Ctrl+C / X / V</kbd> — Copy / Cut / Paste</div>
          <div><kbd className="px-1.5 py-0.5 rounded bg-slate-100 dark:bg-slate-800">Ctrl+A / Ctrl+F</kbd> — Select All / Filter</div>
          <div><kbd className="px-1.5 py-0.5 rounded bg-slate-100 dark:bg-slate-800">Backspace / Delete</kbd> — Up / Recycle Bin</div>
        </div>
      </div>
    </div>
  );
};
