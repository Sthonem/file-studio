use crate::doc_ops::{extract_mail_searchable_text, format_calamine_cell};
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
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tauri::{AppHandle, Emitter, State};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchParams {
    pub roots: Vec<String>,
    pub query: String,
    pub mode: String, // "name" | "content" | "both"
    #[serde(default)]
    pub use_regex: bool,
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub min_size: Option<u64>,
    #[serde(default)]
    pub max_size: Option<u64>,
    #[serde(default)]
    pub modified_days: Option<u64>,
    #[serde(default)]
    pub include_hidden: bool,
    #[serde(default)]
    pub max_results: Option<usize>,
    #[serde(default)]
    pub max_pages_per_pdf: Option<usize>,
    #[serde(default)]
    pub max_sheets: Option<usize>,
    #[serde(default)]
    pub max_rows_per_sheet: Option<usize>,
    #[serde(default)]
    pub max_file_bytes: Option<u64>,
    #[serde(default)]
    pub max_plain_read_bytes: Option<usize>,
    #[serde(default)]
    pub time_budget_ms: Option<u64>,
    #[serde(default)]
    pub use_index: Option<bool>,
}

fn is_zero_usize(v: &usize) -> bool {
    *v == 0
}

fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchCoverage {
    #[serde(skip_serializing_if = "is_zero_usize")]
    pub files_seen: usize,
    #[serde(skip_serializing_if = "is_zero_usize")]
    pub files_content_searched: usize,
    #[serde(skip_serializing_if = "is_zero_usize")]
    pub files_unreadable: usize,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub files_unreadable_by_ext: BTreeMap<String, usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files_unreadable_samples: Vec<String>,
    #[serde(skip_serializing_if = "is_zero_usize")]
    pub skipped_too_large: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skipped_too_large_samples: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub skipped_unsupported_type: BTreeMap<String, usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pdf_engine: Option<String>,
    #[serde(skip_serializing_if = "is_zero_usize")]
    pub pdf_pages_searched: usize,
    #[serde(skip_serializing_if = "is_zero_usize")]
    pub pdf_pages_no_text: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pdf_pages_no_text_samples: Vec<String>,
    #[serde(skip_serializing_if = "is_zero_usize")]
    pub pdf_pages_beyond_limit: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pdf_pages_beyond_limit_samples: Vec<String>,
    #[serde(skip_serializing_if = "is_zero_usize")]
    pub sheets_searched: usize,
    #[serde(skip_serializing_if = "is_zero_usize")]
    pub sheets_beyond_limit: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sheets_beyond_limit_samples: Vec<String>,
    #[serde(skip_serializing_if = "is_zero_usize")]
    pub sheets_row_truncated: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sheets_row_truncated_samples: Vec<String>,
    #[serde(skip_serializing_if = "is_zero_usize")]
    pub plain_bytes_truncated: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub plain_bytes_truncated_samples: Vec<String>,
    #[serde(skip_serializing_if = "is_zero_usize")]
    pub skipped_cloud: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skipped_cloud_samples: Vec<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub used_name_index: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index_note: Option<String>,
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
    pub incomplete: bool,
    pub coverage: SearchCoverage,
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

pub fn fold_tr_with_byte_map(s: &str) -> (String, Vec<usize>) {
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

pub fn normalize_tr_regex(pat: &str) -> String {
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

pub enum SearchMatcher {
    Literal { raw: String, lower: String, case_sensitive: bool },
    Regex(Regex),
}

impl SearchMatcher {
    pub fn build(query: &str, use_regex: bool, case_sensitive: bool) -> Result<Option<Self>, String> {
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
            Ok(Some(SearchMatcher::Regex(re)))
        } else {
            Ok(Some(SearchMatcher::Literal {
                raw: q.to_string(),
                lower: fold_tr_case(q),
                case_sensitive,
            }))
        }
    }

    pub fn find_span(&self, haystack: &str) -> Option<(usize, usize)> {
        match self {
            SearchMatcher::Regex(re) => re.find(haystack).map(|m| (m.start(), m.end())),
            SearchMatcher::Literal {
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

#[derive(Default)]
struct ContentSearchResult {
    hit: Option<(String, String)>,
    content_searched: bool,
    unreadable_ext: Option<String>,
    unsupported_ext: Option<String>,
    pdf_engine: Option<&'static str>,
    pdf_pages_searched: usize,
    pdf_pages_no_text: usize,
    pdf_pages_beyond_limit: usize,
    scanned_pdf_no_text: bool,
    sheets_searched: usize,
    sheets_beyond_limit: usize,
    sheets_row_truncated: bool,
    plain_bytes_truncated: bool,
}

pub(crate) fn make_snippet(text: &str, start: usize, end: usize) -> String {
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

fn push_cov_sample(samples: &mut Vec<String>, path_str: &str) {
    if samples.len() < 3 && !samples.iter().any(|s| s == path_str) {
        samples.push(path_str.to_string());
    }
}

fn rel_for_roots(path: &Path, roots: &[PathBuf]) -> String {
    for r in roots {
        if let Ok(rel) = path.strip_prefix(r) {
            let s = rel.to_string_lossy().replace('\\', "/");
            if !s.is_empty() {
                return s;
            }
        }
    }
    path.to_string_lossy().to_string()
}

fn fmt_ext_key(ext: &str) -> String {
    if ext.is_empty() {
        "(uzantısız)".to_string()
    } else {
        format!(".{}", ext)
    }
}

fn search_document_content(
    path: &Path,
    ext_no_dot: &str,
    matcher: &SearchMatcher,
    params: &SearchParams,
) -> ContentSearchResult {
    let mut out = ContentSearchResult::default();
    match ext_no_dot {
        "txt" | "md" | "json" | "csv" | "tsv" | "xml" | "html" | "htm" | "log" | "yml"
        | "yaml" | "toml" | "ini" | "cfg" | "py" | "ts" | "tsx" | "js" | "jsx" | "rs" | "css"
        | "sql" | "sh" | "ps1" => {
            let Ok(f) = File::open(path) else {
                out.unreadable_ext = Some(fmt_ext_key(ext_no_dot));
                return out;
            };
            let mut reader = BufReader::new(f);
            let mut line_buf = Vec::new();
            let mut bytes_read = 0usize;
            let mut line_no = 0usize;
            loop {
                line_buf.clear();
                match reader.read_until(b'\n', &mut line_buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Some(limit) = params.max_plain_read_bytes {
                            if bytes_read >= limit {
                                out.plain_bytes_truncated = true;
                                break;
                            }
                            if bytes_read + n > limit {
                                line_buf.truncate(limit - bytes_read);
                                out.plain_bytes_truncated = true;
                            }
                        }
                        bytes_read += n;
                        line_no += 1;
                        let line = String::from_utf8_lossy(&line_buf);
                        let line_clean = line.trim_end_matches(['\r', '\n']);
                        if let Some((s, e)) = matcher.find_span(line_clean) {
                            out.content_searched = true;
                            out.hit = Some((format!("Satır {}", line_no), make_snippet(line_clean, s, e)));
                            return out;
                        }
                    }
                    Err(_) => {
                        if line_no == 0 {
                            out.unreadable_ext = Some(fmt_ext_key(ext_no_dot));
                            return out;
                        }
                        break;
                    }
                }
            }
            out.content_searched = true;
            out
        }
        "msg" | "eml" => {
            match extract_mail_searchable_text(path, ext_no_dot) {
                Ok(txt) => {
                    out.content_searched = true;
                    for (idx, line) in txt.lines().enumerate() {
                        if let Some((s, e)) = matcher.find_span(line) {
                            let loc = if idx <= 5 {
                                "E-posta başlığı".to_string()
                            } else {
                                format!("Satır {}", idx + 1)
                            };
                            out.hit = Some((loc, make_snippet(line, s, e)));
                            return out;
                        }
                    }
                    out
                }
                Err(_) => {
                    out.unreadable_ext = Some(fmt_ext_key(ext_no_dot));
                    out
                }
            }
        }
        "pdf" => {
            let mut total_non_ws = 0usize;
            let mut hit: Option<(String, String)> = None;
            let mut pages_no_text = 0usize;
            let walk_res = crate::pdf_reader::extract_pdf_pages(
                path,
                None,
                params.max_pages_per_pdf,
                |pno, txt| {
                    let non_ws = txt.chars().filter(|c| !c.is_whitespace()).count();
                    total_non_ws += non_ws;
                    if non_ws < 10 {
                        pages_no_text += 1;
                    }
                    if hit.is_none() {
                        if let Some((s, e)) = matcher.find_span(&txt) {
                            hit = Some((format!("Sayfa {}", pno), make_snippet(&txt, s, e)));
                            return false;
                        }
                    }
                    true
                },
            );
            match walk_res {
                Ok(summary) => {
                    out.content_searched = true;
                    out.pdf_engine = Some(summary.backend);
                    out.pdf_pages_searched = summary.pages_visited;
                    out.pdf_pages_no_text = pages_no_text;
                    out.pdf_pages_beyond_limit = summary.pages_beyond_limit;
                    out.hit = hit;
                    if summary.total_pages > 0 && out.hit.is_none() && total_non_ws < 20 {
                        out.scanned_pdf_no_text = true;
                    }
                    out
                }
                Err(_) => {
                    out.unreadable_ext = Some(".pdf".to_string());
                    out
                }
            }
        }
        "docx" => {
            match extract_docx_text(path, 2_000_000) {
                Ok(txt) => {
                    out.content_searched = true;
                    if let Some((s, e)) = matcher.find_span(&txt) {
                        out.hit = Some(("Word belgesi".to_string(), make_snippet(&txt, s, e)));
                    }
                    out
                }
                Err(_) => {
                    out.unreadable_ext = Some(".docx".to_string());
                    out
                }
            }
        }
        "pptx" => {
            match extract_pptx_text(path, 2_000_000) {
                Ok(txt) => {
                    out.content_searched = true;
                    if let Some((s, e)) = matcher.find_span(&txt) {
                        out.hit = Some(("Sunum".to_string(), make_snippet(&txt, s, e)));
                    }
                    out
                }
                Err(_) => {
                    out.unreadable_ext = Some(".pptx".to_string());
                    out
                }
            }
        }
        "xlsx" | "xlsm" => {
            if let Ok(st) = crate::xlsx_stream::stream_xlsx_search_first(
                path,
                matcher,
                params.max_sheets,
                params.max_rows_per_sheet,
            ) {
                out.content_searched = true;
                out.sheets_searched = st.sheets_searched;
                out.sheets_beyond_limit = st.sheets_beyond_limit;
                out.sheets_row_truncated = st.sheets_row_truncated;
                out.hit = st.hit;
                return out;
            }
            let _guard = crate::xlsx_stream::CALAMINE_EXCEL_LOCK.lock().ok();
            let Ok(mut wb) = open_workbook_auto(path) else {
                out.unreadable_ext = Some(fmt_ext_key(ext_no_dot));
                return out;
            };
            out.content_searched = true;
            let sheet_names = wb.sheet_names().to_vec();
            let take_sheets = params.max_sheets.unwrap_or(sheet_names.len());
            if sheet_names.len() > take_sheets {
                out.sheets_beyond_limit = sheet_names.len() - take_sheets;
            }
            for sname in sheet_names.into_iter().take(take_sheets) {
                out.sheets_searched += 1;
                if let Ok(range) = wb.worksheet_range(&sname) {
                    let total_rows = range.height();
                    let take_rows = params.max_rows_per_sheet.unwrap_or(total_rows);
                    if total_rows > take_rows {
                        out.sheets_row_truncated = true;
                    }
                    if out.hit.is_some() {
                        continue;
                    }
                    for (r_idx, row) in range.rows().take(take_rows).enumerate() {
                        let line = row
                            .iter()
                            .filter(|c| !c.is_empty())
                            .map(format_calamine_cell)
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join(" | ");
                        if !line.is_empty() {
                            if let Some((s, e)) = matcher.find_span(&line) {
                                out.hit = Some((
                                    format!("{} · Satır {}", sname, r_idx + 1),
                                    make_snippet(&line, s, e),
                                ));
                                break;
                            }
                        }
                    }
                }
            }
            out
        }
        "xls" | "xlsb" | "ods" => {
            let _guard = crate::xlsx_stream::CALAMINE_EXCEL_LOCK.lock().ok();
            let Ok(mut wb) = open_workbook_auto(path) else {
                out.unreadable_ext = Some(fmt_ext_key(ext_no_dot));
                return out;
            };
            out.content_searched = true;
            let sheet_names = wb.sheet_names().to_vec();
            let take_sheets = params.max_sheets.unwrap_or(sheet_names.len());
            if sheet_names.len() > take_sheets {
                out.sheets_beyond_limit = sheet_names.len() - take_sheets;
            }
            for sname in sheet_names.into_iter().take(take_sheets) {
                out.sheets_searched += 1;
                if let Ok(range) = wb.worksheet_range(&sname) {
                    let total_rows = range.height();
                    let take_rows = params.max_rows_per_sheet.unwrap_or(total_rows);
                    if total_rows > take_rows {
                        out.sheets_row_truncated = true;
                    }
                    if out.hit.is_some() {
                        continue;
                    }
                    for (r_idx, row) in range.rows().take(take_rows).enumerate() {
                        let line = row
                            .iter()
                            .filter(|c| !c.is_empty())
                            .map(format_calamine_cell)
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join(" | ");
                        if !line.is_empty() {
                            if let Some((s, e)) = matcher.find_span(&line) {
                                out.hit = Some((
                                    format!("{} · Satır {}", sname, r_idx + 1),
                                    make_snippet(&line, s, e),
                                ));
                                break;
                            }
                        }
                    }
                }
            }
            out
        }
        other => {
            out.unsupported_ext = Some(fmt_ext_key(other));
            out
        }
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
    let matcher_opt = SearchMatcher::build(&params.query, params.use_regex, params.case_sensitive)?;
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
    let mut coverage = SearchCoverage::default();
    let mut items: Vec<SearchMatchItem> = Vec::new();
    let mut truncated = false;
    let mut cancelled = false;
    let mut incomplete = false;
    let mut last_emit = Instant::now();
    let root_paths: Vec<PathBuf> = params.roots.iter().map(PathBuf::from).collect();

    'roots_loop: for root_str in &params.roots {
        if cancel_flag.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }
        if let Some(budget) = params.time_budget_ms {
            if t0.elapsed().as_millis() as u64 >= budget {
                incomplete = true;
                break;
            }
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
                break 'roots_loop;
            }
            if let Some(budget) = params.time_budget_ms {
                if t0.elapsed().as_millis() as u64 >= budget {
                    incomplete = true;
                    break 'roots_loop;
                }
            }
            if items.len() >= max_results {
                truncated = true;
                break 'roots_loop;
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
            if !is_dir {
                coverage.files_seen += 1;
            }
            if last_emit.elapsed() >= Duration::from_millis(120) {
                on_progress(cur_scanned, items.len(), &name);
                last_emit = Instant::now();
            }

            let path_str = path.to_string_lossy().to_string();
            let sample_str = rel_for_roots(&path, &root_paths);
            let cloud_only = !is_dir && is_cloud_placeholder_meta(&meta);
            let name_hit = match &matcher_opt {
                None => true,
                Some(m) => want_name && m.find_span(&name).is_some(),
            };

            let mut content_hit: Option<(String, String)> = None;
            if want_content && !is_dir {
                if cloud_only {
                    skipped_cloud.fetch_add(1, Ordering::Relaxed);
                    coverage.skipped_cloud += 1;
                    push_cov_sample(&mut coverage.skipped_cloud_samples, &sample_str);
                } else if params.max_file_bytes.map(|lim| size > lim).unwrap_or(false) {
                    coverage.skipped_too_large += 1;
                    push_cov_sample(&mut coverage.skipped_too_large_samples, &sample_str);
                } else if let Some(m) = &matcher_opt {
                    let cs = search_document_content(&path, &ext, m, &params);
                    if cs.content_searched {
                        coverage.files_content_searched += 1;
                    }
                    if let Some(bad_ext) = cs.unreadable_ext {
                        coverage.files_unreadable += 1;
                        *coverage.files_unreadable_by_ext.entry(bad_ext).or_insert(0) += 1;
                        push_cov_sample(&mut coverage.files_unreadable_samples, &sample_str);
                    }
                    if let Some(uext) = cs.unsupported_ext {
                        *coverage.skipped_unsupported_type.entry(uext).or_insert(0) += 1;
                    }
                    if let Some(eng) = cs.pdf_engine {
                        coverage.pdf_engine = Some(eng.to_string());
                    }
                    coverage.pdf_pages_searched += cs.pdf_pages_searched;
                    if cs.pdf_pages_no_text > 0 {
                        coverage.pdf_pages_no_text += cs.pdf_pages_no_text;
                        push_cov_sample(&mut coverage.pdf_pages_no_text_samples, &sample_str);
                    }
                    if cs.pdf_pages_beyond_limit > 0 {
                        coverage.pdf_pages_beyond_limit += cs.pdf_pages_beyond_limit;
                        push_cov_sample(&mut coverage.pdf_pages_beyond_limit_samples, &sample_str);
                    }
                    coverage.sheets_searched += cs.sheets_searched;
                    if cs.sheets_beyond_limit > 0 {
                        coverage.sheets_beyond_limit += cs.sheets_beyond_limit;
                        push_cov_sample(&mut coverage.sheets_beyond_limit_samples, &sample_str);
                    }
                    if cs.sheets_row_truncated {
                        coverage.sheets_row_truncated += 1;
                        push_cov_sample(&mut coverage.sheets_row_truncated_samples, &sample_str);
                    }
                    if cs.plain_bytes_truncated {
                        coverage.plain_bytes_truncated += 1;
                        push_cov_sample(&mut coverage.plain_bytes_truncated_samples, &sample_str);
                    }
                    if cs.scanned_pdf_no_text {
                        skipped_scanned_pdf_count += 1;
                        if scanned_pdf_samples.len() < 25 {
                            scanned_pdf_samples.push(path_str.clone());
                        }
                    }
                    content_hit = cs.hit;
                }
            } else if want_name && cloud_only {
                skipped_cloud.fetch_add(1, Ordering::Relaxed);
                coverage.skipped_cloud += 1;
                push_cov_sample(&mut coverage.skipped_cloud_samples, &sample_str);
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
                path: path_str,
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
    let pdf_is_pdfium = coverage.pdf_engine.as_deref().unwrap_or_else(|| crate::pdf_reader::pdf_backend_name()) == "pdfium";
    if coverage.files_unreadable > 0 {
        warnings.push(format!(
            "{} dosya okunamadı veya bozuk olduğu için içerik aramasına girmedi.",
            coverage.files_unreadable
        ));
    }
    if skipped_scanned_pdf_count > 0 {
        let msg = if pdf_is_pdfium {
            format!(
                "{} PDF dosyasında gömülü metin katmanı bulunamadı (taranmış/OCR'sız); içerik araması bu dosyalarda yapılmadı.",
                skipped_scanned_pdf_count
            )
        } else {
            format!(
                "{} PDF dosyasından metin çıkarılamadı (taranmış olabilir veya PDFium yüklü değil).",
                skipped_scanned_pdf_count
            )
        };
        warnings.push(msg);
    } else if coverage.pdf_pages_no_text > 0 {
        let msg = if pdf_is_pdfium {
            format!(
                "{} PDF sayfasında gömülü metin katmanı bulunamadı (taranmış/OCR'sız).",
                coverage.pdf_pages_no_text
            )
        } else {
            format!(
                "{} PDF sayfasından metin çıkarılamadı (taranmış olabilir veya PDFium yüklü değil).",
                coverage.pdf_pages_no_text
            )
        };
        warnings.push(msg);
    }
    if coverage.skipped_too_large > 0 {
        warnings.push(format!(
            "{} dosya boyut sınırı (maxFileBytes) nedeniyle içerik aramasına girmedi.",
            coverage.skipped_too_large
        ));
    }
    if coverage.pdf_pages_beyond_limit > 0 {
        warnings.push(format!(
            "{} PDF sayfası maxPagesPerPdf sınırı nedeniyle taranmadı.",
            coverage.pdf_pages_beyond_limit
        ));
    }
    if coverage.sheets_beyond_limit > 0 || coverage.sheets_row_truncated > 0 {
        warnings.push(format!(
            "Excel sınırı uygulandı: {} sekme atlandı, {} dosyada satır sınırı aşıldı.",
            coverage.sheets_beyond_limit, coverage.sheets_row_truncated
        ));
    }
    if coverage.plain_bytes_truncated > 0 {
        warnings.push(format!(
            "{} düz metin dosyası maxPlainReadBytes sınırında kesildi.",
            coverage.plain_bytes_truncated
        ));
    }
    if incomplete {
        warnings.push("Zaman bütçesi (timeBudgetMs) dolduğu için tarama kısmi sonuçlarla sonlandırıldı.".to_string());
    }
    if params.mode == "name" && params.use_index != Some(false) && !coverage.used_name_index {
        coverage.index_note = Some("Ad dizini bulunamadı; canlı dosya taraması yapıldı.".to_string());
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
        incomplete,
        coverage,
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

#[derive(Debug)]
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

pub(crate) fn resolve_index_cache_path(custom_dir: Option<&str>) -> Option<PathBuf> {
    if let Some(raw) = custom_dir {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed).join("search_index_v1.zip"));
        }
    }
    dirs::data_local_dir().map(|d| d.join("FileStudio").join("search_index_v1.zip"))
}

fn index_cache_path() -> Option<PathBuf> {
    let env_val = std::env::var("FILE_STUDIO_DATA_DIR").ok();
    resolve_index_cache_path(env_val.as_deref())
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

pub fn build_search_index_into_state(
    roots: Vec<String>,
    index_state: &SearchIndexState,
) -> Result<SearchIndexInfo, String> {
    let valid_roots: Vec<String> = roots
        .into_iter()
        .map(|s| s.trim().trim_matches('"').to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if valid_roots.is_empty() {
        return Err("En az bir klasör kökü verilmelidir (--build-index <kök>).".to_string());
    }
    let t0 = Instant::now();
    for root_str in valid_roots {
        let root_path = Path::new(&root_str);
        if !root_path.is_dir() {
            return Err(format!("Klasör bulunamadı: {}", root_str));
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
                parent: path
                    .parent()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default(),
                kind: classify_kind(&ext_no_dot, is_dir).to_string(),
                name,
                is_dir,
                size,
                modified_ms: mod_ms,
                ext_no_dot,
                cloud_only,
                hidden,
            });
        }

        let now_ms = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let mut guard = index_state.inner.lock().unwrap();
        guard.insert(
            key,
            CachedRootIndex {
                root_path: clean_root,
                built_at_ms: now_ms,
                entries,
            },
        );
    }

    let snapshot = {
        let guard = index_state.inner.lock().unwrap();
        guard.clone()
    };
    save_index_to_disk(&snapshot);
    Ok(build_index_info(&snapshot, t0.elapsed().as_millis() as u64))
}

pub fn build_search_index_cli(roots: Vec<String>) -> Result<SearchIndexInfo, String> {
    let state = SearchIndexState::load_or_default();
    build_search_index_into_state(roots, &state)
}

fn norm_path_prefix_match(norm_candidate: &str, norm_root: &str) -> bool {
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

pub fn try_search_name_index(
    params: &SearchParams,
    index_state: &SearchIndexState,
) -> Result<Option<SearchResponse>, String> {
    search_indexed_entries(params, &index_state.inner)
}

fn search_indexed_entries(params: &SearchParams, map_arc: &Arc<Mutex<HashMap<String, CachedRootIndex>>>) -> Result<Option<SearchResponse>, String> {
    if params.use_index == Some(false) || params.mode != "name" || params.roots.is_empty() {
        return Ok(None);
    }
    let req_keys: Vec<String> = params.roots.iter().map(|r| normalize_root_key(r)).collect();
    let guard = map_arc.lock().unwrap();
    if guard.is_empty() {
        return Ok(None);
    }

    let mut resolved_pairs: Vec<(String, String)> = Vec::with_capacity(req_keys.len());
    for rk in &req_keys {
        if guard.contains_key(rk) {
            resolved_pairs.push((rk.clone(), rk.clone()));
            continue;
        }
        // Check if requested root is a subfolder of a cached root
        let parent_match = guard
            .keys()
            .filter(|ck| norm_path_prefix_match(rk, ck))
            .max_by_key(|ck| ck.len())
            .cloned();
        if let Some(ck) = parent_match {
            resolved_pairs.push((ck, rk.clone()));
        } else {
            return Ok(None);
        }
    }

    let t0 = Instant::now();
    let matcher_opt = SearchMatcher::build(&params.query, params.use_regex, params.case_sensitive)?;
    let max_results = params.max_results.unwrap_or(500).clamp(1, 2000);
    let ext_filter: Vec<String> = params
        .extensions
        .iter()
        .map(|e| e.trim().trim_start_matches('.').to_lowercase())
        .filter(|e| !e.is_empty())
        .collect();
    let now_ms = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let cutoff_ms: Option<i64> = params.modified_days.map(|days| now_ms - (days as i64 * 86_400_000));

    let mut items = Vec::new();
    let mut scanned = 0usize;
    let mut truncated = false;
    let mut oldest_age_mins = 0i64;

    'outer: for (cache_key, filter_prefix) in resolved_pairs {
        if let Some(cached) = guard.get(&cache_key) {
            let age_mins = ((now_ms - cached.built_at_ms).max(0)) / 60_000;
            oldest_age_mins = oldest_age_mins.max(age_mins);
            let is_sub = cache_key != filter_prefix;
            for ent in &cached.entries {
                if is_sub {
                    let ent_norm = normalize_for_compare(Path::new(&ent.path));
                    if !norm_path_prefix_match(&ent_norm, &filter_prefix) {
                        continue;
                    }
                }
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

    let mut coverage = SearchCoverage::default();
    coverage.files_seen = scanned;
    coverage.used_name_index = true;
    coverage.index_note = Some(format!(
        "Kayıtlı ad dizini kullanıldı (yaş: {} dk). Güncel disk taraması için useIndex=false geçebilirsiniz.",
        oldest_age_mins
    ));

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
        incomplete: false,
        coverage,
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
