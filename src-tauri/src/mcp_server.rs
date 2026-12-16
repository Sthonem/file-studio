use crate::archive_ops::{
    create_advanced_archive_sync, extract_archive_sync, inspect_archive_sync,
    test_archive_integrity_sync, ArchiveCreateParams, ArchiveExtractParams,
};
use crate::cleaner::find_duplicates_sync;
use crate::disk_xray::run_disk_xray;
use crate::explorer::{compare_folders_sync, list_directory};
use crate::fs_utils::{
    is_cloud_placeholder, is_protected_system_path, normalize_for_compare,
};
use crate::preview::{compute_file_hash, extract_pdf_text_snippet, inspect_file_preview};
use crate::search::{run_search, SearchParams};
use crate::system_ops::find_file_locks;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct McpConfig {
    pub read_only: bool,
    pub allowed_roots: Vec<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpConfigSnippet {
    pub exe_path: String,
    pub args: Vec<String>,
    pub json_snippet: String,
    pub claude_cli_command: String,
    pub tool_count: usize,
    pub read_only: bool,
}

fn strip_unc_prefix(p: &Path) -> PathBuf {
    let s = p.to_string_lossy().to_string();
    PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s))
}

fn canonical_best_effort(raw: &Path) -> Result<PathBuf, String> {
    let mut tail_parts: Vec<String> = Vec::new();
    let mut cur = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(raw)
    };

    // Guard against parent traversal (`..`) inside path strings
    for comp in raw.components() {
        if matches!(comp, Component::ParentDir) {
            return Err("Güvensiz '..' içeren yol reddedildi.".to_string());
        }
    }

    while !cur.exists() {
        let Some(fname) = cur.file_name() else {
            break;
        };
        tail_parts.push(fname.to_string_lossy().to_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        cur = parent.to_path_buf();
    }

    let mut base = if cur.exists() {
        cur.canonicalize()
            .map(|cp| strip_unc_prefix(&cp))
            .unwrap_or(cur)
    } else {
        cur
    };

    for seg in tail_parts.into_iter().rev() {
        base.push(seg);
    }
    Ok(base)
}

fn path_within_root(norm_candidate: &str, norm_root: &str) -> bool {
    if norm_candidate == norm_root {
        return true;
    }
    #[cfg(windows)]
    let sep = '\\';
    #[cfg(not(windows))]
    let sep = '/';

    if norm_root.ends_with(sep) {
        norm_candidate.starts_with(norm_root)
    } else {
        norm_candidate.starts_with(&format!("{}{}", norm_root, sep))
    }
}

impl McpConfig {
    pub fn from_roots(read_only: bool, roots: Vec<String>) -> Self {
        let allowed_roots = roots
            .into_iter()
            .map(|r| r.trim().trim_matches('"').to_string())
            .filter(|r| !r.is_empty())
            .filter_map(|r| canonical_best_effort(Path::new(&r)).ok())
            .collect();
        Self {
            read_only,
            allowed_roots,
        }
    }

    pub fn from_env_and_args() -> Self {
        let mut read_only = std::env::var("FILE_STUDIO_MCP_READ_ONLY")
            .map(|v| matches!(v.trim().to_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(false);

        let split_roots = |val: &str, out: &mut Vec<String>| {
            #[cfg(windows)]
            let iter = val.split(';');
            #[cfg(not(windows))]
            let iter = val.split(|c| c == ';' || c == ':');
            for part in iter {
                let t = part.trim();
                if !t.is_empty() {
                    out.push(t.to_string());
                }
            }
        };

        let mut raw_roots: Vec<String> = Vec::new();
        if let Ok(env_roots) = std::env::var("FILE_STUDIO_MCP_ROOTS") {
            split_roots(&env_roots, &mut raw_roots);
        }

        let args: Vec<String> = std::env::args().collect();
        let mut i = 1;
        while i < args.len() {
            let a = &args[i];
            if a == "--read-only" {
                read_only = true;
            } else if a == "--allowed-roots" {
                if let Some(val) = args.get(i + 1) {
                    split_roots(val, &mut raw_roots);
                    i += 1;
                }
            } else if let Some(val) = a.strip_prefix("--allowed-roots=") {
                split_roots(val, &mut raw_roots);
            }
            i += 1;
        }

        Self::from_roots(read_only, raw_roots)
    }

    pub fn resolve_and_check_path(&self, raw: &str) -> Result<PathBuf, String> {
        let trimmed = raw.trim().trim_matches('"');
        if trimmed.is_empty() {
            return Err("Yol boş olamaz.".to_string());
        }
        let resolved = canonical_best_effort(Path::new(trimmed))?;
        if !self.allowed_roots.is_empty() {
            let norm_target = normalize_for_compare(&resolved);
            let allowed = self.allowed_roots.iter().any(|root| {
                let norm_root = normalize_for_compare(root);
                path_within_root(&norm_target, &norm_root)
            });
            if !allowed {
                return Err(format!(
                    "Erişim reddedildi: '{}' izin verilen MCP klasör sınırları dışında.",
                    trimmed
                ));
            }
        }
        Ok(resolved)
    }
}

pub fn truncate_utf8(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut cut = max_bytes;
    while cut > 0 && !s.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}…", &s[..cut])
}

pub fn tool_count(read_only: bool) -> usize {
    if read_only {
        10
    } else {
        12
    }
}

pub fn tool_definitions(read_only: bool) -> Value {
    let mut tools = vec![
        json!({
            "name": "list_directory",
            "description": "List files and folders inside a directory with size, type, cloud-only, and protection flags.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Directory path" },
                    "showHidden": { "type": "boolean", "description": "Include hidden/system entries (default false)" },
                    "maxEntries": { "type": "integer", "description": "Max entries to return (default 200, max 1000)" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "search_files",
            "description": "Offline filename and/or document content search with Turkish case-insensitive folding across PDF, DOCX, PPTX, XLSX, EML, and code files. Skips OneDrive online-only stubs and transparently reports scanned (image-only, no text layer) PDFs via skippedScannedPdfCount and warnings.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "roots": { "type": "array", "items": { "type": "string" }, "description": "Root folder paths" },
                    "query": { "type": "string", "description": "Search query" },
                    "mode": { "type": "string", "enum": ["name", "content", "both"], "description": "Default: both" },
                    "extensions": { "type": "array", "items": { "type": "string" }, "description": "Optional extension filter (e.g. ['pdf','xlsx'])" },
                    "useRegex": { "type": "boolean" },
                    "caseSensitive": { "type": "boolean" },
                    "modifiedDays": { "type": "integer" },
                    "maxResults": { "type": "integer", "description": "Default 50, max 300" }
                },
                "required": ["roots", "query"]
            }
        }),
        json!({
            "name": "read_document_text",
            "description": "Extract compact readable text/tables from PDF, Word, Excel, PowerPoint, EML, XML, JSON, or code files without downloading cloud-only OneDrive stubs or returning base64 blobs.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Document file path" },
                    "sheetName": { "type": "string", "description": "Optional Excel sheet name" },
                    "maxChars": { "type": "integer", "description": "Max characters (default 20000, max 100000)" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "compute_file_hash",
            "description": "Compute fast BLAKE3 cryptographic hash and byte size of a local file.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "File path" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "compare_folders",
            "description": "Compare two directories to list left-only, right-only, and modified files with sizes and timestamps.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "leftDir": { "type": "string" },
                    "rightDir": { "type": "string" },
                    "recursive": { "type": "boolean", "description": "Default true" },
                    "maxItems": { "type": "integer", "description": "Default 200, max 1000" }
                },
                "required": ["leftDir", "rightDir"]
            }
        }),
        json!({
            "name": "scan_disk_usage",
            "description": "Analyze disk space usage under a root directory, separating OneDrive cloud stubs from local bytes and listing top files/extensions/dev caches.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "rootPath": { "type": "string" },
                    "maxTreeDepth": { "type": "integer", "description": "1..6 (default 3)" },
                    "topLimit": { "type": "integer", "description": "Max top files/extensions (default 25, max 100)" }
                },
                "required": ["rootPath"]
            }
        }),
        json!({
            "name": "find_duplicates",
            "description": "Detect exact duplicate files using 3-stage size + partial + full BLAKE3 hashing.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "roots": { "type": "array", "items": { "type": "string" } },
                    "minSizeBytes": { "type": "integer", "description": "Default 4096" },
                    "includeHidden": { "type": "boolean" },
                    "maxGroups": { "type": "integer", "description": "Default 50, max 200" }
                },
                "required": ["roots"]
            }
        }),
        json!({
            "name": "find_file_locks",
            "description": "Identify Windows processes currently holding a file lock via Restart Manager.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Locked file path" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "inspect_archive",
            "description": "List entries, sizes, encryption status, and split-part info inside .zip, .7z, .rar, .tar.gz, .tar.xz, .iso, .cab, or .001 archives.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "archivePath": { "type": "string" },
                    "password": { "type": "string" },
                    "maxEntries": { "type": "integer", "description": "Default 300, max 1500" }
                },
                "required": ["archivePath"]
            }
        }),
        json!({
            "name": "test_archive_integrity",
            "description": "Verify archive decompression and CRC/AES integrity in memory without writing files to disk.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "archivePath": { "type": "string" },
                    "password": { "type": "string" }
                },
                "required": ["archivePath"]
            }
        }),
    ];

    if !read_only {
        tools.push(json!({
            "name": "create_archive",
            "description": "Create a new .zip (AES-256), .7z (LZMA2 + AES-256), or .tar.gz archive, optionally split into volumes. Never overwrites existing files.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "sources": { "type": "array", "items": { "type": "string" } },
                    "destPath": { "type": "string" },
                    "format": { "type": "string", "enum": ["zip", "7z", "tar.gz"] },
                    "level": { "type": "integer", "description": "0..9 (default 6)" },
                    "password": { "type": "string" },
                    "splitSizeMb": { "type": "integer" }
                },
                "required": ["sources", "destPath", "format"]
            }
        }));
        tools.push(json!({
            "name": "extract_archive",
            "description": "Safely extract full or selected entries from supported archives (.zip, .7z, .rar, .tar.gz, .iso, .cab, .001). Never writes into non-empty target directories.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "archivePath": { "type": "string" },
                    "destDir": { "type": "string" },
                    "selectedEntries": { "type": "array", "items": { "type": "string" } },
                    "password": { "type": "string" }
                },
                "required": ["archivePath"]
            }
        }));
    }

    Value::Array(tools)
}

fn req_str(args: &Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Eksik veya geçersiz '{}' alanı.", key))
}

fn req_str_array(args: &Value, key: &str) -> Result<Vec<String>, String> {
    let arr = args
        .get(key)
        .and_then(|v| v.as_array())
        .ok_or_else(|| format!("Eksik '{}' dizisi.", key))?;
    let out: Vec<String> = arr
        .iter()
        .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
        .collect();
    if out.is_empty() {
        return Err(format!("'{}' boş olamaz.", key));
    }
    Ok(out)
}

fn dispatch_tool(name: &str, args: &Value, cfg: &McpConfig) -> Result<Value, String> {
    if cfg.read_only && matches!(name, "create_archive" | "extract_archive") {
        return Err("Salt okunur (--read-only) MCP modunda yazma aracı engellendi.".to_string());
    }

    match name {
        "list_directory" => {
            let raw_path = req_str(args, "path")?;
            let resolved = cfg.resolve_and_check_path(&raw_path)?;
            let show_hidden = args.get("showHidden").and_then(|v| v.as_bool()).unwrap_or(false);
            let max_entries = args
                .get("maxEntries")
                .and_then(|v| v.as_u64())
                .unwrap_or(200)
                .clamp(1, 1000) as usize;
            let mut listing = list_directory(resolved.to_string_lossy().to_string(), show_hidden)?;
            let truncated = listing.entries.len() > max_entries;
            if truncated {
                listing.entries.truncate(max_entries);
            }
            Ok(json!({
                "path": listing.path,
                "parent": listing.parent,
                "totalFiles": listing.total_files,
                "totalDirs": listing.total_dirs,
                "totalSize": listing.total_size,
                "cloudCount": listing.cloud_count,
                "truncated": truncated,
                "entries": listing.entries,
            }))
        }
        "search_files" => {
            let raw_roots = req_str_array(args, "roots")?;
            let mut clean_roots = Vec::with_capacity(raw_roots.len());
            for r in raw_roots {
                let res = cfg.resolve_and_check_path(&r)?;
                clean_roots.push(res.to_string_lossy().to_string());
            }
            let query = req_str(args, "query")?;
            let mode = args
                .get("mode")
                .and_then(|v| v.as_str())
                .unwrap_or("both")
                .to_string();
            let extensions: Vec<String> = args
                .get("extensions")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            let use_regex = args.get("useRegex").and_then(|v| v.as_bool()).unwrap_or(false);
            let case_sensitive = args
                .get("caseSensitive")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let modified_days = args.get("modifiedDays").and_then(|v| v.as_u64());
            let max_results = args
                .get("maxResults")
                .and_then(|v| v.as_u64())
                .unwrap_or(50)
                .clamp(1, 300) as usize;

            let resp = run_search(
                SearchParams {
                    roots: clean_roots,
                    query,
                    mode,
                    use_regex,
                    case_sensitive,
                    extensions,
                    min_size: None,
                    max_size: None,
                    modified_days,
                    include_hidden: false,
                    max_results: Some(max_results),
                },
                Arc::new(AtomicBool::new(false)),
                |_, _, _| {},
            )?;
            serde_json::to_value(resp).map_err(|e| e.to_string())
        }
        "read_document_text" => {
            let raw_path = req_str(args, "path")?;
            let resolved = cfg.resolve_and_check_path(&raw_path)?;
            if !resolved.is_file() {
                return Err(format!("Dosya bulunamadı: {}", raw_path));
            }
            if is_cloud_placeholder(&resolved) {
                return Err("OneDrive yalnızca çevrimiçi bulut taslağı — indirilmeden atlandı.".to_string());
            }
            let max_chars = args
                .get("maxChars")
                .and_then(|v| v.as_u64())
                .unwrap_or(20_000)
                .clamp(256, 100_000) as usize;
            let sheet_name = args
                .get("sheetName")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let ext = resolved
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();

            if ext == "pdf" {
                let meta = fs::metadata(&resolved).map_err(|e| e.to_string())?;
                let (page_count, snippet) = extract_pdf_text_snippet(&resolved, 40, max_chars)?;
                let non_ws = snippet.chars().filter(|c| !c.is_whitespace()).count();
                let is_scanned = page_count > 0 && non_ws < 20;
                return Ok(json!({
                    "path": resolved.to_string_lossy(),
                    "kind": "pdf",
                    "size": meta.len(),
                    "pageCount": page_count,
                    "isScannedPdf": is_scanned,
                    "warning": if is_scanned {
                        Value::String("Bu PDF taranmış görünüyor (gömülü metin katmanı yok); metin okumak için OCR gerekir.".to_string())
                    } else {
                        Value::Null
                    },
                    "text": truncate_utf8(&snippet, max_chars),
                }));
            }

            let prev = inspect_file_preview(
                resolved.to_string_lossy().to_string(),
                false,
                sheet_name,
            )?;
            let compact_text = prev.text.as_deref().map(|txt| truncate_utf8(txt, max_chars));
            Ok(json!({
                "path": prev.path,
                "kind": prev.preview_kind,
                "size": prev.size,
                "pageCount": prev.page_count,
                "sheets": prev.sheets,
                "activeSheet": prev.active_sheet,
                "tableRows": prev.table_rows,
                "text": compact_text,
                "truncated": prev.truncated,
                "note": prev.note,
            }))
        }
        "compute_file_hash" => {
            let raw_path = req_str(args, "path")?;
            let resolved = cfg.resolve_and_check_path(&raw_path)?;
            if is_cloud_placeholder(&resolved) {
                return Err("OneDrive yalnızca çevrimiçi bulut taslağı — hash atlandı.".to_string());
            }
            let res = compute_file_hash(resolved.to_string_lossy().to_string())?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "compare_folders" => {
            let left = cfg.resolve_and_check_path(&req_str(args, "leftDir")?)?;
            let right = cfg.resolve_and_check_path(&req_str(args, "rightDir")?)?;
            let recursive = args.get("recursive").and_then(|v| v.as_bool()).unwrap_or(true);
            let max_items = args
                .get("maxItems")
                .and_then(|v| v.as_u64())
                .unwrap_or(200)
                .clamp(1, 1000) as usize;
            let mut diff = compare_folders_sync(&left, &right, recursive)?;
            let truncated = diff.items.len() > max_items;
            if truncated {
                diff.items.truncate(max_items);
            }
            Ok(json!({
                "leftDir": diff.left_dir,
                "rightDir": diff.right_dir,
                "leftOnlyCount": diff.left_only_count,
                "rightOnlyCount": diff.right_only_count,
                "modifiedCount": diff.modified_count,
                "sameCount": diff.same_count,
                "elapsedMs": diff.elapsed_ms,
                "truncated": truncated,
                "items": diff.items,
            }))
        }
        "scan_disk_usage" => {
            let root = cfg.resolve_and_check_path(&req_str(args, "rootPath")?)?;
            let max_depth = args
                .get("maxTreeDepth")
                .and_then(|v| v.as_u64())
                .unwrap_or(3)
                .clamp(1, 6) as usize;
            let top_limit = args
                .get("topLimit")
                .and_then(|v| v.as_u64())
                .unwrap_or(25)
                .clamp(1, 100) as usize;
            let mut res = run_disk_xray(
                root.to_string_lossy().to_string(),
                max_depth,
                Arc::new(AtomicBool::new(false)),
                |_, _| {},
            )?;
            res.top_files.truncate(top_limit);
            res.by_extension.truncate(top_limit);
            res.heavy_dev_folders.truncate(top_limit);
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "find_duplicates" => {
            let raw_roots = req_str_array(args, "roots")?;
            let mut clean_roots = Vec::with_capacity(raw_roots.len());
            for r in raw_roots {
                let res = cfg.resolve_and_check_path(&r)?;
                clean_roots.push(res.to_string_lossy().to_string());
            }
            let min_size = args
                .get("minSizeBytes")
                .and_then(|v| v.as_u64())
                .unwrap_or(4096)
                .max(1);
            let include_hidden = args
                .get("includeHidden")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let max_groups = args
                .get("maxGroups")
                .and_then(|v| v.as_u64())
                .unwrap_or(50)
                .clamp(1, 200) as usize;
            let mut res = find_duplicates_sync(
                clean_roots,
                min_size,
                include_hidden,
                Arc::new(AtomicBool::new(false)),
                |_, _| {},
            )?;
            res.groups.truncate(max_groups);
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "find_file_locks" => {
            let resolved = cfg.resolve_and_check_path(&req_str(args, "path")?)?;
            let locks = find_file_locks(resolved.to_string_lossy().to_string())?;
            serde_json::to_value(locks).map_err(|e| e.to_string())
        }
        "inspect_archive" => {
            let resolved = cfg.resolve_and_check_path(&req_str(args, "archivePath")?)?;
            let pw = args.get("password").and_then(|v| v.as_str());
            let max_entries = args
                .get("maxEntries")
                .and_then(|v| v.as_u64())
                .unwrap_or(300)
                .clamp(1, 1500) as usize;
            let mut info = inspect_archive_sync(&resolved.to_string_lossy(), pw)?;
            if info.entries.len() > max_entries {
                info.entries.truncate(max_entries);
                info.truncated = true;
            }
            serde_json::to_value(info).map_err(|e| e.to_string())
        }
        "test_archive_integrity" => {
            let resolved = cfg.resolve_and_check_path(&req_str(args, "archivePath")?)?;
            let pw = args.get("password").and_then(|v| v.as_str());
            let res = test_archive_integrity_sync(&resolved.to_string_lossy(), pw)?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "create_archive" => {
            let raw_sources = req_str_array(args, "sources")?;
            let mut clean_sources = Vec::with_capacity(raw_sources.len());
            for s in raw_sources {
                let res = cfg.resolve_and_check_path(&s)?;
                clean_sources.push(res.to_string_lossy().to_string());
            }
            let dest_resolved = cfg.resolve_and_check_path(&req_str(args, "destPath")?)?;
            if is_protected_system_path(&dest_resolved) {
                return Err("Korunan Windows sistem yoluna arşiv yazılamaz.".to_string());
            }
            let part1 = PathBuf::from(format!("{}.001", dest_resolved.display()));
            if dest_resolved.exists() || part1.exists() {
                return Err(format!(
                    "Hedef arşiv zaten mevcut (üzerine yazma engellendi): {}",
                    dest_resolved.display()
                ));
            }
            let format = req_str(args, "format")?;
            let level = args
                .get("level")
                .and_then(|v| v.as_u64())
                .unwrap_or(6)
                .min(9) as u8;
            let password = args
                .get("password")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let split_size_mb = args.get("splitSizeMb").and_then(|v| v.as_u64());

            let created = create_advanced_archive_sync(ArchiveCreateParams {
                sources: clean_sources,
                dest_path: dest_resolved.to_string_lossy().to_string(),
                format,
                level,
                password,
                split_size_mb,
            })?;
            serde_json::to_value(created).map_err(|e| e.to_string())
        }
        "extract_archive" => {
            let resolved_ap = cfg.resolve_and_check_path(&req_str(args, "archivePath")?)?;
            let dest_opt = match args
                .get("destDir")
                .and_then(|v| v.as_str())
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
            {
                Some(raw_dest) => {
                    let resolved_dest = cfg.resolve_and_check_path(raw_dest)?;
                    if is_protected_system_path(&resolved_dest) {
                        return Err("Korunan Windows sistem klasörüne çıkarma yapılamaz.".to_string());
                    }
                    if resolved_dest.is_file() {
                        return Err("Hedef yol bir dosya — klasör olmalı.".to_string());
                    }
                    if resolved_dest.is_dir()
                        && fs::read_dir(&resolved_dest)
                            .map(|mut rd| rd.next().is_some())
                            .unwrap_or(false)
                    {
                        return Err(format!(
                            "Hedef klasör boş değil (üzerine yazma engellendi): {}",
                            resolved_dest.display()
                        ));
                    }
                    Some(resolved_dest.to_string_lossy().to_string())
                }
                None => {
                    if let Some(parent) = resolved_ap.parent() {
                        let _ = cfg.resolve_and_check_path(&parent.to_string_lossy())?;
                        if is_protected_system_path(parent) {
                            return Err("Korunan sistem klasörüne otomatik çıkarma engellendi.".to_string());
                        }
                    }
                    None
                }
            };

            let selected_entries = args
                .get("selectedEntries")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect::<Vec<_>>()
                });
            let password = args
                .get("password")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());

            let res = extract_archive_sync(ArchiveExtractParams {
                archive_path: resolved_ap.to_string_lossy().to_string(),
                dest_dir: dest_opt,
                selected_entries,
                password,
            })?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        other => Err(format!("Bilinmeyen MCP aracı: {}", other)),
    }
}

pub fn handle_mcp_request(line: &str, cfg: &McpConfig) -> Option<Value> {
    let req: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => {
            return Some(json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": format!("Parse error: {}", e) }
            }));
        }
    };

    // JSON-RPC notifications do not carry an `id` and must NOT produce a response.
    let Some(id) = req.get("id").cloned().filter(|v| !v.is_null()) else {
        return None;
    };

    let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "initialize" => {
            let client_ver = params
                .get("protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or("2024-11-05");
            let negotiated = match client_ver {
                "2025-03-26" | "2024-11-05" => client_ver,
                _ => "2024-11-05",
            };
            Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": negotiated,
                    "capabilities": {
                        "tools": { "listChanged": false }
                    },
                    "serverInfo": {
                        "name": "file-studio",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            }))
        }
        "ping" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        })),
        "tools/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": tool_definitions(cfg.read_only)
            }
        })),
        "tools/call" => {
            let tool_name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if tool_name.is_empty() {
                return Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32602, "message": "Missing tool name" }
                }));
            }
            let valid_names = [
                "list_directory",
                "search_files",
                "read_document_text",
                "compute_file_hash",
                "compare_folders",
                "scan_disk_usage",
                "find_duplicates",
                "find_file_locks",
                "inspect_archive",
                "test_archive_integrity",
                "create_archive",
                "extract_archive",
            ];
            if !valid_names.contains(&tool_name) {
                return Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32602, "message": format!("Unknown tool: {}", tool_name) }
                }));
            }
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match dispatch_tool(tool_name, &args, cfg) {
                Ok(val) => {
                    let text = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
                    Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": text }],
                            "isError": false
                        }
                    }))
                }
                Err(err_msg) => Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": format!("Error: {}", err_msg) }],
                        "isError": true
                    }
                })),
            }
        }
        other => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Method not found: {}", other) }
        })),
    }
}

pub fn run_stdio_mcp_server() {
    let cfg = McpConfig::from_env_and_args();
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    for line_res in stdin.lock().lines() {
        let Ok(line) = line_res else {
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(resp) = handle_mcp_request(trimmed, &cfg) {
            if let Ok(serialized) = serde_json::to_string(&resp) {
                let _ = writeln!(out, "{}", serialized);
                let _ = out.flush();
            }
        }
    }
}

#[tauri::command]
pub fn get_mcp_config_snippet(
    read_only: bool,
    allowed_roots: Vec<String>,
) -> Result<McpConfigSnippet, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_clean = strip_unc_prefix(&exe).to_string_lossy().to_string();

    let mut args = vec!["--mcp".to_string()];
    if read_only {
        args.push("--read-only".to_string());
    }
    let clean_roots: Vec<String> = allowed_roots
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if !clean_roots.is_empty() {
        args.push("--allowed-roots".to_string());
        args.push(clean_roots.join(";"));
    }

    let snippet_obj = json!({
        "mcpServers": {
            "file-studio": {
                "command": exe_clean,
                "args": args,
            }
        }
    });
    let json_snippet = serde_json::to_string_pretty(&snippet_obj).map_err(|e| e.to_string())?;

    let quoted_args: Vec<String> = args
        .iter()
        .map(|a| {
            if a.contains(' ') || a.contains(';') {
                format!("\"{}\"", a)
            } else {
                a.clone()
            }
        })
        .collect();
    let claude_cli_command = format!(
        "claude mcp add file-studio -- \"{}\" {}",
        exe_clean,
        quoted_args.join(" ")
    );

    Ok(McpConfigSnippet {
        exe_path: exe_clean,
        args,
        json_snippet,
        claude_cli_command,
        tool_count: tool_count(read_only),
        read_only,
    })
}
