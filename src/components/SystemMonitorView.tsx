import React, { useCallback, useEffect, useMemo, useState } from 'react';
import {
  Activity,
  FolderOpen,
  Lock,
  Network,
  Pause,
  Play,
  RefreshCw,
  Search,
  Shield,
  Skull,
} from 'lucide-react';
import { tauriApi } from '../api/tauri';
import { useApp } from '../context/AppContext';
import type { FileLockInfo, PortEntry, SystemSnapshot } from '../types';
import { formatBytes, formatDuration } from '../utils/format';

type SystemTab = 'processes' | 'locks' | 'ports';
type ProcSort = 'memory' | 'cpu' | 'name';

export const SystemMonitorView: React.FC = () => {
  const { t, lang, pendingLockPath, clearPendingLockPath, notify } = useApp();
  const [tab, setTab] = useState<SystemTab>('processes');
  const [snapshot, setSnapshot] = useState<SystemSnapshot | null>(null);
  const [paused, setPaused] = useState(false);
  const [procQuery, setProcQuery] = useState('');
  const [sortKey, setSortKey] = useState<ProcSort>('memory');
  const [confirmKillPid, setConfirmKillPid] = useState<number | null>(null);

  const [lockPath, setLockPath] = useState('');
  const [locks, setLocks] = useState<FileLockInfo[] | null>(null);
  const [lockBusy, setLockBusy] = useState(false);

  const [ports, setPorts] = useState<PortEntry[]>([]);
  const [portQuery, setPortQuery] = useState('');
  const [portsBusy, setPortsBusy] = useState(false);

  const loadSnapshot = useCallback(async () => {
    try {
      const snap = await tauriApi.getSystemSnapshot();
      setSnapshot(snap);
    } catch {
      // ignore background poll error
    }
  }, []);

  const loadPorts = useCallback(async () => {
    setPortsBusy(true);
    try {
      const list = await tauriApi.getListeningPorts();
      setPorts(list);
    } catch (err: any) {
      notify('error', err?.message || String(err));
    } finally {
      setPortsBusy(false);
    }
  }, [notify]);

  const checkFileLocks = useCallback(
    async (target?: string) => {
      const p = (target ?? lockPath).trim();
      if (!p) return;
      setLockBusy(true);
      try {
        const res = await tauriApi.findFileLocks(p);
        setLocks(res);
      } catch (err: any) {
        notify('error', err?.message || String(err));
      } finally {
        setLockBusy(false);
      }
    },
    [lockPath, notify]
  );

  useEffect(() => {
    if (pendingLockPath) {
      const p = pendingLockPath;
      clearPendingLockPath();
      setTab('locks');
      setLockPath(p);
      void checkFileLocks(p);
    }
  }, [pendingLockPath, clearPendingLockPath, checkFileLocks]);

  useEffect(() => {
    void loadSnapshot();
    if (paused || tab !== 'processes') return;
    const timer = setInterval(() => {
      void loadSnapshot();
    }, 3000);
    return () => clearInterval(timer);
  }, [paused, tab, loadSnapshot]);

  useEffect(() => {
    if (tab === 'ports' && ports.length === 0) {
      void loadPorts();
    }
  }, [tab, ports.length, loadPorts]);

  const filteredProcesses = useMemo(() => {
    const list = snapshot?.processes || [];
    const q = procQuery.trim().toLowerCase();
    const filtered = q
      ? list.filter((p) => p.name.toLowerCase().includes(q) || String(p.pid).includes(q))
      : list;
    return [...filtered].sort((a, b) => {
      if (sortKey === 'cpu') return b.cpuPercent - a.cpuPercent;
      if (sortKey === 'name') return a.name.localeCompare(b.name);
      return b.memoryBytes - a.memoryBytes;
    });
  }, [snapshot, procQuery, sortKey]);

  const filteredPorts = useMemo(() => {
    const q = portQuery.trim().toLowerCase();
    if (!q) return ports;
    return ports.filter(
      (p) =>
        String(p.port).includes(q) ||
        p.processName.toLowerCase().includes(q) ||
        p.localAddress.toLowerCase().includes(q)
    );
  }, [ports, portQuery]);

  const handleKill = async (pid: number) => {
    try {
      const killedName = await tauriApi.killProcess(pid);
      notify('success', `${killedName} (PID ${pid})`);
      setConfirmKillPid(null);
      void loadSnapshot();
      if (tab === 'locks' && lockPath) void checkFileLocks(lockPath);
    } catch (err: any) {
      notify('error', err?.message || String(err));
    }
  };

  return (
    <div className="h-full flex flex-col p-5 gap-4 overflow-hidden max-w-7xl mx-auto">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-xl font-extrabold text-slate-900 dark:text-white flex items-center gap-2">
            <Activity className="w-5 h-5 text-brand" />
            {t.system.title}
          </h2>
          <p className="text-xs text-slate-500 mt-0.5">{t.system.subtitle}</p>
        </div>

        <div className="inline-flex rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-1 text-xs font-bold gap-1">
          {([
            ['processes', t.system.tabProcesses],
            ['locks', t.system.tabLocks],
            ['ports', t.system.tabPorts],
          ] as Array<[SystemTab, string]>).map(([id, lbl]) => (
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
      </div>

      {snapshot && (
        <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
          <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-3">
            <div className="text-[11px] text-slate-500 font-semibold">{t.system.cpuUsage}</div>
            <div className="text-lg font-extrabold text-brand mt-0.5">{snapshot.cpuUsagePercent.toFixed(1)}%</div>
          </div>
          <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-3">
            <div className="text-[11px] text-slate-500 font-semibold">{t.system.ramUsage}</div>
            <div className="text-lg font-extrabold text-slate-900 dark:text-white mt-0.5">
              {formatBytes(snapshot.usedMemoryBytes)} / {formatBytes(snapshot.totalMemoryBytes)}
            </div>
          </div>
          <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-3">
            <div className="text-[11px] text-slate-500 font-semibold">{t.system.processCount}</div>
            <div className="text-lg font-extrabold text-slate-900 dark:text-white mt-0.5">{snapshot.processCount}</div>
          </div>
          <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-3">
            <div className="text-[11px] text-slate-500 font-semibold">{t.system.uptime}</div>
            <div className="text-lg font-extrabold font-mono text-slate-900 dark:text-white mt-0.5">
              {formatDuration(snapshot.uptimeSecs * 1000, lang)}
            </div>
          </div>
        </div>
      )}

      {tab === 'processes' && (
        <div className="flex-1 min-h-0 flex flex-col gap-3 overflow-hidden">
          <div className="flex flex-wrap items-center gap-2">
            <div className="relative flex-1 min-w-[220px]">
              <Search className="w-3.5 h-3.5 text-slate-400 absolute left-3 top-2.5" />
              <input
                type="text"
                value={procQuery}
                onChange={(e) => setProcQuery(e.target.value)}
                placeholder={t.common.searchPlaceholder}
                className="w-full rounded-xl border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 pl-8 pr-3 py-1.5 text-xs"
              />
            </div>
            <div className="inline-flex rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-1 text-xs font-bold gap-1">
              {(['memory', 'cpu', 'name'] as ProcSort[]).map((sk) => (
                <button
                  key={sk}
                  type="button"
                  onClick={() => setSortKey(sk)}
                  className={`px-2.5 py-1 rounded-lg uppercase text-[11px] ${
                    sortKey === sk ? 'bg-brand text-white' : 'text-slate-500'
                  }`}
                >
                  {sk}
                </button>
              ))}
            </div>
            <button
              type="button"
              onClick={() => setPaused((v) => !v)}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 text-xs font-semibold"
            >
              {paused ? <Play className="w-3.5 h-3.5 text-brand" /> : <Pause className="w-3.5 h-3.5 text-amber-500" />}
              {paused ? t.system.resumeAuto : t.system.pauseAuto}
            </button>
            <button
              type="button"
              onClick={() => void loadSnapshot()}
              className="p-2 rounded-xl border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900"
            >
              <RefreshCw className="w-3.5 h-3.5" />
            </button>
          </div>

          <div className="flex-1 min-h-0 overflow-auto rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900">
            <table className="w-full text-xs text-left border-collapse">
              <thead className="sticky top-0 bg-slate-50 dark:bg-slate-800 text-[11px] uppercase text-slate-500">
                <tr>
                  <th className="py-2 px-3">{t.explorer.nameCol}</th>
                  <th className="py-2 px-3">{t.system.pidCol}</th>
                  <th className="py-2 px-3 text-right">CPU %</th>
                  <th className="py-2 px-3 text-right">RAM</th>
                  <th className="py-2 px-3 text-right"></th>
                </tr>
              </thead>
              <tbody className="divide-y divide-slate-100 dark:divide-slate-800">
                {filteredProcesses.map((p) => (
                  <tr key={p.pid} className="hover:bg-slate-50 dark:hover:bg-slate-800/40">
                    <td className="py-2 px-3 max-w-md">
                      <div className="font-bold flex items-center gap-1.5 truncate">
                        <span>{p.name}</span>
                        {p.critical && (
                          <span className="px-1.5 py-0.5 rounded bg-amber-100 dark:bg-amber-950 text-amber-700 dark:text-amber-300 text-[10px] font-bold">
                            {t.system.systemProc}
                          </span>
                        )}
                      </div>
                      {p.exePath && <div className="text-[11px] font-mono text-slate-400 truncate">{p.exePath}</div>}
                    </td>
                    <td className="py-2 px-3 font-mono text-slate-500">{p.pid}</td>
                    <td className="py-2 px-3 text-right font-mono">{p.cpuPercent.toFixed(1)}%</td>
                    <td className="py-2 px-3 text-right font-mono font-bold text-brand">{formatBytes(p.memoryBytes)}</td>
                    <td className="py-2 px-3 text-right whitespace-nowrap">
                      {p.critical ? (
                        <span className="inline-flex p-1.5 rounded-lg border border-amber-200 dark:border-amber-900 text-amber-600">
                          <Shield className="w-3.5 h-3.5" />
                        </span>
                      ) : confirmKillPid === p.pid ? (
                        <button
                          type="button"
                          onClick={() => void handleKill(p.pid)}
                          className="px-2.5 py-1 rounded-lg bg-red-600 text-white text-[11px] font-bold"
                        >
                          {t.system.killConfirm}
                        </button>
                      ) : (
                        <button
                          type="button"
                          onClick={() => setConfirmKillPid(p.pid)}
                          className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg border border-red-200 dark:border-red-900 text-red-600 text-[11px] font-semibold hover:bg-red-50 dark:hover:bg-red-950/40"
                        >
                          <Skull className="w-3 h-3" />
                          {t.system.killBtn}
                        </button>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      )}

      {tab === 'locks' && (
        <div className="flex-1 min-h-0 flex flex-col gap-3 overflow-hidden">
          <div className="rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 flex flex-wrap items-center gap-2">
            <input
              type="text"
              value={lockPath}
              onChange={(e) => setLockPath(e.target.value)}
              onKeyDown={(e) => e.key === 'Enter' && void checkFileLocks()}
              placeholder={t.system.lockPathPlaceholder}
              className="flex-1 min-w-[260px] rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-3 py-2 text-xs font-mono"
            />
            <button
              type="button"
              onClick={async () => {
                const picked = await tauriApi.pickFile(t.system.pickFileBtn);
                if (picked) {
                  setLockPath(picked);
                  void checkFileLocks(picked);
                }
              }}
              className="inline-flex items-center gap-1.5 px-3 py-2 rounded-xl border border-slate-200 dark:border-slate-700 text-xs font-semibold"
            >
              <FolderOpen className="w-3.5 h-3.5 text-brand" />
              {t.system.pickFileBtn}
            </button>
            <button
              type="button"
              disabled={!lockPath.trim() || lockBusy}
              onClick={() => void checkFileLocks()}
              className="inline-flex items-center gap-1.5 px-4 py-2 rounded-xl bg-brand hover:bg-brand-hover disabled:opacity-50 text-white text-xs font-bold"
            >
              <Lock className="w-3.5 h-3.5" />
              {t.system.checkLocksBtn}
            </button>
          </div>

          <div className="flex-1 min-h-0 overflow-auto rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4">
            {locks === null ? (
              <div className="py-12 text-center text-xs text-slate-400">{t.system.lockPathPlaceholder}</div>
            ) : locks.length === 0 ? (
              <div className="py-12 text-center text-xs text-emerald-600 font-semibold">{t.system.noLocks}</div>
            ) : (
              <table className="w-full text-xs text-left border-collapse">
                <thead className="bg-slate-50 dark:bg-slate-800 text-[11px] uppercase text-slate-500">
                  <tr>
                    <th className="py-2 px-3">{t.system.appCol}</th>
                    <th className="py-2 px-3">{t.explorer.typeCol}</th>
                    <th className="py-2 px-3">{t.system.pidCol}</th>
                    <th className="py-2 px-3 text-right"></th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-slate-100 dark:divide-slate-800">
                  {locks.map((lk) => (
                    <tr key={`${lk.pid}-${lk.appName}`}>
                      <td className="py-2 px-3 font-bold">
                        {lk.appName || lk.serviceName || `PID ${lk.pid}`}
                      </td>
                      <td className="py-2 px-3 text-slate-500">{lk.appType}</td>
                      <td className="py-2 px-3 font-mono">{lk.pid}</td>
                      <td className="py-2 px-3 text-right">
                        <button
                          type="button"
                          onClick={() => void handleKill(lk.pid)}
                          className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg border border-red-200 dark:border-red-900 text-red-600 text-[11px] font-semibold"
                        >
                          <Skull className="w-3 h-3" />
                          {t.system.killBtn}
                        </button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </div>
        </div>
      )}

      {tab === 'ports' && (
        <div className="flex-1 min-h-0 flex flex-col gap-3 overflow-hidden">
          <div className="flex items-center gap-2">
            <input
              type="text"
              value={portQuery}
              onChange={(e) => setPortQuery(e.target.value)}
              placeholder={t.common.searchPlaceholder}
              className="w-72 rounded-xl border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 px-3 py-1.5 text-xs"
            />
            <button
              type="button"
              onClick={() => void loadPorts()}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 text-xs font-semibold"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${portsBusy ? 'animate-spin' : ''}`} />
              {t.common.refresh}
            </button>
          </div>

          <div className="flex-1 min-h-0 overflow-auto rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900">
            <table className="w-full text-xs text-left border-collapse">
              <thead className="sticky top-0 bg-slate-50 dark:bg-slate-800 text-[11px] uppercase text-slate-500">
                <tr>
                  <th className="py-2 px-3">{t.system.portCol}</th>
                  <th className="py-2 px-3">{t.system.addrCol}</th>
                  <th className="py-2 px-3">{t.system.pidCol}</th>
                  <th className="py-2 px-3">{t.system.appCol}</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-slate-100 dark:divide-slate-800">
                {filteredPorts.map((pt, i) => (
                  <tr key={`${pt.port}-${pt.pid}-${i}`} className="hover:bg-slate-50 dark:hover:bg-slate-800/40">
                    <td className="py-2 px-3 font-mono font-bold text-brand">
                      <Network className="w-3.5 h-3.5 inline mr-1.5" />
                      {pt.port}
                    </td>
                    <td className="py-2 px-3 font-mono text-slate-500">{pt.localAddress}</td>
                    <td className="py-2 px-3 font-mono text-slate-500">{pt.pid}</td>
                    <td className="py-2 px-3 font-semibold">{pt.processName}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      )}
    </div>
  );
};
