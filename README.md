# File Studio

**100% Offline, Ad-Free File Explorer, QuickLook, Archive Studio, Content Search, Visual Disk X-Ray, Safe Cleaner & Built-in AI MCP Server** — built with **Tauri 2 + Rust + React 19 / TypeScript** for Windows, macOS & Linux.

## Key Capabilities

1. **Dual-Pane Tabbed Explorer & QuickLook (`Space`)**
   - Natural sorting, drag-and-drop file transfer, live-diff **Batch Rename**, **Folder Diff** comparison, BLAKE3 checksums, and optional zero-Admin Windows Explorer right-click integration (`HKCU`).
   - Instant offline preview for images, PDFs (`pdfjs-dist`), Excel workbooks (with sheet switcher), Word (`.docx`), PowerPoint (`.pptx`), Markdown, source code, audio, and archives.
2. **Built-in Archive Studio (WinRAR / 7-Zip Replacement)**
   - Create **`.zip`** (Store / Deflate + **AES-256**), **`.7z`** (LZMA2 + **AES-256** + header encryption), **`.tar.gz`**, and **Split Volumes (`.001`, `.002`…)** for email/chat size limits.
   - Read, browse, verify integrity (`CRC`/`AES`), preview nested files in QuickLook without unpacking to disk, convert formats (`ZIP` / `7Z` / `TAR.GZ`), and extract **`.zip`**, **`.7z`**, **`.tar`**, **`.tar.gz`**, **`.001`**, plus **`.rar`**, **`.tar.bz2`**, **`.tar.xz`**, **`.tar.zst`**, **`.iso`**, **`.cab`** (via OS `bsdtar`/`libarchive`).
3. **Instant Filename & Document Content Search**
   - Parallel `jwalk` traversal with optional persistent compressed search index, regex filters, and offline text search inside PDF (native PDFium on Windows), Word, Excel (streaming low-RAM scanner), PowerPoint, `.msg`/`.eml`, and code files (skips OneDrive online-only cloud stubs without downloading) with full document coverage reporting.
4. **Visual Disk X-Ray (Squarified Treemap) & Safe Cleaner**
   - Separates local disk usage from OneDrive cloud-only stubs (`0 B` local), locks protected OS paths (`C:\Windows`, `hiberfil.sys`, `pagefile.sys`, `/etc`, `/System`), detects exact duplicates via 3-stage parallel BLAKE3 hashing, finds empty/0-byte items, and defaults to Recycle Bin.
5. **System Monitor, File Lock Finder & TCP Ports**
   - Live CPU/RAM monitor with critical PID guard, Windows Restart Manager (`rstrtmgr.dll`) lock inspector, active TCP listening ports, and 8-point Self-Check diagnostics.
6. **Built-in AI MCP Server (`--mcp`)**
   - Run the same binary as a lightweight stdio JSON-RPC 2.0 MCP server (`file-studio --mcp --read-only`) exposing **14** read/analysis tools (or **17** full tools including safe non-overwriting archive, mail attachment, and move/rename helpers), multi-query `find_in_documents` with fair `queryStats` & `maxChars` budgeting, and copy-ready JSON & CLI config directly from **Settings**.
7. **Collapsible Left Navigation Rail**
   - Clean collapsible left sidebar (`64px` / `220px`) with pinned bottom-left **Settings** shortcut.

## Unsigned Binary Install Notes
- **Windows:** SmartScreen may warn on unsigned installers → click **More info → Run anyway**.
- **macOS (Sequoia 15+):** Drag `File Studio.app` to Applications, open once & click **Done**, then open **System Settings → Privacy & Security → Open Anyway** (or run `xattr -cr "/Applications/File Studio.app"`).
- **Linux:** For `.AppImage`, run `chmod +x "File Studio_*.AppImage" && ./"File Studio_"*.AppImage`; for Ubuntu/Debian `.deb`, run `sudo apt install ./"File Studio_"*.deb`.

## Development & Verification
```bash
npm ci
npx tsc --noEmit
npm test
npm run build
cd src-tauri && cargo test
npm run tauri build
```
