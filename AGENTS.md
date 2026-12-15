# AGENTS.md — File Studio

Engineering guide for AI coding agents working in `FileStudio`.

## Stack
- **Shell & Native Engine**: Tauri 2 + Rust (`src-tauri/src/`) using `windows-gnu` (portable `llvm-mingw`) locally or MSVC on Windows CI.
- **Frontend**: React 19 + TypeScript (`strict: true`) + Tailwind CSS + Vite 6 (`src/`).
- **Offline Preview**: `pdfjs-dist` worker bundled locally + pure-Rust parsers (`lopdf`, `calamine`, `zip`, `quick-xml`).

## Non-Negotiable Safety Rules
1. **Zero Open/Save dialog hijacking** — never install global Windows shell hooks.
2. **OneDrive Cloud-Only Guard**: Never read file contents of files with `FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS` in Search, Disk X-Ray, Duplicate Finder, or QuickLook (unless user explicitly opts in).
3. **Protected OS Path Guard**: Refuse trash/delete/cleanup on drive roots, `Windows`, `Program Files`, `Program Files (x86)`, `ProgramData`, `Users`, or `%USERPROFILE%`.
4. **Recycle Bin Default**: All cleanup & duplicate deletion goes through `trash::delete_all` unless permanent delete is explicitly confirmed.
5. **Privacy Boundary**: Never include organization-specific company, supplier, or personal names/paths.

## Key Files
- `src-tauri/src/fs_utils.rs` — Cloud attributes, protected path checks, drive/system info
- `src-tauri/src/explorer.rs` — Directory listing, file ops, batch rename, Document Studio bridge
- `src-tauri/src/preview.rs` — Offline QuickLook inspector & BLAKE3 hash
- `src-tauri/src/search.rs` — Parallel `jwalk` filename + document content search
- `src-tauri/src/disk_xray.rs` — Parallel `jwalk` treemap tree, heavy dev folders, top files
- `src-tauri/src/cleaner.rs` — Dry-run cache cleaner, empty folders, 3-stage BLAKE3 duplicates
- `src/utils/treemap.ts` — Squarified Treemap layout algorithm
- `src/i18n/{tr,en,index}.ts` — Strict `TR` / `EN` dictionary parity
