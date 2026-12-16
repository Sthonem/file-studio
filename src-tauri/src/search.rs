use crate::fs_utils::{
    classify_kind, is_cloud_placeholder_meta, is_hidden_entry, is_ignored_system_dir, modified_ms,
    normalize_for_compare,
};
use crate::preview::{extract_docx_text, extract_pptx_text};
use crate::CancelState;
use calamine::{open_workbook_auto, DataType, Reader as CalamineReader};
use jwalk::WalkDir;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tauri::{AppHandle, Emitter, State};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const MAX_CONTENT_SEARCH_BYTES: u64 = 25 * 1024 * 1024;
const MAX_PLAIN_READ_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchParams {
    pub roots: Vec<String>,
    pub query: String,
    pub mode: String, // "name" | "content" | "both"
    pub use_regex: bool,
    pub case_sensitive: bool,
    pub extensions: Vec<String>,
    pub min_size: Option<u64>,
    pub max_size: Option<u64>,
    pub modified_days: Option<u64>,
    pub include_hidden: bool,
    pub max_results: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchMatchItem {
    pub path: String,
    pub name: String,
    pub parent: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified_ms: i64,
    pub ext: String,
    pub kind: String,
    pub cloud_only: bool,
    pub match_kind: String, // "name" | "content" | "both"
    pub match_location: String,
    pub snippet: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub items: Vec<SearchMatchItem>,
    pub scanned_files: usize,
    pub matched_count: usize,
    pub skipped_cloud_count: usize,
    pub skipped_scanned_pdf_count: usize,
    pub scanned_pdf_samples: Vec<String>,
    pub warnings: Vec<String>,
    pub elapsed_ms: u64,
    pub truncated: bool,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProgressEvent {
    task: String,
    scanned: usize,
    matched: usize,
    detail: String,
}

pub fn fold_tr_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\u{0307}' => {}
            'İ' | 'I' | 'ı' | 'i' => out.push('i'),
            'Ş' | 'ş' => out.push('ş'),
            'Ğ' | 'ğ' => out.push('ğ'),
            'Ü' | 'ü' => out.push('ü'),
            'Ö' | 'ö' => out.push('ö'),
            'Ç' | 'ç' => out.push('ç'),
            other => {
                for lc in other.to_lowercase() {
                    out.push(lc);
                }
            }
        }
    }
    out
}

fn fold_tr_with_byte_map(s: &str) -> (String, Vec<usize>) {
    let mut folded = String::with_capacity(s.len());
    let mut byte_map = Vec::with_capacity(s.len() + 1);
    for (orig_start, ch) in s.char_indices() {
        match ch {
            '\u{0307}' => {}
            'İ' | 'I' | 'ı' | 'i' => {
                folded.push('i');
                byte_map.push(orig_start);
            }
            'Ş' | 'ş' => {
                let b0 = folded.len();
                folded.push('ş');
                for _ in b0..folded.len() {
                    byte_map.push(orig_start);
                }
            }
            'Ğ' | 'ğ' => {
                let b0 = folded.len();
                folded.push('ğ');
                for _ in b0..folded.len() {
                    byte_map.push(orig_start);
                }
            }
            'Ü' | 'ü' => {
                let b0 = folded.len();
                folded.push('ü');
                for _ in b0..folded.len() {
                    byte_map.push(orig_start);
                }
            }
            'Ö' | 'ö' => {
                let b0 = folded.len();
                folded.push('ö');
                for _ in b0..folded.len() {
                    byte_map.push(orig_start);
                }
            }
            'Ç' | 'ç' => {
                let b0 = folded.len();
                folded.push('ç');
                for _ in b0..folded.len() {
                    byte_map.push(orig_start);
                }
            }
            other => {
                for lc in other.to_lowercase() {
                    let b0 = folded.len();
                    folded.push(lc);
                    for _ in b0..folded.len() {
                        byte_map.push(orig_start);
                    }
                }
            }
        }
    }
    byte_map.push(s.len());
    (folded, byte_map)
}

fn normalize_tr_regex(pat: &str) -> String {
    let mut out = String::with_capacity(pat.len() * 2);
    let mut chars = pat.chars().peekable();
    let mut in_class = false;
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            out.push('\\');
            if let Some(next_ch) = chars.next() {
                out.push(next_ch);
            }
            continue;
        }
        if ch == '[' && !in_class {
            in_class = true;
            out.push(ch);
            continue;
        }
        if ch == ']' && in_class {
            in_class = false;
            out.push(ch);
            continue;
        }
        if !in_class {
            match ch {
                '\u{0307}' => {}
                'İ' | 'I' | 'ı' | 'i' => out.push_str("[İiIı]"),
                _ => out.push(ch),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

enum Matcher {
    Literal { raw: String, lower: String, case_sensitive: bool },
    Regex(Regex),
}

impl Matcher {
    fn build(query: &str, use_regex: bool, case_sensitive: bool) -> Result<Option<Self>, String> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(None);
        }
        if use_regex {
            let pat = if case_sensitive {
                q.to_string()
            } else {
                format!("(?i){}", normalize_tr_regex(q))
            };
            let re = Regex::new(&pat).map_err(|e| format!("Geçersiz Regex: {}", e))?;
            Ok(Some(Matcher::Regex(re)))
        } else {
            Ok(Some(Matcher::Literal {
                raw: q.to_string(),
                lower: fold_tr_case(q),
                case_sensitive,
            }))
        }
    }

    fn find_span(&self, haystack: &str) -> Option<(usize, usize)> {
        match self {
            Matcher::Regex(re) => re.find(haystack).map(|m| (m.start(), m.end())),
            Matcher::Literal {
                raw,
                lower,
                case_sensitive,
            } => {
                if *case_sensitive {
                    haystack.find(raw.as_str()).map(|s| (s, s + raw.len()))
                } else {
                    let (folded, byte_map) = fold_tr_with_byte_map(haystack);
                    folded.find(lower.as_str()).map(|s| {
                        let mut orig_start = byte_map[s];
                        while orig_start < haystack.len() && !haystack.is_char_boundary(orig_start) {
                            orig_start -= 1;
                        }
                        let mut orig_end = byte_map[(s + lower.len()).min(folded.len())];
                        while orig_end < haystack.len() && !haystack.is_char_boundary(orig_end) {
                            orig_end += 1;
                        }
                        (orig_start, orig_end)
                    })
                }
            }
        }
    }
}

enum ContentSearchOutcome {
    Matched(String, String),
    NoMatch,
    ScannedPdfNoText,
}

fn make_snippet(text: &str, start: usize, end: usize) -> String {
    let mut lo = start.saturating_sub(50);
    while lo > 0 && !text.is_char_boundary(lo) {
        lo -= 1;
    }
    let mut hi = (end + 90).min(text.len());
    while hi < text.len() && !text.is_char_boundary(hi) {
        hi += 1;
    }
    let slice = text[lo..hi].replace(['\r', '\n', '\t'], " ");
    let trimmed = slice.split_whitespace().collect::<Vec<_>>().join(" ");
    let prefix = if lo > 0 { "…" } else { "" };
    let suffix = if hi < text.len() { "…" } else { "" };
    format!("{}{}{}", prefix, trimmed, suffix)
}

fn search_document_content(path: &Path, ext_no_dot: &str, matcher: &Matcher) -> ContentSearchOutcome {
    match ext_no_dot {
        "txt" | "md" | "json" | "csv" | "tsv" | "xml" | "html" | "htm" | "log" | "eml" | "yml"
        | "yaml" | "toml" | "ini" | "cfg" | "py" | "ts" | "tsx" | "js" | "jsx" | "rs" | "css"
        | "sql" | "sh" | "ps1" => {
            let Ok(f) = File::open(path) else {
                return ContentSearchOutcome::NoMatch;
            };
            let mut limited = f.take(MAX_PLAIN_READ_BYTES as u64);
            let mut buf = Vec::new();
            if limited.read_to_end(&mut buf).is_err() {
                return ContentSearchOutcome::NoMatch;
            }
            let content = String::from_utf8_lossy(&buf);
            for (idx, line) in content.lines().enumerate() {
                if let Some((s, e)) = matcher.find_span(line) {
                    return ContentSearchOutcome::Matched(
                        format!("Satır {}", idx + 1),
                        make_snippet(line, s, e),
                    );
                }
            }
            ContentSearchOutcome::NoMatch
        }
        "pdf" => {
            let Ok(doc) = lopdf::Document::load(path) else {
                return ContentSearchOutcome::NoMatch;
            };
            let pages = doc.get_pages();
            let page_count = pages.len();
            let mut total_non_ws = 0usize;
            for pno in pages.keys().copied().take(80) {
                if let Ok(txt) = doc.extract_text(&[pno]) {
                    total_non_ws += txt.chars().filter(|c| !c.is_whitespace()).count();
                    if let Some((s, e)) = matcher.find_span(&txt) {
                        return ContentSearchOutcome::Matched(
                            format!("Sayfa {}", pno),
                            make_snippet(&txt, s, e),
                        );
                    }
                }
            }
            if page_count > 0 && total_non_ws < 20 {
                ContentSearchOutcome::ScannedPdfNoText
            } else {
                ContentSearchOutcome::NoMatch
            }
        }
        "docx" => {
            if let Ok(txt) = extract_docx_text(path, 250_000) {
                if let Some((s, e)) = matcher.find_span(&txt) {
                    return ContentSearchOutcome::Matched(
                        "Word belgesi".to_string(),
                        make_snippet(&txt, s, e),
                    );
                }
            }
            ContentSearchOutcome::NoMatch
        }
        "pptx" => {
            if let Ok(txt) = extract_pptx_text(path, 250_000) {
                if let Some((s, e)) = matcher.find_span(&txt) {
                    return ContentSearchOutcome::Matched("Sunum".to_string(), make_snippet(&txt, s, e));
                }
            }
            ContentSearchOutcome::NoMatch
        }
        "xlsx" | "xls" | "xlsm" | "xlsb" | "ods" => {
            let Ok(mut wb) = open_workbook_auto(path) else {
                return ContentSearchOutcome::NoMatch;
            };
            let sheet_names = wb.sheet_names().to_vec();
            for sname in sheet_names.into_iter().take(15) {
                if let Ok(range) = wb.worksheet_range(&sname) {
                    for (r_idx, row) in range.rows().take(3000).enumerate() {
                        let line = row
                            .iter()
                            .filter(|c| !c.is_empty())
                            .map(|c| c.to_string())
                            .collect::<Vec<_>>()
                            .join(" | ");
                        if !line.is_empty() {
                            if let Some((s, e)) = matcher.find_span(&line) {
                                return ContentSearchOutcome::Matched(
                                    format!("{} · Satır {}", sname, r_idx + 1),
                                    make_snippet(&line, s, e),
                                );
                            }
                        }
                    }
                }
            }
            ContentSearchOutcome::NoMatch
        }
        _ => ContentSearchOutcome::NoMatch,
    }
}

pub fn run_search<F>(
    params: SearchParams,
    cancel_flag: Arc<AtomicBool>,
    on_progress: F,
) -> Result<SearchResponse, String>
where
    F: Fn(usize, usize, &str),
{
    let t0 = Instant::now();
    let matcher_opt = Matcher::build(&params.query, params.use_regex, params.case_sensitive)?;
    let max_results = params.max_results.unwrap_or(500).clamp(1, 2000);
    let want_name = params.mode == "name" || params.mode == "both" || matcher_opt.is_none();
    let want_content = (params.mode == "content" || params.mode == "both") && matcher_opt.is_some();

    let ext_filter: Vec<String> = params
        .extensions
        .iter()
        .map(|e| e.trim().trim_start_matches('.').to_lowercase())
        .filter(|e| !e.is_empty())
        .collect();

    let cutoff_ms: Option<i64> = params.modified_days.map(|days| {
        let now_ms = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        now_ms - (days as i64 * 86_400_000)
    });

    let scanned = AtomicUsize::new(0);
    let skipped_cloud = AtomicUsize::new(0);
    let mut skipped_scanned_pdf_count = 0usize;
    let mut scanned_pdf_samples: Vec<String> = Vec::new();
    let mut items: Vec<SearchMatchItem> = Vec::new();
    let mut truncated = false;
    let mut cancelled = false;
    let mut last_emit = Instant::now();

    for root_str in &params.roots {
        if cancel_flag.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }
        if items.len() >= max_results {
            truncated = true;
            break;
        }
        let root_path = Path::new(root_str);
        if !root_path.is_dir() {
            continue;
        }

        let include_hidden = params.include_hidden;
        let walker = WalkDir::new(root_path)
            .follow_links(false)
            .skip_hidden(false)
            .process_read_dir(move |_depth, _path, _state, children| {
                children.retain(|res| match res {
                    Ok(ent) => {
                        let name = ent.file_name.to_string_lossy();
                        if ent.file_type.is_dir() && is_ignored_system_dir(&name) {
                            return false;
                        }
                        if !include_hidden && name.starts_with('.') {
                            return false;
                        }
                        true
                    }
                    Err(_) => false,
                });
            });

        for entry_res in walker {
            if cancel_flag.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }
            if items.len() >= max_results {
                truncated = true;
                break;
            }
            let entry = match entry_res {
                Ok(e) => e,
                Err(_) => continue,
            };
            if entry.depth == 0 {
                continue;
            }
            let path = entry.path();
            let meta = match fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(_) => continue,
            };
            let name = entry.file_name.to_string_lossy().to_string();
            if !params.include_hidden && is_hidden_entry(&name, &meta) {
                continue;
            }
            let is_dir = meta.is_dir();
            if want_content && !want_name && is_dir {
                continue;
            }
            let size = if is_dir { 0 } else { meta.len() };
            let ext = if is_dir {
                String::new()
            } else {
                path.extension()
                    .map(|e| e.to_string_lossy().to_lowercase())
                    .unwrap_or_default()
            };
            if !ext_filter.is_empty() && (is_dir || !ext_filter.contains(&ext)) {
                continue;
            }
            if !is_dir {
                if let Some(min_s) = params.min_size {
                    if size < min_s {
                        continue;
                    }
                }
                if let Some(max_s) = params.max_size {
                    if size > max_s {
                        continue;
                    }
                }
            }
            let mod_ms = modified_ms(&meta);
            if let Some(cut) = cutoff_ms {
                if mod_ms < cut {
                    continue;
                }
            }

            let cur_scanned = scanned.fetch_add(1, Ordering::Relaxed) + 1;
            if last_emit.elapsed() >= Duration::from_millis(120) {
                on_progress(cur_scanned, items.len(), &name);
                last_emit = Instant::now();
            }

            let cloud_only = !is_dir && is_cloud_placeholder_meta(&meta);
            let name_hit = match &matcher_opt {
                None => true,
                Some(m) => want_name && m.find_span(&name).is_some(),
            };

            let mut content_hit: Option<(String, String)> = None;
            if want_content && !is_dir {
                if cloud_only {
                    skipped_cloud.fetch_add(1, Ordering::Relaxed);
                } else if size <= MAX_CONTENT_SEARCH_BYTES {
                    if let Some(m) = &matcher_opt {
                        match search_document_content(&path, &ext, m) {
                            ContentSearchOutcome::Matched(loc, snip) => {
                                content_hit = Some((loc, snip));
                            }
                            ContentSearchOutcome::ScannedPdfNoText => {
                                skipped_scanned_pdf_count += 1;
                                if scanned_pdf_samples.len() < 25 {
                                    scanned_pdf_samples.push(path.to_string_lossy().to_string());
                                }
                            }
                            ContentSearchOutcome::NoMatch => {}
                        }
                    }
                }
            }

            let match_kind = match (matcher_opt.is_some(), name_hit, content_hit.is_some()) {
                (false, _, _) => "name",
                (true, true, true) => "both",
                (true, true, false) => "name",
                (true, false, true) => "content",
                (true, false, false) => continue,
            };

            let (match_location, snippet) = match content_hit {
                Some((loc, snip)) => (loc, snip),
                None => ("Dosya adı".to_string(), String::new()),
            };

            items.push(SearchMatchItem {
                path: path.to_string_lossy().to_string(),
                parent: path.parent().map(|pp| pp.to_string_lossy().to_string()).unwrap_or_default(),
                kind: classify_kind(&ext, is_dir).to_string(),
                name,
                is_dir,
                size,
                modified_ms: mod_ms,
                ext: if ext.is_empty() { String::new() } else { format!(".{}", ext) },
                cloud_only,
                match_kind: match_kind.to_string(),
                match_location,
                snippet,
            });
        }
    }

    let mut warnings = Vec::new();
    if skipped_scanned_pdf_count > 0 {
        warnings.push(format!(
            "{} PDF dosyasında gömülü metin katmanı bulunamadı (taranmış/OCR'sız); içerik araması bu dosyalarda yapılmadı.",
            skipped_scanned_pdf_count
        ));
    }

    Ok(SearchResponse {
        matched_count: items.len(),
        items,
        scanned_files: scanned.load(Ordering::Relaxed),
        skipped_cloud_count: skipped_cloud.load(Ordering::Relaxed),
        skipped_scanned_pdf_count,
        scanned_pdf_samples,
        warnings,
        elapsed_ms: t0.elapsed().as_millis() as u64,
        truncated,
        cancelled,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct IndexedEntry {
    path: String,
    parent: String,
    name: String,
    is_dir: bool,
    size: u64,
    modified_ms: i64,
    ext_no_dot: String,
    kind: String,
    cloud_only: bool,
    hidden: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedRootIndex {
    root_path: String,
    built_at_ms: i64,
    entries: Vec<IndexedEntry>,
}

pub struct SearchIndexState {
    inner: Arc<Mutex<HashMap<String, CachedRootIndex>>>,
}

impl Default for SearchIndexState {
    fn default() -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchIndexInfo {
    pub indexed_roots: usize,
    pub total_entries: usize,
    pub elapsed_ms: u64,
    pub roots: Vec<String>,
}

fn index_cache_path() -> Option<PathBuf> {
    dirs::data_local_dir().map(|d| d.join("FileStudio").join("search_index_v1.zip"))
}

fn save_index_to_disk(map: &HashMap<String, CachedRootIndex>) {
    let Some(path) = index_cache_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("zip.tmp");
    if let Ok(json_bytes) = serde_json::to_vec(map) {
        if let Ok(f) = File::create(&tmp) {
            let mut zw = ZipWriter::new(f);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            if zw.start_file("index.json", opts).is_ok() && zw.write_all(&json_bytes).is_ok() && zw.finish().is_ok() {
                let _ = fs::rename(&tmp, &path);
                return;
            }
        }
    }
    let _ = fs::remove_file(&tmp);
}

fn load_index_from_disk() -> HashMap<String, CachedRootIndex> {
    let Some(path) = index_cache_path() else {
        return HashMap::new();
    };
    let Ok(f) = File::open(&path) else {
        return HashMap::new();
    };
    let Ok(mut za) = ZipArchive::new(f) else {
        return HashMap::new();
    };
    let Ok(mut entry) = za.by_name("index.json") else {
        return HashMap::new();
    };
    let mut buf = Vec::new();
    if entry.read_to_end(&mut buf).is_err() {
        return HashMap::new();
    }
    serde_json::from_slice(&buf).unwrap_or_default()
}

impl SearchIndexState {
    pub fn load_or_default() -> Self {
        Self {
            inner: Arc::new(Mutex::new(load_index_from_disk())),
        }
    }
}

fn build_index_info(map: &HashMap<String, CachedRootIndex>, elapsed_ms: u64) -> SearchIndexInfo {
    let roots: Vec<String> = map.values().map(|v| v.root_path.clone()).collect();
    let total_entries: usize = map.values().map(|v| v.entries.len()).sum();
    SearchIndexInfo {
        indexed_roots: map.len(),
        total_entries,
        elapsed_ms,
        roots,
    }
}

fn normalize_root_key(root: &str) -> String {
    let p = PathBuf::from(root.trim());
    let abs = p
        .canonicalize()
        .map(|cp| {
            let s = cp.to_string_lossy().to_string();
            PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s))
        })
        .unwrap_or(p);
    normalize_for_compare(&abs)
}

#[tauri::command]
pub async fn build_search_index(
    app: AppHandle,
    cancel_state: State<'_, CancelState>,
    index_state: State<'_, SearchIndexState>,
    roots: Vec<String>,
) -> Result<SearchIndexInfo, String> {
    let flag = cancel_state.reset();
    let app_handle = app.clone();
    let map_arc = Arc::clone(&index_state.inner);

    tauri::async_runtime::spawn_blocking(move || {
        let t0 = Instant::now();
        let mut total_entries = 0usize;
        let mut last_emit = Instant::now();

        for root_str in roots {
            if flag.load(Ordering::Relaxed) {
                break;
            }
            let root_path = Path::new(root_str.trim());
            if !root_path.is_dir() {
                continue;
            }
            let clean_root = root_path
                .canonicalize()
                .map(|cp| {
                    let s = cp.to_string_lossy().to_string();
                    s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
                })
                .unwrap_or_else(|_| root_path.to_string_lossy().to_string());
            let key = normalize_root_key(&root_str);
            let mut entries = Vec::new();
            let walker = WalkDir::new(root_path)
                .follow_links(false)
                .skip_hidden(false)
                .process_read_dir(|_depth, _path, _state, children| {
                    children.retain(|res| match res {
                        Ok(ent) => {
                            let name = ent.file_name.to_string_lossy();
                            !(ent.file_type.is_dir() && is_ignored_system_dir(&name))
                        }
                        Err(_) => false,
                    });
                });

            for entry_res in walker {
                if flag.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(entry) = entry_res else { continue };
                if entry.depth == 0 {
                    continue;
                }
                let path = entry.path();
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                let name = entry.file_name.to_string_lossy().to_string();
                let hidden = is_hidden_entry(&name, &meta);
                let is_dir = meta.is_dir();
                let size = if is_dir { 0 } else { meta.len() };
                let ext_no_dot = if is_dir {
                    String::new()
                } else {
                    path.extension()
                        .map(|e| e.to_string_lossy().to_lowercase())
                        .unwrap_or_default()
                };
                let cloud_only = !is_dir && is_cloud_placeholder_meta(&meta);
                let mod_ms = modified_ms(&meta);

                entries.push(IndexedEntry {
                    path: path.to_string_lossy().to_string(),
                    parent: path.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
                    kind: classify_kind(&ext_no_dot, is_dir).to_string(),
                    name,
                    is_dir,
                    size,
                    modified_ms: mod_ms,
                    ext_no_dot,
                    cloud_only,
                    hidden,
                });

                total_entries += 1;
                if total_entries % 1000 == 0 && last_emit.elapsed() >= Duration::from_millis(120) {
                    let _ = app_handle.emit(
                        "task:progress",
                        ProgressEvent {
                            task: "search".to_string(),
                            scanned: total_entries,
                            matched: 0,
                            detail: entries.last().map(|e| e.name.clone()).unwrap_or_default(),
                        },
                    );
                    last_emit = Instant::now();
                }
            }

            if !flag.load(Ordering::Relaxed) {
                let now_ms = SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                let mut guard = map_arc.lock().unwrap();
                guard.insert(
                    key,
                    CachedRootIndex {
                        root_path: clean_root,
                        built_at_ms: now_ms,
                        entries,
                    },
                );
            }
        }

        let snapshot = {
            let guard = map_arc.lock().unwrap();
            guard.clone()
        };
        save_index_to_disk(&snapshot);
        Ok(build_index_info(&snapshot, t0.elapsed().as_millis() as u64))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn get_search_index_status(index_state: State<'_, SearchIndexState>) -> SearchIndexInfo {
    let guard = index_state.inner.lock().unwrap();
    build_index_info(&guard, 0)
}

#[tauri::command]
pub fn clear_search_index(index_state: State<'_, SearchIndexState>) -> Result<(), String> {
    {
        let mut guard = index_state.inner.lock().unwrap();
        guard.clear();
    }
    if let Some(p) = index_cache_path() {
        if p.exists() {
            let _ = fs::remove_file(p);
        }
    }
    Ok(())
}

fn search_indexed_entries(params: &SearchParams, map_arc: &Arc<Mutex<HashMap<String, CachedRootIndex>>>) -> Result<Option<SearchResponse>, String> {
    if params.mode != "name" || params.roots.is_empty() {
        return Ok(None);
    }
    let keys: Vec<String> = params.roots.iter().map(|r| normalize_root_key(r)).collect();
    let guard = map_arc.lock().unwrap();
    if !keys.iter().all(|k| guard.contains_key(k)) {
        return Ok(None);
    }

    let t0 = Instant::now();
    let matcher_opt = Matcher::build(&params.query, params.use_regex, params.case_sensitive)?;
    let max_results = params.max_results.unwrap_or(500).clamp(1, 2000);
    let ext_filter: Vec<String> = params
        .extensions
        .iter()
        .map(|e| e.trim().trim_start_matches('.').to_lowercase())
        .filter(|e| !e.is_empty())
        .collect();
    let cutoff_ms: Option<i64> = params.modified_days.map(|days| {
        let now_ms = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        now_ms - (days as i64 * 86_400_000)
    });

    let mut items = Vec::new();
    let mut scanned = 0usize;
    let mut truncated = false;

    'outer: for key in keys {
        if let Some(cached) = guard.get(&key) {
            for ent in &cached.entries {
                scanned += 1;
                if !params.include_hidden && ent.hidden {
                    continue;
                }
                if !ext_filter.is_empty() && (ent.is_dir || !ext_filter.contains(&ent.ext_no_dot)) {
                    continue;
                }
                if !ent.is_dir {
                    if let Some(min_s) = params.min_size {
                        if ent.size < min_s {
                            continue;
                        }
                    }
                    if let Some(max_s) = params.max_size {
                        if ent.size > max_s {
                            continue;
                        }
                    }
                }
                if let Some(cut) = cutoff_ms {
                    if ent.modified_ms < cut {
                        continue;
                    }
                }
                let hit = match &matcher_opt {
                    None => true,
                    Some(m) => m.find_span(&ent.name).is_some(),
                };
                if !hit {
                    continue;
                }
                items.push(SearchMatchItem {
                    path: ent.path.clone(),
                    name: ent.name.clone(),
                    parent: ent.parent.clone(),
                    is_dir: ent.is_dir,
                    size: ent.size,
                    modified_ms: ent.modified_ms,
                    ext: if ent.ext_no_dot.is_empty() {
                        String::new()
                    } else {
                        format!(".{}", ent.ext_no_dot)
                    },
                    kind: ent.kind.clone(),
                    cloud_only: ent.cloud_only,
                    match_kind: "name".to_string(),
                    match_location: "Hızlı İndeks".to_string(),
                    snippet: String::new(),
                });
                if items.len() >= max_results {
                    truncated = true;
                    break 'outer;
                }
            }
        }
    }

    Ok(Some(SearchResponse {
        matched_count: items.len(),
        items,
        scanned_files: scanned,
        skipped_cloud_count: 0,
        skipped_scanned_pdf_count: 0,
        scanned_pdf_samples: Vec::new(),
        warnings: Vec::new(),
        elapsed_ms: t0.elapsed().as_millis() as u64,
        truncated,
        cancelled: false,
    }))
}

#[tauri::command]
pub async fn search_files(
    app: AppHandle,
    cancel_state: State<'_, CancelState>,
    index_state: State<'_, SearchIndexState>,
    params: SearchParams,
) -> Result<SearchResponse, String> {
    if let Some(fast_res) = search_indexed_entries(&params, &index_state.inner)? {
        return Ok(fast_res);
    }
    let flag = cancel_state.reset();
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        run_search(params, flag, move |scanned, matched, detail| {
            let _ = app_handle.emit(
                "task:progress",
                ProgressEvent {
                    task: "search".to_string(),
                    scanned,
                    matched,
                    detail: detail.to_string(),
                },
            );
        })
    })
    .await
    .map_err(|e| e.to_string())?
}
