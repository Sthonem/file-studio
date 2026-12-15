import React from 'react';
import { Activity, Archive, FolderTree, Moon, PieChart, Search, Settings, Sparkles, Sun } from 'lucide-react';
import { AppProvider, useApp } from './context/AppContext';
import { ExplorerView } from './components/ExplorerView';
import { ArchiveStudioView } from './components/ArchiveStudioView';
import { SearchView } from './components/SearchView';
import { DiskXRayView } from './components/DiskXRayView';
import { CleanerView } from './components/CleanerView';
import { SystemMonitorView } from './components/SystemMonitorView';
import { SettingsView } from './components/SettingsView';
import { QuickLookModal } from './components/shared/QuickLookModal';
import logoImg from './assets/logo.png';
import type { NavPage } from './types';

const Shell: React.FC = () => {
  const { t, lang, setLang, theme, setTheme, page, setPage, toasts } = useApp();

  const navItems: Array<{ id: NavPage; label: string; icon: React.ReactNode }> = [
    { id: 'explorer', label: t.nav.explorer, icon: <FolderTree className="w-4 h-4" /> },
    { id: 'archives', label: t.nav.archives, icon: <Archive className="w-4 h-4" /> },
    { id: 'search', label: t.nav.search, icon: <Search className="w-4 h-4" /> },
    { id: 'xray', label: t.nav.xray, icon: <PieChart className="w-4 h-4" /> },
    { id: 'cleaner', label: t.nav.cleaner, icon: <Sparkles className="w-4 h-4" /> },
    { id: 'system', label: t.nav.system, icon: <Activity className="w-4 h-4" /> },
    { id: 'settings', label: t.nav.settings, icon: <Settings className="w-4 h-4" /> },
  ];

  return (
    <div className="h-screen flex flex-col bg-slate-50 dark:bg-slate-950 text-slate-900 dark:text-slate-100">
      {/* Top Bar */}
      <header className="h-12 shrink-0 px-4 border-b border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 flex items-center justify-between gap-4">
        <div className="flex items-center gap-2.5">
          <img
            src={logoImg}
            alt="File Studio"
            className="w-8 h-8 rounded-lg shadow-sm shrink-0 object-contain"
          />
          <span className="font-extrabold text-sm tracking-tight whitespace-nowrap">{t.appName}</span>
          <span className="hidden 2xl:inline text-[11px] text-slate-400 truncate">— {t.appTagline}</span>
        </div>

        <nav className="flex items-center gap-1 overflow-x-auto">
          {navItems.map((it) => (
            <button
              key={it.id}
              type="button"
              onClick={() => setPage(it.id)}
              className={`inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl text-xs font-bold whitespace-nowrap transition-colors ${
                page === it.id
                  ? 'bg-brand text-white shadow-sm'
                  : 'text-slate-600 dark:text-slate-300 hover:bg-slate-100 dark:hover:bg-slate-800'
              }`}
            >
              {it.icon}
              <span>{it.label}</span>
            </button>
          ))}
        </nav>

        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={() => setLang(lang === 'tr' ? 'en' : 'tr')}
            className="px-2.5 py-1 rounded-lg border border-slate-200 dark:border-slate-700 text-xs font-bold uppercase hover:bg-slate-100 dark:hover:bg-slate-800"
          >
            {lang}
          </button>
          <button
            type="button"
            onClick={() => setTheme(theme === 'dark' ? 'light' : 'dark')}
            className="p-1.5 rounded-lg border border-slate-200 dark:border-slate-700 hover:bg-slate-100 dark:hover:bg-slate-800"
          >
            {theme === 'dark' ? <Sun className="w-3.5 h-3.5 text-amber-400" /> : <Moon className="w-3.5 h-3.5" />}
          </button>
        </div>
      </header>

      {/* Main Content */}
      <main className="flex-1 min-h-0 overflow-hidden">
        {page === 'explorer' && <ExplorerView />}
        {page === 'archives' && <ArchiveStudioView />}
        {page === 'search' && <SearchView />}
        {page === 'xray' && <DiskXRayView />}
        {page === 'cleaner' && <CleanerView />}
        {page === 'system' && <SystemMonitorView />}
        {page === 'settings' && <SettingsView />}
      </main>

      <QuickLookModal />

      {/* Toasts */}
      {toasts.length > 0 && (
        <div className="fixed bottom-4 right-4 z-50 space-y-2 max-w-sm">
          {toasts.map((toast) => (
            <div
              key={toast.id}
              className={`px-3.5 py-2.5 rounded-xl text-xs font-bold shadow-lg border ${
                toast.kind === 'error'
                  ? 'bg-red-600 text-white border-red-500'
                  : toast.kind === 'success'
                    ? 'bg-emerald-600 text-white border-emerald-500'
                    : 'bg-slate-800 text-white border-slate-700'
              }`}
            >
              {toast.text}
            </div>
          ))}
        </div>
      )}
    </div>
  );
};

export const App: React.FC = () => (
  <AppProvider>
    <Shell />
  </AppProvider>
);

export default App;
