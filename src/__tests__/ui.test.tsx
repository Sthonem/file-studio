import '@testing-library/jest-dom/vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const invokeMock = vi.fn();

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: any[]) => invokeMock(...args),
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async () => () => {}),
}));

vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: vi.fn(async () => null),
  save: vi.fn(async () => null),
}));

vi.mock('@tauri-apps/api/webview', () => ({
  getCurrentWebview: () => ({
    onDragDropEvent: vi.fn(async () => () => {}),
  }),
}));

vi.mock('pdfjs-dist', () => ({
  GlobalWorkerOptions: { workerSrc: '' },
  getDocument: vi.fn(),
}));

import App from '../App';

function setupMockBackend() {
  invokeMock.mockImplementation(async (cmd: string, args: any = {}) => {
    switch (cmd) {
      case 'get_drives':
        return [
          {
            mountPoint: 'C:\\',
            name: 'Windows',
            fileSystem: 'NTFS',
            kind: 'SSD',
            totalBytes: 256 * 1024 ** 3,
            availableBytes: 64 * 1024 ** 3,
            usedBytes: 192 * 1024 ** 3,
          },
        ];
      case 'get_quick_access':
        return [
          { id: 'home', label: 'Home', path: 'C:\\Users\\Demo' },
          { id: 'documents', label: 'Documents', path: 'C:\\Users\\Demo\\Documents' },
        ];
      case 'get_startup_path':
      case 'get_startup_target':
        return null;
      case 'inspect_archive_details':
        return {
          path: args.archivePath || 'C:\\Users\\Demo\\pack.zip',
          format: 'zip',
          encrypted: true,
          needsPassword: false,
          isSplit: false,
          splitPartCount: 1,
          totalFiles: 2,
          totalDirs: 1,
          totalUncompressedBytes: 4096,
          totalCompressedBytes: 1500,
          archiveFileSize: 1620,
          compressionRatioPct: 60.4,
          truncated: false,
          entries: [
            {
              name: 'reports/summary.pdf',
              size: 4096,
              compressedSize: 1500,
              isDir: false,
              encrypted: true,
              modified: '2026-12-14 14:00',
            },
          ],
        };
      case 'test_archive_integrity':
        return {
          ok: true,
          checkedFiles: 2,
          failedEntries: [],
          elapsedMs: 12,
        };
      case 'create_advanced_archive':
        return {
          outputPaths: ['C:\\Users\\Demo\\out.7z'],
          totalInputBytes: 4096,
          totalOutputBytes: 1200,
          savingsPct: 70.7,
          fileCount: 2,
          elapsedMs: 18,
        };
      case 'extract_archive_advanced':
        return {
          destDir: 'C:\\Users\\Demo\\out',
          extractedFiles: 2,
          elapsedMs: 9,
        };
      case 'get_shell_context_menu_status':
        return false;
      case 'detect_document_studio':
        return {
          installed: true,
          exePath: 'C:\\Program Files\\Document Studio\\Document Studio.exe',
          editionLabel: 'Public',
        };
      case 'list_directory':
        return {
          path: args.path || 'C:\\Users\\Demo',
          parent: 'C:\\Users',
          totalFiles: 2,
          totalDirs: 1,
          totalSize: 4096,
          cloudCount: 1,
          entries: [
            {
              name: 'Invoices',
              path: 'C:\\Users\\Demo\\Invoices',
              isDir: true,
              size: 0,
              modifiedMs: 1700000000000,
              ext: '',
              kind: 'dir',
              cloudOnly: false,
              hidden: false,
              readonly: false,
            },
            {
              name: 'readme.txt',
              path: 'C:\\Users\\Demo\\readme.txt',
              isDir: false,
              size: 2048,
              modifiedMs: 1700000000000,
              ext: '.txt',
              kind: 'text',
              cloudOnly: false,
              hidden: false,
              readonly: false,
            },
            {
              name: 'cloud_archive.zip',
              path: 'C:\\Users\\Demo\\cloud_archive.zip',
              isDir: false,
              size: 2048,
              modifiedMs: 1700000000000,
              ext: '.zip',
              kind: 'archive',
              cloudOnly: true,
              hidden: false,
              readonly: false,
            },
          ],
        };
      case 'inspect_file_preview':
        return {
          path: args.path,
          name: 'readme.txt',
          ext: '.txt',
          size: 2048,
          modifiedMs: 1700000000000,
          previewKind: 'text',
          cloudOnly: false,
          dataUrl: null,
          pdfBase64: null,
          text: 'File Studio QuickLook Hello World',
          truncated: false,
          lineCount: 1,
          pageCount: null,
          sheets: [],
          activeSheet: null,
          tableRows: [],
          archiveEntries: [],
          archiveTotalCount: null,
          note: null,
        };
      case 'search_files':
        return {
          items: [
            {
              path: 'C:\\Users\\Demo\\Documents\\inv_88.pdf',
              name: 'inv_88.pdf',
              parent: 'C:\\Users\\Demo\\Documents',
              isDir: false,
              size: 12000,
              modifiedMs: 1700000000000,
              ext: '.pdf',
              kind: 'pdf',
              cloudOnly: false,
              matchKind: 'content',
              matchLocation: 'Sayfa 2',
              snippet: '…Invoice INV-88 USD 1,500…',
            },
          ],
          scannedFiles: 42,
          matchedCount: 1,
          skippedCloudCount: 3,
          elapsedMs: 18,
          truncated: false,
          cancelled: false,
        };
      case 'scan_disk_usage':
        return {
          root: {
            name: 'C:\\',
            path: 'C:\\',
            isDir: true,
            diskBytes: 10_000_000,
            logicalBytes: 15_000_000,
            fileCount: 120,
            cloudCount: 5,
            children: [
              {
                name: 'Projects',
                path: 'C:\\Projects',
                isDir: true,
                diskBytes: 8_000_000,
                logicalBytes: 8_000_000,
                fileCount: 100,
                cloudCount: 0,
                children: [],
              },
              {
                name: 'Archive.zip',
                path: 'C:\\Archive.zip',
                isDir: false,
                diskBytes: 2_000_000,
                logicalBytes: 2_000_000,
                fileCount: 1,
                cloudCount: 0,
                children: [],
              },
            ],
          },
          totalDiskBytes: 10_000_000,
          totalLogicalBytes: 15_000_000,
          totalFiles: 120,
          totalDirs: 10,
          cloudFileCount: 5,
          cloudLogicalBytes: 5_000_000,
          topFiles: [
            {
              name: 'hiberfil.sys',
              path: 'C:\\hiberfil.sys',
              parent: 'C:\\',
              ext: '.sys',
              size: 8_000_000_000,
              modifiedMs: 1700000000000,
              protected: true,
            },
          ],
          byExtension: [{ ext: '.zip', category: 'Archives', totalBytes: 2_000_000, fileCount: 1 }],
          heavyDevFolders: [
            {
              name: 'node_modules',
              path: 'C:\\Projects\\node_modules',
              kind: 'node_modules',
              diskBytes: 6_000_000,
              fileCount: 90,
            },
          ],
          elapsedMs: 25,
          cancelled: false,
        };
      case 'scan_cleaner_categories':
        return [
          {
            id: 'user_temp',
            risk: 'safe',
            totalBytes: 512_000,
            itemCount: 2,
            items: [{ path: 'C:\\Temp\\old.tmp', name: 'old.tmp', size: 512_000, isDir: false }],
            allPaths: ['C:\\Temp\\old.tmp'],
          },
        ];
      case 'execute_cleanup':
        return { deletedCount: 1, freedBytes: 512_000, failed: [] };
      case 'get_search_index_status':
        return { indexedRoots: 0, totalEntries: 0, elapsedMs: 0, roots: [] };
      case 'get_recycle_bin_info':
        return { itemCount: 2, totalBytes: 102400, supported: true };
      case 'get_system_snapshot':
        return {
          cpuUsagePercent: 14.5,
          totalMemoryBytes: 16 * 1024 ** 3,
          usedMemoryBytes: 8 * 1024 ** 3,
          uptimeSecs: 7200,
          processCount: 1,
          processes: [
            {
              pid: 4321,
              name: 'demo-worker.exe',
              cpuPercent: 2.1,
              memoryBytes: 64 * 1024 * 1024,
              exePath: 'C:\\Tools\\demo-worker.exe',
              critical: false,
            },
          ],
        };
      case 'get_listening_ports':
        return [{ protocol: 'TCP', localAddress: '127.0.0.1', port: 1420, pid: 4321, processName: 'demo-worker.exe' }];
      case 'run_self_check':
        return {
          version: '1.4.3',
          passed: 8,
          total: 8,
          items: [{ id: 'temp_io', label: 'Temp I/O', status: 'ok', detail: 'OK' }],
        };
      case 'get_mcp_config_snippet': {
        const ro = Boolean(args.readOnly);
        const mcpArgs = ro ? ['--mcp', '--read-only'] : ['--mcp'];
        return {
          exePath: 'C:\\Program Files\\File Studio\\file-studio.exe',
          args: mcpArgs,
          jsonSnippet: JSON.stringify(
            {
              mcpServers: {
                'file-studio': {
                  command: 'C:\\Program Files\\File Studio\\file-studio.exe',
                  args: mcpArgs,
                },
              },
            },
            null,
            2
          ),
          claudeCliCommand: `claude mcp add file-studio -- "C:\\Program Files\\File Studio\\file-studio.exe" ${mcpArgs.join(' ')}`,
          toolCount: ro ? 14 : 17,
          readOnly: ro,
        };
      }
      default:
        return null;
    }
  });
}

describe('File Studio UI integration tests', () => {
  beforeEach(() => {
    invokeMock.mockReset();
    localStorage.clear();
  });

  it('lists directory and opens QuickLook modal via Spacebar shortcut', async () => {
    setupMockBackend();
    render(<App />);

    expect(screen.getByAltText('File Studio')).toBeInTheDocument();
    expect(await screen.findAllByText('readme.txt')).not.toHaveLength(0);
    const readmeRow = screen.getAllByText('readme.txt')[0];
    fireEvent.click(readmeRow);

    fireEvent.keyDown(window, { key: ' ' });
    expect(await screen.findByText('File Studio QuickLook Hello World')).toBeInTheDocument();

    fireEvent.keyDown(window, { key: 'Escape' });
    await waitFor(() =>
      expect(screen.queryByText('File Studio QuickLook Hello World')).not.toBeInTheDocument()
    );
  });

  it('switches to Search, Disk X-Ray, and Cleaner modules and triggers safe cleanup', async () => {
    setupMockBackend();
    render(<App />);

    fireEvent.click(screen.getByRole('button', { name: /Akıllı Arama/i }));
    const queryInput = await screen.findByPlaceholderText(/Fatura no/i);
    fireEvent.change(queryInput, { target: { value: 'INV-88' } });
    fireEvent.click(screen.getByRole('button', { name: /Aramayı Başlat/i }));
    expect(await screen.findByText('inv_88.pdf')).toBeInTheDocument();
    expect(screen.getByText('Sayfa 2')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /Disk Röntgeni/i }));
    fireEvent.click(await screen.findByRole('button', { name: /Diski Analiz Et/i }));
    expect(await screen.findByText(/Ağır Geliştirici Klasörleri/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /En Büyük Dosyalar/i }));
    expect(await screen.findByText('hiberfil.sys')).toBeInTheDocument();
    expect(screen.getByText(/Sistem dosyası \(korumalı\)/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /Temizleyici & Mükerrer/i }));
    fireEvent.click(await screen.findByRole('button', { name: /Önbellekleri Tara/i }));
    expect(await screen.findByText('old.tmp')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /Seçilenleri Geri Dönüşüme Gönder/i }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith('execute_cleanup', {
        paths: ['C:\\Temp\\old.tmp'],
        useRecycleBin: true,
      })
    );
  });

  it('opens System Monitor and runs Settings Self-Check diagnostics', async () => {
    setupMockBackend();
    render(<App />);

    fireEvent.click(screen.getByRole('button', { name: /Sistem & İşlemler/i }));
    expect(await screen.findByText('demo-worker.exe')).toBeInTheDocument();

    const sidebar = screen.getByRole('complementary', { name: /Primary Navigation/i });
    const settingsBtn = screen.getByRole('button', { name: /Ayarlar & Sistem/i });
    expect(sidebar.contains(settingsBtn)).toBe(true);
    fireEvent.click(screen.getByRole('button', { name: /Menüyü Genişlet/i }));
    expect(screen.getByRole('button', { name: /Menüyü Daralt/i })).toBeInTheDocument();

    fireEvent.click(settingsBtn);
    fireEvent.click(await screen.findByRole('button', { name: /Tanıyı Çalıştır/i }));
    expect(await screen.findByText(/8 \/ 8 kontrol başarılı/i)).toBeInTheDocument();
    expect(await screen.findByText(/14 Araç · Stdio JSON-RPC 2\.0/i)).toBeInTheDocument();
    expect(screen.getByText(/"--mcp"/)).toBeInTheDocument();
    const roCheckbox = screen.getByRole('checkbox', { name: /Salt Okunur Mod/i });
    fireEvent.click(roCheckbox);
    expect(await screen.findByText(/17 Araç · Stdio JSON-RPC 2\.0/i)).toBeInTheDocument();
  });

  it('switches to Archive Studio, inspects an encrypted archive and verifies integrity', async () => {
    setupMockBackend();
    render(<App />);

    fireEvent.click(screen.getByRole('button', { name: /Arşiv Stüdyosu/i }));
    const pathInput = await screen.findByPlaceholderText(/Bir \.zip, \.7z/i);
    fireEvent.change(pathInput, { target: { value: 'C:\\Users\\Demo\\pack.zip' } });
    fireEvent.keyDown(pathInput, { key: 'Enter' });

    expect(await screen.findByText(/AES Şifreli/i)).toBeInTheDocument();
    expect(await screen.findByText('reports')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /Bütünlüğü Test Et/i }));
    expect(await screen.findByText(/2 dosya eksiksiz doğrulandı/i)).toBeInTheDocument();
  });
});
