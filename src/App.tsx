import React, { useState } from 'react';
import {
  Activity,
  Archive,
  ChevronLeft,
  ChevronRight,
  FolderTree,
  Moon,
  PieChart,
  Search,
  Settings,
  Sparkles,
  Sun,
} from 'lucide-react';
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

const SIDEBAR_STORAGE_KEY = 'file_studio_sidebar_collapsed';

const Shell: React.FC = () => {
  const { t, lang, setLang, theme, setTheme, page, setPage, toasts } = useApp();
  const [sidebarCollapsed, setSidebarCollapsed] = useState<boolean>(() => {
    try {
      const saved = localStorage.getItem(SIDEBAR_STORAGE_KEY);
      return saved === null ? true : saved === 'true';
    } catch {
      return true;
    }
  });

  const toggleSidebar = () => {
    setSidebarCollapsed((prev) => {
      const next = !prev;
      try {
        localStorage.setItem(SIDEBAR_STORAGE_KEY, String(next));
      } catch {
        // Ignore storage errors in restricted environments
      }
      return next;
    });
  };

  const navItems: Array<{ id: NavPage; label: string; icon: React.ReactNode }> = [
    { id: 'explorer', label: t.nav.explorer, icon: <FolderTree className="w-4 h-4 shrink-0" /> },
    { id: 'archives', label: t.nav.archives, icon: <Archive className="w-4 h-4 shrink-0" /> },
    { id: 'search', label: t.nav.search, icon: <Search className="w-4 h-4 shrink-0" /> },
    { id: 'xray', label: t.nav.xray, icon: <PieChart className="w-4 h-4 shrink-0" /> },
    { id: 'cleaner', label: t.nav.cleaner, icon: <Sparkles className="w-4 h-4 shrink-0" /> },
    { id: 'system', label: t.nav.system, icon: <Activity className="w-4 h-4 shrink-0" /> },
  ];

  const settingsItem: { id: NavPage; label: string; icon: React.ReactNode } = {
    id: 'settings',
    label: t.nav.settings,
    icon: <Settings className="w-4 h-4 shrink-0" />,
  };

  const activeItem = navItems.find((it) => it.id === page) ?? settingsItem;

  return (
    <div className="h-screen w-screen flex overflow-hidden bg-slate-50 dark:bg-slate-950 text-slate-900 dark:text-slate-100">
      {/* Left Navigation Sidebar */}
      <aside
        aria-label="Primary Navigation"
        className={`${
          sidebarCollapsed ? 'w-[64px]' : 'w-[220px]'
        } shrink-0 h-full border-r border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 flex flex-col transition-all duration-150 select-none`}
      >
        {/* Top Brand + Collapse/Expand */}
        {sidebarCollapsed ? (
          <div className="px-2 py-2.5 border-b border-slate-200 dark:border-slate-800 flex flex-col items-center gap-2 shrink-0">
            <img
              src={logoImg}
              alt="File Studio"
              className="w-8 h-8 rounded-lg shadow-sm object-contain"
            />
            <button
              type="button"
              onClick={toggleSidebar}
              aria-label={lang === 'tr' ? 'Menüyü Genişlet' : 'Expand sidebar'}
              title={lang === 'tr' ? 'Menüyü Genişlet' : 'Expand sidebar'}
              className="w-8 h-6 rounded-lg flex items-center justify-center text-slate-400 hover:text-slate-700 dark:hover:text-slate-200 hover:bg-slate-100 dark:hover:bg-slate-800 transition-colors"
            >
              <ChevronRight className="w-4 h-4" />
            </button>
          </div>
        ) : (
          <div className="h-12 px-3 border-b border-slate-200 dark:border-slate-800 flex items-center justify-between gap-2 shrink-0">
            <div className="flex items-center gap-2 min-w-0">
              <img
                src={logoImg}
                alt="File Studio"
                className="w-7 h-7 rounded-lg shadow-sm shrink-0 object-contain"
              />
              <span className="font-extrabold text-sm tracking-tight truncate">{t.appName}</span>
            </div>
            <button
              type="button"
              onClick={toggleSidebar}
              aria-label={lang === 'tr' ? 'Menüyü Daralt' : 'Collapse sidebar'}
              title={lang === 'tr' ? 'Menüyü Daralt' : 'Collapse sidebar'}
              className="p-1.5 rounded-lg text-slate-400 hover:text-slate-700 dark:hover:text-slate-200 hover:bg-slate-100 dark:hover:bg-slate-800 transition-colors shrink-0"
            >
              <ChevronLeft className="w-4 h-4" />
            </button>
          </div>
        )}

        {/* Primary Module Links */}
        <nav className="flex-1 overflow-y-auto p-2 space-y-1">
          {navItems.map((it) => {
            const active = page === it.id;
            return (
              <button
                key={it.id}
                type="button"
                aria-label={it.label}
                title={it.label}
                onClick={() => setPage(it.id)}
                className={`flex items-center rounded-xl text-xs font-bold transition-colors ${
                  sidebarCollapsed
                    ? 'w-10 h-10 mx-auto justify-center'
                    : 'w-full px-3 py-2 justify-start gap-2.5'
                } ${
                  active
                    ? 'bg-brand text-white shadow-sm'
                    : 'text-slate-600 dark:text-slate-300 hover:bg-slate-100 dark:hover:bg-slate-800'
                }`}
              >
                {it.icon}
                {!sidebarCollapsed && <span className="truncate">{it.label}</span>}
              </button>
            );
          })}
        </nav>

        {/* Bottom-left Pinned Settings Button */}
        <div className="p-2 border-t border-slate-200 dark:border-slate-800 shrink-0">
          <button
            type="button"
            aria-label={settingsItem.label}
            title={settingsItem.label}
            onClick={() => setPage(settingsItem.id)}
            className={`flex items-center rounded-xl text-xs font-bold transition-colors ${
              sidebarCollapsed
                ? 'w-10 h-10 mx-auto justify-center'
                : 'w-full px-3 py-2 justify-start gap-2.5'
            } ${
              page === 'settings'
                ? 'bg-brand text-white shadow-sm'
                : 'text-slate-600 dark:text-slate-300 hover:bg-slate-100 dark:hover:bg-slate-800'
            }`}
          >
            {settingsItem.icon}
            {!sidebarCollapsed && <span className="truncate">{settingsItem.label}</span>}
          </button>
        </div>
      </aside>

      {/* Main Column: Compact Header + Content */}
      <div className="flex-1 min-w-0 flex flex-col overflow-hidden">
        <header className="h-12 shrink-0 px-4 border-b border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 flex items-center justify-between gap-3">
          <div className="flex items-center gap-2 min-w-0">
            <span className="text-brand shrink-0">{activeItem.icon}</span>
            <h1 className="text-sm font-extrabold tracking-tight truncate">{activeItem.label}</h1>
            <span className="hidden xl:inline text-[11px] text-slate-400 truncate ml-2">
              — {t.appTagline}
            </span>
          </div>

          <div className="flex items-center gap-1.5 shrink-0">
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
              aria-label={theme === 'dark' ? 'Light theme' : 'Dark theme'}
              className="p-1.5 rounded-lg border border-slate-200 dark:border-slate-700 hover:bg-slate-100 dark:hover:bg-slate-800"
            >
              {theme === 'dark' ? (
                <Sun className="w-3.5 h-3.5 text-amber-400" />
              ) : (
                <Moon className="w-3.5 h-3.5" />
              )}
            </button>
          </div>
        </header>

        <main className="flex-1 min-h-0 overflow-hidden">
          {page === 'explorer' && <ExplorerView />}
          {page === 'archives' && <ArchiveStudioView />}
          {page === 'search' && <SearchView />}
          {page === 'xray' && <DiskXRayView />}
          {page === 'cleaner' && <CleanerView />}
          {page === 'system' && <SystemMonitorView />}
          {page === 'settings' && <SettingsView />}
        </main>
      </div>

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
