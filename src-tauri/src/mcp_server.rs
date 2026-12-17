use crate::archive_ops::{
    create_advanced_archive_sync, extract_archive_sync, inspect_archive_sync,
    test_archive_integrity_sync, ArchiveCreateParams, ArchiveExtractParams,
};
use crate::cleaner::find_duplicates_sync;
use crate::disk_xray::run_disk_xray;
use crate::doc_ops::{
    describe_workbook, extract_mail_attachments, find_in_documents, query_table,
    read_document_ranged, read_mail_structured, utf8_truncate_with_flag, FindInDocsParams,
    QueryTableParams, ReadDocParams, WhereClause,
};
use crate::explorer::{compare_folders_sync, list_directory};
use crate::fs_utils::{
    is_cloud_placeholder, is_ignored_system_dir, is_protected_system_path, normalize_for_compare,
};
use crate::preview::compute_file_hash_with_algo;
use crate::search::{
    run_search, try_search_name_index, SearchIndexState, SearchParams,
};
use crate::system_ops::find_file_locks;
use jwalk::WalkDir;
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
    pub index_state: Arc<SearchIndexState>,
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

fn parse_roots_only(roots: Vec<String>) -> Vec<PathBuf> {
    roots
        .into_iter()
        .map(|r| r.trim().trim_matches('"').to_string())
        .filter(|r| !r.is_empty())
        .filter_map(|r| canonical_best_effort(Path::new(&r)).ok())
        .collect()
}

impl McpConfig {
    pub fn from_roots(read_only: bool, roots: Vec<String>) -> Self {
        Self {
            read_only,
            allowed_roots: parse_roots_only(roots),
            index_state: Arc::new(SearchIndexState::default()),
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

        Self {
            read_only,
            allowed_roots: parse_roots_only(raw_roots),
            index_state: Arc::new(SearchIndexState::load_or_default()),
        }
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
        14
    } else {
        17
    }
}

pub fn tool_definitions(read_only: bool) -> Value {
    let mut tools = vec![
        json!({
            "name": "list_directory",
            "description": "List files and folders inside a directory. Defaults to compact 1-line-per-entry TSV capped at maxChars (4000).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Directory path" },
                    "showHidden": { "type": "boolean", "description": "Include hidden/system entries (default false)" },
                    "maxEntries": { "type": "integer", "description": "Max entries to consider (default 200, max 2000)" },
                    "compact": { "type": "boolean", "description": "Default true: return compact lines bounded by maxChars" },
                    "fields": { "type": "array", "items": { "type": "string" }, "description": "Optional field filter when compact=false" },
                    "maxChars": { "type": "integer", "description": "Character cap for output (default 4000, max 100000)" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "search_files",
            "description": "Offline filename and/or document content search (PDF, Excel, Word, PowerPoint, Outlook .msg, .eml, CSV, code) with Turkish case-folding, optional parametric limits (unlimited by default), explicit coverage breakdown, and filename-index acceleration for mode='name'.",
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
                    "maxResults": { "type": "integer", "description": "Default 100, max 2000" },
                    "maxPagesPerPdf": { "type": "integer", "description": "Optional PDF page cap (unlimited if omitted)" },
                    "maxSheets": { "type": "integer", "description": "Optional Excel sheet cap (unlimited if omitted)" },
                    "maxRowsPerSheet": { "type": "integer", "description": "Optional Excel row cap per sheet (unlimited if omitted)" },
                    "maxFileBytes": { "type": "integer", "description": "Optional max file size in bytes (unlimited if omitted)" },
                    "maxPlainReadBytes": { "type": "integer", "description": "Optional plain-text byte limit (unlimited if omitted)" },
                    "timeBudgetMs": { "type": "integer", "description": "Optional soft time budget in ms; sets incomplete=true if reached" },
                    "useIndex": { "type": "boolean", "description": "Use cached filename index when mode='name' (default true)" },
                    "compact": { "type": "boolean", "description": "Default true: return root-relative compact TSV hits + full coverage" },
                    "fields": { "type": "array", "items": { "type": "string" }, "description": "Optional item fields when compact=false" },
                    "maxChars": { "type": "integer", "description": "Output char budget (default 4000, max 100000)" }
                },
                "required": ["roots", "query"]
            }
        }),
        json!({
            "name": "read_document_text",
            "description": "Full ranged document reader for PDF (pageRange), Excel (sheetName / allSheets / rowRange / columns with ISO dates), CSV/TSV, Word, PowerPoint, Outlook .msg/.eml, and plain text/code (lineRange).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Document file path" },
                    "pageRange": { "type": "string", "description": "1-based PDF page range, e.g. '1-3,90'" },
                    "sheetName": { "type": "string", "description": "Excel worksheet name" },
                    "allSheets": { "type": "boolean", "description": "Read across all sheets in Excel workbook" },
                    "rowRange": { "type": "string", "description": "1-based row range for Excel/CSV, e.g. '3390-3410'" },
                    "columns": { "type": "array", "items": { "type": "string" }, "description": "Optional column letters or header names" },
                    "lineRange": { "type": "string", "description": "1-based line range for plain text/code files" },
                    "maxChars": { "type": "integer", "description": "Max characters (default 20000, max 200000)" },
                    "offsetChars": { "type": "integer", "description": "Character offset for DOCX/PPTX pagination" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "find_in_documents",
            "description": "Targeted parallel multi-query search returning up to maxHitsPerFile hits per query per file (default 5, max 100) with exact page/cell coordinates (s.90, Sheet18!B47, l.45), per-query stats, and full search coverage breakdown.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "paths": { "type": "array", "items": { "type": "string" }, "description": "Specific file or folder paths" },
                    "root": { "type": "string", "description": "Root folder path (alternative to paths)" },
                    "extensions": { "type": "array", "items": { "type": "string" } },
                    "queries": { "type": "array", "items": { "type": "string" }, "description": "One or more search terms or regexes" },
                    "useRegex": { "type": "boolean" },
                    "caseInsensitive": { "type": "boolean", "description": "Default true (with Turkish case-folding)" },
                    "maxHitsPerFile": { "type": "integer", "description": "Max hits per query per file (default 5, max 100)" },
                    "maxHits": { "type": "integer", "description": "Default 40, max 500" },
                    "contextChars": { "type": "integer", "description": "Snippet context length (default 80)" },
                    "maxPagesPerPdf": { "type": "integer" },
                    "maxSheets": { "type": "integer" },
                    "maxRowsPerSheet": { "type": "integer" },
                    "maxFileBytes": { "type": "integer" },
                    "maxPlainReadBytes": { "type": "integer" },
                    "timeBudgetMs": { "type": "integer" },
                    "maxChars": { "type": "integer", "description": "Output char budget (default 4000, max 100000)" }
                },
                "required": ["queries"]
            }
        }),
        json!({
            "name": "describe_workbook",
            "description": "Inspect all worksheets of an Excel (.xlsx/.xlsm/.xls/.xlsb/.ods) or CSV/TSV file in one call: dimensions, hidden status, inferred header row, column headers, and first 3 sample rows.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Workbook or CSV/TSV file path" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "query_table",
            "description": "Filter Excel/CSV/TSV rows with where clauses (=, !=, contains, >, <, >=, <=, between) and column projection, OR search across ALL sheets via findAnywhere returning Sheet!A2 coordinates.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Workbook or CSV/TSV file path" },
                    "sheet": { "type": "string", "description": "Worksheet name (default: first sheet)" },
                    "headerRow": { "type": "integer", "description": "1-based header row (auto-inferred if omitted)" },
                    "where": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "column": { "type": "string" },
                                "op": { "type": "string", "enum": ["=", "!=", "contains", ">", "<", ">=", "<=", "between"] },
                                "value": {},
                                "value2": {}
                            },
                            "required": ["column", "op", "value"]
                        }
                    },
                    "columns": { "type": "array", "items": { "type": "string" } },
                    "limit": { "type": "integer", "description": "Default 50, max 1000" },
                    "offset": { "type": "integer", "description": "Default 0" },
                    "findAnywhere": { "type": "string", "description": "Search every cell across all sheets and return cell coordinates" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "read_mail",
            "description": "Read an Outlook .msg (OLE2/CFBF) or .eml email offline: sender, recipients, date, subject, body text, and attachment names/sizes.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Path to .msg or .eml file" },
                    "maxChars": { "type": "integer", "description": "Max body chars (default 8000, max 100000)" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "compute_file_hash",
            "description": "Compute BLAKE3 and/or SHA-256 cryptographic hashes for a single file, list of paths, or all files in a root folder.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Single file path" },
                    "paths": { "type": "array", "items": { "type": "string" }, "description": "Batch file paths" },
                    "root": { "type": "string", "description": "Directory root for batch hashing" },
                    "extensions": { "type": "array", "items": { "type": "string" } },
                    "algorithm": { "type": "string", "enum": ["blake3", "sha256", "both"], "description": "Default: blake3 (or sha256/both)" },
                    "compact": { "type": "boolean", "description": "Compact TSV output in batch mode (default true)" },
                    "maxChars": { "type": "integer", "description": "Output char budget in batch mode (default 4000)" }
                }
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
                    "maxItems": { "type": "integer", "description": "Default 200, max 1000" },
                    "compact": { "type": "boolean", "description": "Default true: compact TSV items" },
                    "maxChars": { "type": "integer", "description": "Default 4000" }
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
        tools.push(json!({
            "name": "extract_mail_attachments",
            "description": "Extract attachments from an Outlook .msg or .eml file into destDir within allowed roots. Never overwrites existing files.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Path to .msg or .eml file" },
                    "destDir": { "type": "string", "description": "Destination directory" },
                    "selectedAttachments": { "type": "array", "items": { "type": "string" }, "description": "Optional subset of attachment filenames" }
                },
                "required": ["path", "destDir"]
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

fn opt_str_array(args: &Value, key: &str) -> Option<Vec<String>> {
    let arr = args.get(key)?.as_array()?;
    let out: Vec<String> = arr
        .iter()
        .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
        .collect();
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn filter_obj_fields(val: Value, fields: &[String]) -> Value {
    let Value::Object(map) = val else {
        return val;
    };
    let mut out = serde_json::Map::new();
    for f in fields {
        if let Some(v) = map.get(f) {
            out.insert(f.clone(), v.clone());
        }
    }
    Value::Object(out)
}

fn rel_from_any_root(candidate: &str, roots: &[PathBuf]) -> String {
    let cp = strip_unc_prefix(Path::new(candidate));
    for r in roots {
        let rr = strip_unc_prefix(r);
        if let Ok(rel) = cp.strip_prefix(&rr) {
            let s = rel.to_string_lossy().replace('\\', "/");
            return if s.is_empty() {
                ".".to_string()
            } else {
                s
            };
        }
    }
    candidate.to_string()
}

fn relativize_single_root_fields(val: &mut Value, roots: &[PathBuf]) {
    if roots.len() != 1 {
        return;
    }
    match val {
        Value::Object(map) => {
            if let Some(Value::String(s)) = map.get_mut("path") {
                *s = rel_from_any_root(s, roots);
            }
            for (k, v) in map.iter_mut() {
                if k == "filesUnreadableSamples" {
                    if let Value::Array(arr) = v {
                        for el in arr.iter_mut() {
                            if let Value::String(s) = el {
                                *s = rel_from_any_root(s, roots);
                            }
                        }
                    }
                } else {
                    relativize_single_root_fields(v, roots);
                }
            }
        }
        Value::Array(arr) => {
            for v in arr.iter_mut() {
                relativize_single_root_fields(v, roots);
            }
        }
        _ => {}
    }
}

fn dispatch_tool(name: &str, args: &Value, cfg: &McpConfig) -> Result<Value, String> {
    let mut out = dispatch_tool_inner(name, args, cfg)?;
    relativize_single_root_fields(&mut out, &cfg.allowed_roots);
    Ok(out)
}

fn dispatch_tool_inner(name: &str, args: &Value, cfg: &McpConfig) -> Result<Value, String> {
    if cfg.read_only
        && matches!(
            name,
            "create_archive" | "extract_archive" | "extract_mail_attachments"
        )
    {
        return Err("Salt okunur (--read-only) MCP modunda yazma aracı engellendi.".to_string());
    }

    match name {
        "list_directory" => {
            let raw_path = req_str(args, "path")?;
            let resolved = cfg.resolve_and_check_path(&raw_path)?;
            let show_hidden = args
                .get("showHidden")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let max_entries = args
                .get("maxEntries")
                .and_then(|v| v.as_u64())
                .unwrap_or(200)
                .clamp(1, 2000) as usize;
            let compact = args
                .get("compact")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let max_chars = args
                .get("maxChars")
                .and_then(|v| v.as_u64())
                .unwrap_or(4000)
                .clamp(256, 100_000) as usize;
            let fields = opt_str_array(args, "fields");

            let listing = list_directory(resolved.to_string_lossy().to_string(), show_hidden)?;
            let total_entries = listing.entries.len();
            let capped_entries: Vec<_> = listing.entries.into_iter().take(max_entries).collect();

            if compact && fields.is_none() {
                let budget = max_chars.saturating_sub(280).max(200);
                let mut lines = Vec::new();
                let mut used = 0usize;
                for e in &capped_entries {
                    let typ = if e.is_dir {
                        "D"
                    } else if e.cloud_only {
                        "C"
                    } else {
                        "F"
                    };
                    let line = format!("{}\t{}\t{}", typ, e.name, e.size);
                    let lc = line.chars().count() + 1;
                    if !lines.is_empty() && used + lc > budget {
                        break;
                    }
                    used += lc;
                    lines.push(line);
                }
                let remaining = total_entries.saturating_sub(lines.len());
                return Ok(json!({
                    "path": listing.path,
                    "totalFiles": listing.total_files,
                    "totalDirs": listing.total_dirs,
                    "totalSize": listing.total_size,
                    "cloudCount": listing.cloud_count,
                    "truncated": remaining > 0,
                    "remaining": remaining,
                    "entriesTsv": lines.join("\n"),
                }));
            }

            let mut out_entries = Vec::new();
            let budget = max_chars.saturating_sub(320).max(250);
            let mut used = 2usize;
            let mut truncated = total_entries > capped_entries.len();
            for e in capped_entries {
                let mut val = serde_json::to_value(e).map_err(|er| er.to_string())?;
                if let Some(ref fl) = fields {
                    val = filter_obj_fields(val, fl);
                }
                let serialized_len = val.to_string().chars().count() + 1;
                if !out_entries.is_empty() && used + serialized_len > budget {
                    truncated = true;
                    break;
                }
                used += serialized_len;
                out_entries.push(val);
            }
            let remaining = total_entries.saturating_sub(out_entries.len());
            Ok(json!({
                "path": listing.path,
                "parent": listing.parent,
                "totalFiles": listing.total_files,
                "totalDirs": listing.total_dirs,
                "totalSize": listing.total_size,
                "cloudCount": listing.cloud_count,
                "truncated": truncated || remaining > 0,
                "remaining": remaining,
                "entries": out_entries,
            }))
        }
        "search_files" => {
            let raw_roots = req_str_array(args, "roots")?;
            let mut clean_roots = Vec::with_capacity(raw_roots.len());
            let mut root_paths = Vec::with_capacity(raw_roots.len());
            for r in raw_roots {
                let res = cfg.resolve_and_check_path(&r)?;
                clean_roots.push(res.to_string_lossy().to_string());
                root_paths.push(res);
            }
            let query = req_str(args, "query")?;
            let mode = args
                .get("mode")
                .and_then(|v| v.as_str())
                .unwrap_or("both")
                .to_string();
            let extensions = opt_str_array(args, "extensions").unwrap_or_default();
            let use_regex = args.get("useRegex").and_then(|v| v.as_bool()).unwrap_or(false);
            let case_sensitive = args
                .get("caseSensitive")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let modified_days = args.get("modifiedDays").and_then(|v| v.as_u64());
            let max_results = args
                .get("maxResults")
                .and_then(|v| v.as_u64())
                .unwrap_or(100)
                .clamp(1, 2000) as usize;
            let max_pages_per_pdf = args
                .get("maxPagesPerPdf")
                .and_then(|v| v.as_u64())
                .map(|v| v.max(1) as usize);
            let max_sheets = args
                .get("maxSheets")
                .and_then(|v| v.as_u64())
                .map(|v| v.max(1) as usize);
            let max_rows_per_sheet = args
                .get("maxRowsPerSheet")
                .and_then(|v| v.as_u64())
                .map(|v| v.max(1) as usize);
            let max_file_bytes = args.get("maxFileBytes").and_then(|v| v.as_u64());
            let max_plain_read_bytes = args
                .get("maxPlainReadBytes")
                .and_then(|v| v.as_u64())
                .map(|v| v.max(1) as usize);
            let time_budget_ms = args.get("timeBudgetMs").and_then(|v| v.as_u64());
            let use_index = args.get("useIndex").and_then(|v| v.as_bool());
            let compact = args
                .get("compact")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let max_chars = args
                .get("maxChars")
                .and_then(|v| v.as_u64())
                .unwrap_or(4000)
                .clamp(256, 100_000) as usize;
            let fields = opt_str_array(args, "fields");

            let search_params = SearchParams {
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
                max_pages_per_pdf,
                max_sheets,
                max_rows_per_sheet,
                max_file_bytes,
                max_plain_read_bytes,
                time_budget_ms,
                use_index,
            };

            let resp = match try_search_name_index(&search_params, &cfg.index_state)? {
                Some(fast) => fast,
                None => run_search(
                    search_params,
                    Arc::new(AtomicBool::new(false)),
                    |_, _, _| {},
                )?,
            };

            if compact && fields.is_none() {
                let cov_json = serde_json::to_value(&resp.coverage).map_err(|e| e.to_string())?;
                let warn_json = serde_json::to_value(&resp.warnings).map_err(|e| e.to_string())?;
                let cov_len = cov_json.to_string().chars().count();
                let warn_len = warn_json.to_string().chars().count();
                let budget = max_chars.saturating_sub(260 + cov_len + warn_len).max(300);

                let mut lines = Vec::new();
                let mut used = 0usize;
                let mut hit_trunc = resp.truncated;
                for it in &resp.items {
                    let rel = rel_from_any_root(&it.path, &root_paths);
                    let snip = if it.snippet.is_empty() {
                        String::new()
                    } else {
                        let (s, _) = utf8_truncate_with_flag(&it.snippet, 100);
                        s
                    };
                    let line = format!("{}\t{}\t{}\t{}", it.match_kind, rel, it.match_location, snip);
                    let lc = line.chars().count() + 1;
                    if !lines.is_empty() && used + lc > budget {
                        hit_trunc = true;
                        break;
                    }
                    used += lc;
                    lines.push(line);
                }
                let remaining = resp.matched_count.saturating_sub(lines.len());
                return Ok(json!({
                    "matchedCount": resp.matched_count,
                    "returnedCount": lines.len(),
                    "remaining": remaining,
                    "scannedFiles": resp.scanned_files,
                    "skippedCloudCount": resp.skipped_cloud_count,
                    "skippedScannedPdfCount": resp.skipped_scanned_pdf_count,
                    "elapsedMs": resp.elapsed_ms,
                    "truncated": hit_trunc,
                    "incomplete": resp.incomplete,
                    "warnings": resp.warnings,
                    "coverage": resp.coverage,
                    "hitsTsv": lines.join("\n"),
                }));
            }

            if let Some(ref fl) = fields {
                let projected: Vec<Value> = resp
                    .items
                    .into_iter()
                    .filter_map(|it| serde_json::to_value(it).ok())
                    .map(|v| filter_obj_fields(v, fl))
                    .collect();
                return Ok(json!({
                    "matchedCount": resp.matched_count,
                    "scannedFiles": resp.scanned_files,
                    "skippedCloudCount": resp.skipped_cloud_count,
                    "skippedScannedPdfCount": resp.skipped_scanned_pdf_count,
                    "warnings": resp.warnings,
                    "elapsedMs": resp.elapsed_ms,
                    "truncated": resp.truncated,
                    "incomplete": resp.incomplete,
                    "coverage": resp.coverage,
                    "items": projected,
                }));
            }

            serde_json::to_value(resp).map_err(|e| e.to_string())
        }
        "read_document_text" => {
            let raw_path = req_str(args, "path")?;
            let resolved = cfg.resolve_and_check_path(&raw_path)?;
            if !resolved.is_file() {
                return Err(format!("Dosya bulunamadı: {}", raw_path));
            }
            if is_cloud_placeholder(&resolved) {
                return Err(
                    "OneDrive yalnızca çevrimiçi bulut taslağı — indirilmeden atlandı.".to_string(),
                );
            }
            let max_chars = args
                .get("maxChars")
                .and_then(|v| v.as_u64())
                .unwrap_or(20_000)
                .clamp(256, 200_000) as usize;
            let offset_chars = args
                .get("offsetChars")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as usize;
            let page_range = args
                .get("pageRange")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let sheet_name = args
                .get("sheetName")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let all_sheets = args
                .get("allSheets")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let row_range = args
                .get("rowRange")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let columns = opt_str_array(args, "columns");
            let line_range = args
                .get("lineRange")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());

            read_document_ranged(ReadDocParams {
                path: resolved,
                page_range,
                sheet_name,
                all_sheets,
                row_range,
                columns,
                line_range,
                max_chars,
                offset_chars,
            })
        }
        "find_in_documents" => {
            let queries = req_str_array(args, "queries")?;
            let paths = match opt_str_array(args, "paths") {
                Some(raw_list) => {
                    let mut out = Vec::with_capacity(raw_list.len());
                    for rp in raw_list {
                        out.push(cfg.resolve_and_check_path(&rp)?);
                    }
                    Some(out)
                }
                None => None,
            };
            let root = match args.get("root").and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty()) {
                Some(rr) => Some(cfg.resolve_and_check_path(rr)?),
                None => None,
            };
            if paths.is_none() && root.is_none() {
                return Err("'paths' veya 'root' parametrelerinden biri verilmelidir.".to_string());
            }

            find_in_documents(FindInDocsParams {
                paths,
                root,
                extensions: opt_str_array(args, "extensions").unwrap_or_default(),
                queries,
                use_regex: args.get("useRegex").and_then(|v| v.as_bool()).unwrap_or(false),
                case_insensitive: args
                    .get("caseInsensitive")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
                max_hits_per_file: args
                    .get("maxHitsPerFile")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(5)
                    .clamp(1, 100) as usize,
                max_hits: args
                    .get("maxHits")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(40)
                    .clamp(1, 500) as usize,
                context_chars: args
                    .get("contextChars")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(80)
                    .clamp(20, 400) as usize,
                max_pages_per_pdf: args
                    .get("maxPagesPerPdf")
                    .and_then(|v| v.as_u64())
                    .map(|v| v.max(1) as usize),
                max_sheets: args
                    .get("maxSheets")
                    .and_then(|v| v.as_u64())
                    .map(|v| v.max(1) as usize),
                max_rows_per_sheet: args
                    .get("maxRowsPerSheet")
                    .and_then(|v| v.as_u64())
                    .map(|v| v.max(1) as usize),
                max_file_bytes: args.get("maxFileBytes").and_then(|v| v.as_u64()),
                max_plain_read_bytes: args
                    .get("maxPlainReadBytes")
                    .and_then(|v| v.as_u64())
                    .map(|v| v.max(1) as usize),
                time_budget_ms: args.get("timeBudgetMs").and_then(|v| v.as_u64()),
                max_chars: args
                    .get("maxChars")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(4000)
                    .clamp(512, 100_000) as usize,
            })
        }
        "describe_workbook" => {
            let resolved = cfg.resolve_and_check_path(&req_str(args, "path")?)?;
            if is_cloud_placeholder(&resolved) {
                return Err(
                    "OneDrive yalnızca çevrimiçi bulut taslağı — okuma atlandı.".to_string(),
                );
            }
            describe_workbook(&resolved)
        }
        "query_table" => {
            let resolved = cfg.resolve_and_check_path(&req_str(args, "path")?)?;
            if is_cloud_placeholder(&resolved) {
                return Err(
                    "OneDrive yalnızca çevrimiçi bulut taslağı — okuma atlandı.".to_string(),
                );
            }
            let where_clauses: Vec<WhereClause> = match args.get("where") {
                Some(val) if !val.is_null() => {
                    serde_json::from_value(val.clone()).map_err(|e| format!("Geçersiz 'where' filtresi: {}", e))?
                }
                _ => Vec::new(),
            };
            query_table(QueryTableParams {
                path: resolved,
                sheet: args
                    .get("sheet")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                header_row: args
                    .get("headerRow")
                    .and_then(|v| v.as_u64())
                    .map(|v| v.max(1) as usize),
                where_clauses,
                columns: opt_str_array(args, "columns"),
                limit: args
                    .get("limit")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(50)
                    .clamp(1, 1000) as usize,
                offset: args.get("offset").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                find_anywhere: args
                    .get("findAnywhere")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
            })
        }
        "read_mail" => {
            let resolved = cfg.resolve_and_check_path(&req_str(args, "path")?)?;
            if !resolved.is_file() {
                return Err(format!("Dosya bulunamadı: {}", resolved.display()));
            }
            if is_cloud_placeholder(&resolved) {
                return Err(
                    "OneDrive yalnızca çevrimiçi bulut taslağı — okuma atlandı.".to_string(),
                );
            }
            let max_chars = args
                .get("maxChars")
                .and_then(|v| v.as_u64())
                .unwrap_or(8000)
                .clamp(256, 100_000) as usize;
            read_mail_structured(&resolved, max_chars)
        }
        "extract_mail_attachments" => {
            let resolved_mail = cfg.resolve_and_check_path(&req_str(args, "path")?)?;
            let resolved_dest = cfg.resolve_and_check_path(&req_str(args, "destDir")?)?;
            if is_protected_system_path(&resolved_dest) {
                return Err(
                    "Korunan Windows sistem klasörüne ek çıkartılamaz.".to_string(),
                );
            }
            if resolved_dest.is_file() {
                return Err("Hedef yol bir dosya — klasör olmalı.".to_string());
            }
            let sel = opt_str_array(args, "selectedAttachments");
            extract_mail_attachments(&resolved_mail, &resolved_dest, sel.as_deref())
        }
        "compute_file_hash" => {
            let algorithm = args
                .get("algorithm")
                .and_then(|v| v.as_str())
                .unwrap_or("blake3");
            let single_path = args
                .get("path")
                .and_then(|v| v.as_str())
                .map(|s| s.trim())
                .filter(|s| !s.is_empty());
            let batch_paths = opt_str_array(args, "paths");
            let root_str = args
                .get("root")
                .and_then(|v| v.as_str())
                .map(|s| s.trim())
                .filter(|s| !s.is_empty());

            if let Some(sp) = single_path {
                if batch_paths.is_none() && root_str.is_none() {
                    let resolved = cfg.resolve_and_check_path(sp)?;
                    if is_cloud_placeholder(&resolved) {
                        return Err(
                            "OneDrive yalnızca çevrimiçi bulut taslağı — hash atlandı."
                                .to_string(),
                        );
                    }
                    return compute_file_hash_with_algo(&resolved, algorithm);
                }
            }

            let mut targets: Vec<PathBuf> = Vec::new();
            let mut root_base: Option<PathBuf> = None;
            if let Some(bp) = batch_paths {
                for raw in bp {
                    let r = cfg.resolve_and_check_path(&raw)?;
                    if r.is_file() {
                        targets.push(r);
                    }
                }
            } else if let Some(rs) = root_str {
                let root_dir = cfg.resolve_and_check_path(rs)?;
                if !root_dir.is_dir() {
                    return Err(format!("Klasör bulunamadı: {}", rs));
                }
                let ext_filter: Vec<String> = opt_str_array(args, "extensions")
                    .unwrap_or_default()
                    .into_iter()
                    .map(|e| e.trim_start_matches('.').to_lowercase())
                    .collect();
                let walker = WalkDir::new(&root_dir)
                    .follow_links(false)
                    .skip_hidden(false)
                    .process_read_dir(|_d, _p, _s, children| {
                        children.retain(|res| match res {
                            Ok(ent) => {
                                let nm = ent.file_name.to_string_lossy();
                                !(ent.file_type.is_dir() && is_ignored_system_dir(&nm))
                                    && !nm.starts_with('.')
                            }
                            Err(_) => false,
                        });
                    });
                for ent in walker.into_iter().flatten() {
                    if ent.depth > 0 && ent.file_type.is_file() {
                        let p = ent.path();
                        if !ext_filter.is_empty() {
                            let ext = p
                                .extension()
                                .map(|e| e.to_string_lossy().to_lowercase())
                                .unwrap_or_default();
                            if !ext_filter.contains(&ext) {
                                continue;
                            }
                        }
                        targets.push(p);
                    }
                }
                root_base = Some(root_dir);
            } else {
                return Err("'path', 'paths' veya 'root' parametrelerinden biri verilmelidir.".to_string());
            }

            let compact = args
                .get("compact")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let max_chars = args
                .get("maxChars")
                .and_then(|v| v.as_u64())
                .unwrap_or(4000)
                .clamp(256, 100_000) as usize;

            let mut results = Vec::with_capacity(targets.len());
            let mut skipped_cloud = 0usize;
            for p in targets {
                if is_cloud_placeholder(&p) {
                    skipped_cloud += 1;
                    continue;
                }
                if let Ok(mut item) = compute_file_hash_with_algo(&p, algorithm) {
                    if let Some(ref rb) = root_base {
                        if let Ok(rel) = p.strip_prefix(rb) {
                            if let Some(obj) = item.as_object_mut() {
                                obj.insert(
                                    "path".to_string(),
                                    json!(rel.to_string_lossy().replace('\\', "/")),
                                );
                            }
                        }
                    }
                    results.push(item);
                }
            }

            if compact {
                let budget = max_chars.saturating_sub(220).max(200);
                let mut lines = Vec::new();
                let mut used = 0usize;
                for it in &results {
                    let p = it.get("path").and_then(|v| v.as_str()).unwrap_or("");
                    let sz = it.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
                    let h = if let (Some(s), Some(b)) = (
                        it.get("sha256").and_then(|v| v.as_str()),
                        it.get("blake3").and_then(|v| v.as_str()),
                    ) {
                        format!("sha256:{} blake3:{}", s, b)
                    } else if let Some(s) = it.get("sha256").and_then(|v| v.as_str()) {
                        s.to_string()
                    } else {
                        it.get("blake3")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string()
                    };
                    let line = format!("{}\t{}\t{}", h, sz, p);
                    let lc = line.chars().count() + 1;
                    if !lines.is_empty() && used + lc > budget {
                        break;
                    }
                    used += lc;
                    lines.push(line);
                }
                let remaining = results.len().saturating_sub(lines.len());
                return Ok(json!({
                    "algorithm": algorithm,
                    "count": results.len(),
                    "returnedCount": lines.len(),
                    "skippedCloud": skipped_cloud,
                    "truncated": remaining > 0,
                    "remaining": remaining,
                    "hashesTsv": lines.join("\n"),
                }));
            }

            Ok(json!({
                "algorithm": algorithm,
                "count": results.len(),
                "skippedCloud": skipped_cloud,
                "items": results,
            }))
        }
        "compare_folders" => {
            let left = cfg.resolve_and_check_path(&req_str(args, "leftDir")?)?;
            let right = cfg.resolve_and_check_path(&req_str(args, "rightDir")?)?;
            let recursive = args
                .get("recursive")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let max_items = args
                .get("maxItems")
                .and_then(|v| v.as_u64())
                .unwrap_or(200)
                .clamp(1, 1000) as usize;
            let compact = args
                .get("compact")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let max_chars = args
                .get("maxChars")
                .and_then(|v| v.as_u64())
                .unwrap_or(4000)
                .clamp(256, 100_000) as usize;
            let mut diff = compare_folders_sync(&left, &right, recursive)?;
            let total_diff = diff.items.len();
            let capped: Vec<_> = diff.items.drain(..total_diff.min(max_items)).collect();
            if compact {
                let budget = max_chars.saturating_sub(260).max(200);
                let mut lines = Vec::new();
                let mut used = 0usize;
                for it in &capped {
                    let sz = it.left_size.or(it.right_size).unwrap_or(0);
                    let line = format!("{}\t{}\t{}", it.status, sz, it.rel_path);
                    let lc = line.chars().count() + 1;
                    if !lines.is_empty() && used + lc > budget {
                        break;
                    }
                    used += lc;
                    lines.push(line);
                }
                let remaining = total_diff.saturating_sub(lines.len());
                return Ok(json!({
                    "leftDir": diff.left_dir,
                    "rightDir": diff.right_dir,
                    "leftOnlyCount": diff.left_only_count,
                    "rightOnlyCount": diff.right_only_count,
                    "modifiedCount": diff.modified_count,
                    "sameCount": diff.same_count,
                    "elapsedMs": diff.elapsed_ms,
                    "truncated": remaining > 0,
                    "remaining": remaining,
                    "itemsTsv": lines.join("\n"),
                }));
            }
            let truncated = total_diff > capped.len();
            Ok(json!({
                "leftDir": diff.left_dir,
                "rightDir": diff.right_dir,
                "leftOnlyCount": diff.left_only_count,
                "rightOnlyCount": diff.right_only_count,
                "modifiedCount": diff.modified_count,
                "sameCount": diff.same_count,
                "elapsedMs": diff.elapsed_ms,
                "truncated": truncated,
                "items": capped,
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
                        return Err(
                            "Korunan Windows sistem klasörüne çıkarma yapılamaz.".to_string(),
                        );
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
                            return Err(
                                "Korunan sistem klasörüne otomatik çıkarma engellendi."
                                    .to_string(),
                            );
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
                .map(|s| s.trim())
                .unwrap_or("2024-11-05");
            let negotiated = if client_ver.starts_with("202") {
                client_ver
            } else {
                "2024-11-05"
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
                        "version": env!("FS_BUILD_ID")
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
                "find_in_documents",
                "describe_workbook",
                "query_table",
                "read_mail",
                "compute_file_hash",
                "compare_folders",
                "scan_disk_usage",
                "find_duplicates",
                "find_file_locks",
                "inspect_archive",
                "test_archive_integrity",
                "create_archive",
                "extract_archive",
                "extract_mail_attachments",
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
