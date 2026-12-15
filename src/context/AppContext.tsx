import React, { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react';
import { tauriApi } from '../api/tauri';
import { TRANSLATIONS, type TranslationDict } from '../i18n';
import type {
  AppLang,
  AppTheme,
  DocumentStudioInfo,
  DriveInfo,
  NavPage,
  QuickAccessItem,
} from '../types';

export interface ToastMessage {
  id: string;
  kind: 'info' | 'success' | 'error';
  text: string;
}

interface QuickLookState {
  path: string;
  siblings: string[];
}

interface AppContextValue {
  lang: AppLang;
  setLang: (lang: AppLang) => void;
  t: TranslationDict;
  theme: AppTheme;
  setTheme: (theme: AppTheme) => void;
  page: NavPage;
  setPage: (p: NavPage) => void;
  showHidden: boolean;
  setShowHidden: (v: boolean) => void;
  dualPane: boolean;
  setDualPane: (v: boolean) => void;
  docStudioPath: string;
  setDocStudioPath: (p: string) => void;
  docStudioInfo: DocumentStudioInfo;
  refreshDocStudio: (customPath?: string) => Promise<void>;
  drives: DriveInfo[];
  quickAccess: QuickAccessItem[];
  refreshRoots: () => Promise<void>;
  quickLook: QuickLookState | null;
  openQuickLook: (path: string, siblings?: string[]) => void;
  closeQuickLook: () => void;
  pendingExplorerPath: string | null;
  openInExplorer: (dirPath: string) => void;
  clearPendingExplorerPath: () => void;
  pendingArchivePath: string | null;
  openInArchiveStudio: (archivePath: string) => void;
  clearPendingArchivePath: () => void;
  pendingArchiveCreateSources: string[] | null;
  openArchiveCreator: (sources: string[]) => void;
  clearPendingArchiveCreateSources: () => void;
  pendingLockPath: string | null;
  openLockInspector: (filePath: string) => void;
  clearPendingLockPath: () => void;
  toasts: ToastMessage[];
  notify: (kind: ToastMessage['kind'], text: string) => void;
  sendToDocumentStudio: (
    action: 'open' | 'print' | 'merge' | 'to-pdf' | 'direct-print',
    paths: string[]
  ) => Promise<void>;
}

const STORAGE_KEY = 'filestudio.prefs.v1';

interface StoredPrefs {
  lang?: AppLang;
  theme?: AppTheme;
  showHidden?: boolean;
  dualPane?: boolean;
  docStudioPath?: string;
}

function loadPrefs(): StoredPrefs {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return {};
    return JSON.parse(raw) as StoredPrefs;
  } catch {
    return {};
  }
}

const AppContext = createContext<AppContextValue | null>(null);

export const AppProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const initial = useMemo(() => loadPrefs(), []);
  const [lang, setLangState] = useState<AppLang>(initial.lang === 'en' ? 'en' : 'tr');
  const [theme, setThemeState] = useState<AppTheme>(initial.theme === 'dark' ? 'dark' : 'light');
  const [page, setPage] = useState<NavPage>('explorer');
  const [showHidden, setShowHiddenState] = useState<boolean>(Boolean(initial.showHidden));
  const [dualPane, setDualPaneState] = useState<boolean>(initial.dualPane !== false);
  const [docStudioPath, setDocStudioPathState] = useState<string>(initial.docStudioPath || '');
  const [docStudioInfo, setDocStudioInfo] = useState<DocumentStudioInfo>({
    installed: false,
    exePath: '',
    editionLabel: '',
  });
  const [drives, setDrives] = useState<DriveInfo[]>([]);
  const [quickAccess, setQuickAccess] = useState<QuickAccessItem[]>([]);
  const [quickLook, setQuickLook] = useState<QuickLookState | null>(null);
  const [pendingExplorerPath, setPendingExplorerPath] = useState<string | null>(null);
  const [pendingArchivePath, setPendingArchivePath] = useState<string | null>(null);
  const [pendingArchiveCreateSources, setPendingArchiveCreateSources] = useState<string[] | null>(null);
  const [pendingLockPath, setPendingLockPath] = useState<string | null>(null);
  const [toasts, setToasts] = useState<ToastMessage[]>([]);

  const persist = useCallback((patch: Partial<StoredPrefs>) => {
    try {
      const cur = loadPrefs();
      localStorage.setItem(STORAGE_KEY, JSON.stringify({ ...cur, ...patch }));
    } catch {
      // ignore storage unavailable
    }
  }, []);

  const setLang = useCallback(
    (next: AppLang) => {
      setLangState(next);
      persist({ lang: next });
    },
    [persist]
  );

  const setTheme = useCallback(
    (next: AppTheme) => {
      setThemeState(next);
      persist({ theme: next });
    },
    [persist]
  );

  const setShowHidden = useCallback(
    (v: boolean) => {
      setShowHiddenState(v);
      persist({ showHidden: v });
    },
    [persist]
  );

  const setDualPane = useCallback(
    (v: boolean) => {
      setDualPaneState(v);
      persist({ dualPane: v });
    },
    [persist]
  );

  const notify = useCallback((kind: ToastMessage['kind'], text: string) => {
    const id = `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    setToasts((prev) => [...prev.slice(-3), { id, kind, text }]);
    setTimeout(() => {
      setToasts((prev) => prev.filter((item) => item.id !== id));
    }, 3600);
  }, []);

  const refreshDocStudio = useCallback(
    async (custom?: string) => {
      try {
        const info = await tauriApi.detectDocumentStudio(custom ?? docStudioPath);
        setDocStudioInfo(info);
      } catch {
        setDocStudioInfo({ installed: false, exePath: '', editionLabel: '' });
      }
    },
    [docStudioPath]
  );

  const setDocStudioPath = useCallback(
    (p: string) => {
      setDocStudioPathState(p);
      persist({ docStudioPath: p });
      void refreshDocStudio(p);
    },
    [persist, refreshDocStudio]
  );

  const refreshRoots = useCallback(async () => {
    try {
      const [drv, qa] = await Promise.all([tauriApi.getDrives(), tauriApi.getQuickAccess()]);
      setDrives(drv);
      setQuickAccess(qa);
    } catch {
      // ignore on mock/test
    }
  }, []);

  useEffect(() => {
    document.documentElement.classList.toggle('dark', theme === 'dark');
  }, [theme]);

  useEffect(() => {
    void refreshRoots();
    void refreshDocStudio();
  }, [refreshRoots, refreshDocStudio]);

  const openQuickLook = useCallback((path: string, siblings: string[] = []) => {
    setQuickLook({ path, siblings });
  }, []);

  const closeQuickLook = useCallback(() => {
    setQuickLook(null);
  }, []);

  const openInExplorer = useCallback((dirPath: string) => {
    setPendingExplorerPath(dirPath);
    setPage('explorer');
  }, []);

  const clearPendingExplorerPath = useCallback(() => {
    setPendingExplorerPath(null);
  }, []);

  const openInArchiveStudio = useCallback((archivePath: string) => {
    setPendingArchivePath(archivePath);
    setPage('archives');
  }, []);

  const clearPendingArchivePath = useCallback(() => {
    setPendingArchivePath(null);
  }, []);

  const openArchiveCreator = useCallback((sources: string[]) => {
    setPendingArchiveCreateSources(sources);
    setPage('archives');
  }, []);

  const clearPendingArchiveCreateSources = useCallback(() => {
    setPendingArchiveCreateSources(null);
  }, []);

  useEffect(() => {
    void tauriApi
      .getStartupTarget()
      .then((target) => {
        if (!target) return;
        if (target.kind === 'archive') {
          openInArchiveStudio(target.path);
        } else if (target.kind === 'dir') {
          openInExplorer(target.path);
        }
      })
      .catch(() => {});
  }, [openInArchiveStudio, openInExplorer]);

  const openLockInspector = useCallback((filePath: string) => {
    setPendingLockPath(filePath);
    setPage('system');
  }, []);

  const clearPendingLockPath = useCallback(() => {
    setPendingLockPath(null);
  }, []);

  const sendToDocumentStudio = useCallback(
    async (
      action: 'open' | 'print' | 'merge' | 'to-pdf' | 'direct-print',
      paths: string[]
    ) => {
      try {
        await tauriApi.sendToDocumentStudio(action, paths, docStudioPath);
        notify('success', `Document Studio (${action}) → ${paths.length}`);
      } catch (err: any) {
        notify('error', err?.message || String(err));
      }
    },
    [docStudioPath, notify]
  );

  const t = TRANSLATIONS[lang];

  return (
    <AppContext.Provider
      value={{
        lang,
        setLang,
        t,
        theme,
        setTheme,
        page,
        setPage,
        showHidden,
        setShowHidden,
        dualPane,
        setDualPane,
        docStudioPath,
        setDocStudioPath,
        docStudioInfo,
        refreshDocStudio,
        drives,
        quickAccess,
        refreshRoots,
        quickLook,
        openQuickLook,
        closeQuickLook,
        pendingExplorerPath,
        openInExplorer,
        clearPendingExplorerPath,
        pendingArchivePath,
        openInArchiveStudio,
        clearPendingArchivePath,
        pendingArchiveCreateSources,
        openArchiveCreator,
        clearPendingArchiveCreateSources,
        pendingLockPath,
        openLockInspector,
        clearPendingLockPath,
        toasts,
        notify,
        sendToDocumentStudio,
      }}
    >
      {children}
    </AppContext.Provider>
  );
};

export function useApp(): AppContextValue {
  const ctx = useContext(AppContext);
  if (!ctx) throw new Error('useApp must be used inside AppProvider');
  return ctx;
}
