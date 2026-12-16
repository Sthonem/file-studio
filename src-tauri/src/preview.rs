use crate::fs_utils::{is_cloud_placeholder_meta, modified_ms};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use calamine::{open_workbook_auto, DataType, Reader as CalamineReader};
use flate2::read::GzDecoder;
use quick_xml::events::Event;
use quick_xml::Reader as XmlReader;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sevenz_rust::{Password as SevenZPassword, SevenZReader};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

const MAX_IMAGE_BYTES: u64 = 20 * 1024 * 1024;
const MAX_PDF_BASE64_BYTES: u64 = 25 * 1024 * 1024;
const MAX_TEXT_PREVIEW_BYTES: usize = 256 * 1024;
const MAX_EXCEL_ROWS: usize = 120;
const MAX_EXCEL_COLS: usize = 24;
const MAX_ZIP_ENTRIES: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveEntryItem {
    pub name: String,
    pub size: u64,
    pub compressed_size: u64,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickLookPreview {
    pub path: String,
    pub name: String,
    pub ext: String,
    pub size: u64,
    pub modified_ms: i64,
    pub preview_kind: String,
    pub cloud_only: bool,
    pub data_url: Option<String>,
    pub pdf_base64: Option<String>,
    pub text: Option<String>,
    pub truncated: bool,
    pub line_count: Option<usize>,
    pub page_count: Option<usize>,
    pub sheets: Vec<String>,
    pub active_sheet: Option<String>,
    pub table_rows: Vec<Vec<String>>,
    pub archive_entries: Vec<ArchiveEntryItem>,
    pub archive_total_count: Option<usize>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileHashResult {
    pub path: String,
    pub blake3: String,
    pub size: u64,
}

pub fn extract_docx_text(path: &Path, max_chars: usize) -> Result<String, String> {
    let f = File::open(path).map_err(|e| e.to_string())?;
    let mut archive = ZipArchive::new(f).map_err(|e| e.to_string())?;
    let mut doc_xml = archive.by_name("word/document.xml").map_err(|e| e.to_string())?;
    let mut xml_bytes = Vec::new();
    doc_xml.read_to_end(&mut xml_bytes).map_err(|e| e.to_string())?;
    Ok(parse_xml_text_nodes(&xml_bytes, "w:p", max_chars))
}

pub fn extract_pptx_text(path: &Path, max_chars: usize) -> Result<String, String> {
    let f = File::open(path).map_err(|e| e.to_string())?;
    let mut archive = ZipArchive::new(f).map_err(|e| e.to_string())?;
    let mut slide_names: Vec<String> = (0..archive.len())
        .filter_map(|i| {
            let entry = archive.by_index(i).ok()?;
            let name = entry.name().to_string();
            if name.starts_with("ppt/slides/slide") && name.ends_with(".xml") {
                Some(name)
            } else {
                None
            }
        })
        .collect();
    slide_names.sort_by(|a, b| crate::fs_utils::natural_cmp(a, b));

    let mut out = String::new();
    for (idx, sname) in slide_names.iter().enumerate() {
        if out.len() >= max_chars {
            break;
        }
        if let Ok(mut sf) = archive.by_name(sname) {
            let mut xml_bytes = Vec::new();
            if sf.read_to_end(&mut xml_bytes).is_ok() {
                let txt = parse_xml_text_nodes(&xml_bytes, "a:p", max_chars.saturating_sub(out.len()));
                if !txt.trim().is_empty() {
                    if !out.is_empty() {
                        out.push_str("\n\n");
                    }
                    out.push_str(&format!("--- Slide {} ---\n{}", idx + 1, txt.trim()));
                }
            }
        }
    }
    Ok(out)
}

fn parse_xml_text_nodes(xml_bytes: &[u8], para_tag: &str, max_chars: usize) -> String {
    let mut reader = XmlReader::from_reader(xml_bytes);
    reader.config_mut().trim_text(false);
    let mut out = String::new();
    let mut buf = Vec::new();
    loop {
        if out.len() >= max_chars {
            break;
        }
        match reader.read_event_into(&mut buf) {
            Ok(Event::Text(e)) => {
                if let Ok(t) = e.unescape() {
                    let s = t.as_ref();
                    if !s.is_empty() {
                        out.push_str(s);
                    }
                }
            }
            Ok(Event::End(e)) => {
                let qn = e.name();
                let local = String::from_utf8_lossy(qn.as_ref());
                if local.ends_with(para_tag) || local.ends_with(":p") || local == "p" {
                    if !out.ends_with('\n') && !out.is_empty() {
                        out.push('\n');
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    if out.len() > max_chars {
        let mut cut = max_chars;
        while cut > 0 && !out.is_char_boundary(cut) {
            cut -= 1;
        }
        out.truncate(cut);
    }
    out
}

pub fn extract_pdf_text_snippet(path: &Path, max_pages: usize, max_chars: usize) -> Result<(usize, String), String> {
    let doc = lopdf::Document::load(path).map_err(|e| e.to_string())?;
    let pages = doc.get_pages();
    let total_pages = pages.len();
    let page_nums: Vec<u32> = pages.keys().copied().take(max_pages).collect();
    let mut out = String::new();
    for pno in page_nums {
        if out.len() >= max_chars {
            break;
        }
        if let Ok(txt) = doc.extract_text(&[pno]) {
            let trimmed = txt.trim();
            if !trimmed.is_empty() {
                if !out.is_empty() {
                    out.push_str("\n\n");
                }
                out.push_str(&format!("[Sayfa {}]\n{}", pno, trimmed));
            }
        }
    }
    if out.len() > max_chars {
        let mut cut = max_chars;
        while cut > 0 && !out.is_char_boundary(cut) {
            cut -= 1;
        }
        out.truncate(cut);
    }
    Ok((total_pages, out))
}

#[tauri::command]
pub fn inspect_file_preview(
    path: String,
    allow_cloud_download: bool,
    sheet_name: Option<String>,
) -> Result<QuickLookPreview, String> {
    let p = Path::new(&path);
    let meta = fs::symlink_metadata(p).map_err(|e| format!("Dosya okunamadı: {}", e))?;
    if meta.is_dir() {
        return Err("Önizleme için bir dosya seçin.".to_string());
    }

    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.clone());
    let ext = p
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
        .unwrap_or_default();
    let size = meta.len();
    let mod_ms = modified_ms(&meta);
    let cloud_only = is_cloud_placeholder_meta(&meta);

    let mut preview = QuickLookPreview {
        path: path.clone(),
        name,
        ext: ext.clone(),
        size,
        modified_ms: mod_ms,
        preview_kind: "binary".to_string(),
        cloud_only,
        data_url: None,
        pdf_base64: None,
        text: None,
        truncated: false,
        line_count: None,
        page_count: None,
        sheets: Vec::new(),
        active_sheet: None,
        table_rows: Vec::new(),
        archive_entries: Vec::new(),
        archive_total_count: None,
        note: None,
    };

    if cloud_only && !allow_cloud_download {
        preview.preview_kind = "cloud_placeholder".to_string();
        preview.note = Some("OneDrive bulut dosyası — indirmemek için önizleme durduruldu.".to_string());
        return Ok(preview);
    }

    let ext_no_dot = ext.trim_start_matches('.');
    match ext_no_dot {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg" | "ico" => {
            if size > MAX_IMAGE_BYTES {
                preview.note = Some("Görsel 20 MB sınırından büyük.".to_string());
                return Ok(preview);
            }
            let bytes = fs::read(p).map_err(|e| e.to_string())?;
            let mime = match ext_no_dot {
                "jpg" | "jpeg" => "image/jpeg",
                "webp" => "image/webp",
                "gif" => "image/gif",
                "bmp" => "image/bmp",
                "svg" => "image/svg+xml",
                "ico" => "image/x-icon",
                _ => "image/png",
            };
            preview.preview_kind = "image".to_string();
            preview.data_url = Some(format!("data:{};base64,{}", mime, BASE64.encode(&bytes)));
            Ok(preview)
        }
        "pdf" => {
            preview.preview_kind = "pdf".to_string();
            if let Ok((pc, snippet)) = extract_pdf_text_snippet(p, 5, 16_000) {
                preview.page_count = Some(pc);
                if !snippet.trim().is_empty() {
                    preview.text = Some(snippet);
                }
            }
            if size <= MAX_PDF_BASE64_BYTES {
                if let Ok(bytes) = fs::read(p) {
                    preview.pdf_base64 = Some(BASE64.encode(&bytes));
                }
            } else {
                preview.truncated = true;
                preview.note = Some("PDF 25 MB'tan büyük olduğu için yalnız metin özeti yüklendi.".to_string());
            }
            Ok(preview)
        }
        "xlsx" | "xls" | "xlsm" | "xlsb" | "ods" => {
            let mut wb = open_workbook_auto(p).map_err(|e| format!("Excel okunamadı: {}", e))?;
            let sheets = wb.sheet_names().to_vec();
            let target = sheet_name
                .filter(|s| sheets.iter().any(|x| x == s))
                .or_else(|| sheets.first().cloned());
            preview.preview_kind = "excel".to_string();
            preview.sheets = sheets;
            preview.active_sheet = target.clone();
            if let Some(sname) = target {
                if let Ok(range) = wb.worksheet_range(&sname) {
                    let total_rows = range.height();
                    preview.truncated = total_rows > MAX_EXCEL_ROWS;
                    preview.line_count = Some(total_rows);
                    for row in range.rows().take(MAX_EXCEL_ROWS) {
                        let r_vec: Vec<String> = row
                            .iter()
                            .take(MAX_EXCEL_COLS)
                            .map(|cell| {
                                if cell.is_empty() {
                                    String::new()
                                } else {
                                    cell.to_string()
                                }
                            })
                            .collect();
                        preview.table_rows.push(r_vec);
                    }
                }
            }
            Ok(preview)
        }
        "docx" => {
            let txt = extract_docx_text(p, 120_000).map_err(|e| format!("Word okunamadı: {}", e))?;
            preview.preview_kind = "text".to_string();
            preview.line_count = Some(txt.lines().count());
            preview.text = Some(txt);
            Ok(preview)
        }
        "pptx" => {
            let txt = extract_pptx_text(p, 120_000).map_err(|e| format!("PowerPoint okunamadı: {}", e))?;
            preview.preview_kind = "text".to_string();
            preview.line_count = Some(txt.lines().count());
            preview.text = Some(txt);
            Ok(preview)
        }
        "zip" => {
            let f = File::open(p).map_err(|e| e.to_string())?;
            let mut archive = ZipArchive::new(f).map_err(|e| format!("ZIP okunamadı: {}", e))?;
            let total = archive.len();
            preview.preview_kind = "archive".to_string();
            preview.archive_total_count = Some(total);
            preview.truncated = total > MAX_ZIP_ENTRIES;
            for idx in 0..total.min(MAX_ZIP_ENTRIES) {
                if let Ok(entry) = archive.by_index(idx) {
                    preview.archive_entries.push(ArchiveEntryItem {
                        name: entry.name().to_string(),
                        size: entry.size(),
                        compressed_size: entry.compressed_size(),
                        is_dir: entry.is_dir(),
                    });
                }
            }
            Ok(preview)
        }
        "tar" | "tgz" | "gz" => {
            let lower_full = path.to_lowercase();
            let is_tar_gz = ext_no_dot == "tgz" || lower_full.ends_with(".tar.gz");
            if ext_no_dot == "gz" && !is_tar_gz {
                preview.preview_kind = "binary".to_string();
                return Ok(preview);
            }
            let f = File::open(p).map_err(|e| e.to_string())?;
            let reader: Box<dyn Read> = if is_tar_gz {
                Box::new(GzDecoder::new(f))
            } else {
                Box::new(f)
            };
            let mut tar_arch = tar::Archive::new(reader);
            let entries = tar_arch.entries().map_err(|e| format!("TAR okunamadı: {}", e))?;
            let mut total = 0usize;
            for ent_res in entries {
                let Ok(ent) = ent_res else { continue };
                total += 1;
                if preview.archive_entries.len() < MAX_ZIP_ENTRIES {
                    let name = ent
                        .path()
                        .map(|pp| pp.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let sz = ent.size();
                    preview.archive_entries.push(ArchiveEntryItem {
                        name,
                        size: sz,
                        compressed_size: sz,
                        is_dir: ent.header().entry_type().is_dir(),
                    });
                }
            }
            preview.preview_kind = "archive".to_string();
            preview.archive_total_count = Some(total);
            preview.truncated = total > MAX_ZIP_ENTRIES;
            Ok(preview)
        }
        "7z" => {
            let sz_reader = SevenZReader::open(p, SevenZPassword::empty())
                .map_err(|e| format!("7Z okunamadı: {}", e))?;
            let files = &sz_reader.archive().files;
            let total = files.len();
            preview.preview_kind = "archive".to_string();
            preview.archive_total_count = Some(total);
            preview.truncated = total > MAX_ZIP_ENTRIES;
            for entry in files.iter().take(MAX_ZIP_ENTRIES) {
                preview.archive_entries.push(ArchiveEntryItem {
                    name: entry.name().to_string(),
                    size: entry.size(),
                    compressed_size: entry.compressed_size,
                    is_dir: entry.is_directory(),
                });
            }
            Ok(preview)
        }
        "mp3" | "wav" | "ogg" | "m4a" => {
            if size > MAX_IMAGE_BYTES {
                preview.note = Some("Ses dosyası 20 MB sınırından büyük.".to_string());
                return Ok(preview);
            }
            let bytes = fs::read(p).map_err(|e| e.to_string())?;
            let mime = match ext_no_dot {
                "wav" => "audio/wav",
                "ogg" => "audio/ogg",
                "m4a" => "audio/mp4",
                _ => "audio/mpeg",
            };
            preview.preview_kind = "audio".to_string();
            preview.data_url = Some(format!("data:{};base64,{}", mime, BASE64.encode(&bytes)));
            Ok(preview)
        }
        "txt" | "md" | "json" | "csv" | "tsv" | "xml" | "html" | "htm" | "log" | "eml" | "yml"
        | "yaml" | "toml" | "ini" | "cfg" | "py" | "ts" | "tsx" | "js" | "jsx" | "rs" | "css"
        | "sql" | "sh" | "ps1" | "bat" | "cmd" => {
            let f = File::open(p).map_err(|e| e.to_string())?;
            let mut limited = f.take((MAX_TEXT_PREVIEW_BYTES + 1) as u64);
            let mut buf = Vec::new();
            limited.read_to_end(&mut buf).map_err(|e| e.to_string())?;
            if buf.len() > MAX_TEXT_PREVIEW_BYTES {
                buf.truncate(MAX_TEXT_PREVIEW_BYTES);
                preview.truncated = true;
            }
            let text = String::from_utf8_lossy(&buf).to_string();
            preview.preview_kind = "text".to_string();
            preview.line_count = Some(text.lines().count());
            preview.text = Some(text);
            Ok(preview)
        }
        _ => {
            preview.preview_kind = "binary".to_string();
            Ok(preview)
        }
    }
}

#[tauri::command]
pub fn compute_file_hash(path: String) -> Result<FileHashResult, String> {
    let p = Path::new(&path);
    let meta = fs::symlink_metadata(p).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("Hash yalnızca dosyalar için hesaplanabilir.".to_string());
    }
    let mut f = File::open(p).map_err(|e| e.to_string())?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 65_536];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(FileHashResult {
        path,
        blake3: hasher.finalize().to_hex().to_string(),
        size: meta.len(),
    })
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub fn compute_file_hash_with_algo(path: &Path, algorithm: &str) -> Result<Value, String> {
    let algo = algorithm.trim().to_lowercase();
    let want_blake3 = matches!(algo.as_str(), "" | "blake3" | "both");
    let want_sha256 = matches!(algo.as_str(), "sha256" | "sha-256" | "both");
    if !want_blake3 && !want_sha256 {
        return Err(format!("Desteklenmeyen hash algoritması: '{}'. 'blake3', 'sha256' veya 'both' kullanın.", algorithm));
    }
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("Hash yalnızca dosyalar için hesaplanabilir.".to_string());
    }
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let mut b3 = want_blake3.then(blake3::Hasher::new);
    let mut s256 = want_sha256.then(Sha256::new);
    let mut buf = [0u8; 65_536];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        if let Some(ref mut h) = b3 {
            h.update(&buf[..n]);
        }
        if let Some(ref mut h) = s256 {
            h.update(&buf[..n]);
        }
    }
    let mut obj = serde_json::Map::new();
    obj.insert("path".to_string(), json!(path.to_string_lossy().to_string()));
    obj.insert("size".to_string(), json!(meta.len()));
    if let Some(h) = b3 {
        obj.insert("blake3".to_string(), json!(h.finalize().to_hex().to_string()));
    }
    if let Some(h) = s256 {
        obj.insert("sha256".to_string(), json!(bytes_to_hex(&h.finalize())));
    }
    Ok(Value::Object(obj))
}
