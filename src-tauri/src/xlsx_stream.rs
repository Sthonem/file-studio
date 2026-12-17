use crate::doc_ops::{col_idx_to_letters, DocHit, PerFileHitTracker};
use crate::search::{make_snippet, SearchMatcher};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader as XmlReader;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;
use std::sync::Mutex;
use zip::ZipArchive;

/// Serialize legacy calamine fallback (.xls / .xlsb / .ods or edge-case workbooks)
/// so multiple binary workbooks never allocate concurrently across threads.
pub static CALAMINE_EXCEL_LOCK: Mutex<()> = Mutex::new(());

pub(crate) struct XlsxSearchFirstOut {
    pub sheets_searched: usize,
    pub sheets_beyond_limit: usize,
    pub sheets_row_truncated: bool,
    pub hit: Option<(String, String)>,
}

pub(crate) struct XlsxFindMultiOut {
    pub sheets_searched: usize,
    pub sheets_beyond_limit: usize,
    pub sheets_row_truncated: bool,
    pub per_file_cap_hit: bool,
    pub hits: Vec<DocHit>,
}

fn attr_str(reader: &XmlReader<&[u8]>, e: &BytesStart<'_>, exact: &[u8], local: &[u8]) -> Option<String> {
    for a in e.attributes().flatten() {
        let k = a.key.as_ref();
        if k == exact || a.key.local_name().as_ref() == local {
            if let Ok(val) = a.decode_and_unescape_value(reader.decoder()) {
                return Some(val.into_owned());
            }
        }
    }
    None
}

fn buf_attr_str<R: std::io::BufRead>(
    reader: &XmlReader<R>,
    e: &BytesStart<'_>,
    exact: &[u8],
    local: &[u8],
) -> Option<String> {
    for a in e.attributes().flatten() {
        let k = a.key.as_ref();
        if k == exact || a.key.local_name().as_ref() == local {
            if let Ok(val) = a.decode_and_unescape_value(reader.decoder()) {
                return Some(val.into_owned());
            }
        }
    }
    None
}

fn normalize_zip_rel_path(target: &str) -> String {
    let raw = target.trim().replace('\\', "/");
    let full = if let Some(stripped) = raw.strip_prefix('/') {
        stripped.to_string()
    } else if raw.to_ascii_lowercase().starts_with("xl/") {
        raw
    } else {
        format!("xl/{}", raw)
    };
    let mut parts: Vec<&str> = Vec::new();
    for seg in full.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn open_zip_entry_ci<'a, R: Read + std::io::Seek>(
    archive: &'a mut ZipArchive<R>,
    target: &str,
) -> Option<zip::read::ZipFile<'a>> {
    if archive.index_for_name(target).is_some() {
        return archive.by_name(target).ok();
    }
    let lower = target.to_ascii_lowercase();
    let mut found_name: Option<String> = None;
    for i in 0..archive.len() {
        if let Some(name) = archive.name_for_index(i) {
            if name.to_ascii_lowercase() == lower {
                found_name = Some(name.to_string());
                break;
            }
        }
    }
    found_name.and_then(|n| archive.by_name(&n).ok())
}

fn parse_col_from_cell_ref(cell_ref: &str) -> Option<usize> {
    let mut col = 0usize;
    let mut any = false;
    for b in cell_ref.bytes() {
        if b.is_ascii_alphabetic() {
            any = true;
            col = col * 26 + ((b.to_ascii_uppercase() - b'A') as usize + 1);
        } else {
            break;
        }
    }
    if any {
        Some(col.saturating_sub(1))
    } else {
        None
    }
}

fn read_workbook_sheets<R: Read + std::io::Seek>(archive: &mut ZipArchive<R>) -> Result<Vec<(String, String)>, ()> {
    let mut rels: HashMap<String, String> = HashMap::new();
    if let Some(mut rel_zf) = open_zip_entry_ci(archive, "xl/_rels/workbook.xml.rels") {
        let mut rel_bytes = Vec::new();
        if rel_zf.read_to_end(&mut rel_bytes).is_ok() {
            let mut xr = XmlReader::from_reader(rel_bytes.as_slice());
            xr.config_mut().trim_text(false);
            let mut buf = Vec::new();
            loop {
                match xr.read_event_into(&mut buf) {
                    Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                        if e.local_name().as_ref() == b"Relationship" {
                            let id = attr_str(&xr, &e, b"Id", b"Id");
                            let target = attr_str(&xr, &e, b"Target", b"Target");
                            if let (Some(i), Some(t)) = (id, target) {
                                rels.insert(i, normalize_zip_rel_path(&t));
                            }
                        }
                    }
                    Ok(Event::Eof) => break,
                    Err(_) => break,
                    _ => {}
                }
                buf.clear();
            }
        }
    }

    let mut wb_bytes = Vec::new();
    {
        let mut wb_zf = open_zip_entry_ci(archive, "xl/workbook.xml").ok_or(())?;
        wb_zf.read_to_end(&mut wb_bytes).map_err(|_| ())?;
    }

    let mut sheets: Vec<(String, String)> = Vec::new();
    let mut xr = XmlReader::from_reader(wb_bytes.as_slice());
    xr.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut idx = 0usize;
    loop {
        match xr.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                if e.local_name().as_ref() == b"sheet" {
                    idx += 1;
                    let name = attr_str(&xr, &e, b"name", b"name")
                        .unwrap_or_else(|| format!("Sheet{}", idx));
                    let rid = attr_str(&xr, &e, b"r:id", b"id");
                    let target = rid
                        .as_deref()
                        .and_then(|r| rels.get(r).cloned())
                        .unwrap_or_else(|| format!("xl/worksheets/sheet{}.xml", idx));
                    sheets.push((name, target));
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => return Err(()),
            _ => {}
        }
        buf.clear();
    }

    if sheets.is_empty() {
        return Err(());
    }
    Ok(sheets)
}

fn read_shared_strings<R: Read + std::io::Seek>(archive: &mut ZipArchive<R>) -> Result<Vec<String>, ()> {
    let Some(zf) = open_zip_entry_ci(archive, "xl/sharedStrings.xml") else {
        return Ok(Vec::new());
    };
    let mut xr = XmlReader::from_reader(BufReader::new(zf));
    xr.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut strings: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_si = false;
    let mut in_t = false;
    let mut rph_depth = 0usize;

    loop {
        match xr.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"si" => {
                    in_si = true;
                    in_t = false;
                    rph_depth = 0;
                    cur.clear();
                }
                b"rPh" if in_si => rph_depth += 1,
                b"t" if in_si && rph_depth == 0 => in_t = true,
                _ => {}
            },
            Ok(Event::Empty(e)) => {
                if e.local_name().as_ref() == b"si" {
                    strings.push(String::new());
                }
            }
            Ok(Event::Text(e)) if in_si && in_t && rph_depth == 0 => {
                if let Ok(t) = e.unescape() {
                    cur.push_str(t.as_ref());
                }
            }
            Ok(Event::CData(e)) if in_si && in_t && rph_depth == 0 => {
                cur.push_str(&String::from_utf8_lossy(e.as_ref()));
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"t" => in_t = false,
                b"rPh" => rph_depth = rph_depth.saturating_sub(1),
                b"si" => {
                    strings.push(std::mem::take(&mut cur));
                    in_si = false;
                    in_t = false;
                    rph_depth = 0;
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(_) => return Err(()),
            _ => {}
        }
        buf.clear();
    }

    Ok(strings)
}

fn stream_sheet_rows<R: Read, F>(
    sheet_reader: R,
    shared_strings: &[String],
    max_rows_per_sheet: Option<usize>,
    mut on_cell: F,
) -> Result<bool, ()>
where
    F: FnMut(usize, &str, &str) -> bool,
{
    let mut xr = XmlReader::from_reader(BufReader::new(sheet_reader));
    xr.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut row_truncated = false;

    let mut cur_row = 0usize;
    let mut cur_col = 0usize;
    let mut in_c = false;
    let mut in_v = false;
    let mut in_f = false;
    let mut in_is = false;
    let mut in_t = false;
    let mut rph_depth = 0usize;
    let mut cell_type = String::new();
    let mut cell_ref = String::new();
    let mut raw_val = String::new();

    loop {
        match xr.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"row" => {
                    cur_col = 0;
                    cur_row = buf_attr_str(&xr, &e, b"r", b"r")
                        .and_then(|s| s.trim().parse::<usize>().ok())
                        .unwrap_or_else(|| cur_row + 1);
                    if let Some(limit) = max_rows_per_sheet {
                        if cur_row > limit {
                            row_truncated = true;
                            break;
                        }
                    }
                }
                b"c" => {
                    in_c = true;
                    in_v = false;
                    in_f = false;
                    in_is = false;
                    in_t = false;
                    rph_depth = 0;
                    raw_val.clear();
                    cell_type = buf_attr_str(&xr, &e, b"t", b"t").unwrap_or_default();
                    let r_attr = buf_attr_str(&xr, &e, b"r", b"r");
                    if let Some(ra) = r_attr {
                        if let Some(cidx) = parse_col_from_cell_ref(&ra) {
                            cur_col = cidx;
                        }
                        cell_ref = ra;
                    } else {
                        cell_ref = format!("{}{}", col_idx_to_letters(cur_col), cur_row.max(1));
                    }
                }
                b"v" if in_c => in_v = true,
                b"f" if in_c => in_f = true,
                b"is" if in_c => in_is = true,
                b"rPh" if in_c => rph_depth += 1,
                b"t" if in_c && in_is && rph_depth == 0 => in_t = true,
                _ => {}
            },
            Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                b"row" => {
                    cur_col = 0;
                    cur_row = buf_attr_str(&xr, &e, b"r", b"r")
                        .and_then(|s| s.trim().parse::<usize>().ok())
                        .unwrap_or_else(|| cur_row + 1);
                    if let Some(limit) = max_rows_per_sheet {
                        if cur_row > limit {
                            row_truncated = true;
                            break;
                        }
                    }
                }
                b"c" => {
                    let r_attr = buf_attr_str(&xr, &e, b"r", b"r");
                    if let Some(ra) = r_attr {
                        if let Some(cidx) = parse_col_from_cell_ref(&ra) {
                            cur_col = cidx + 1;
                        }
                    } else {
                        cur_col += 1;
                    }
                }
                _ => {}
            },
            Ok(Event::Text(e))
                if in_c && !in_f && (in_v || (in_is && in_t && rph_depth == 0)) =>
            {
                if let Ok(t) = e.unescape() {
                    raw_val.push_str(t.as_ref());
                }
            }
            Ok(Event::CData(e))
                if in_c && !in_f && (in_v || (in_is && in_t && rph_depth == 0)) =>
            {
                raw_val.push_str(&String::from_utf8_lossy(e.as_ref()));
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"t" => in_t = false,
                b"rPh" => rph_depth = rph_depth.saturating_sub(1),
                b"is" => in_is = false,
                b"f" => in_f = false,
                b"v" => in_v = false,
                b"c" if in_c => {
                    in_c = false;
                    let resolved: &str = match cell_type.as_str() {
                        "s" => raw_val
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| shared_strings.get(i).map(|s| s.as_str()))
                            .unwrap_or(""),
                        "b" => {
                            let t = raw_val.trim();
                            if t == "1" || t.eq_ignore_ascii_case("true") {
                                "TRUE"
                            } else {
                                "FALSE"
                            }
                        }
                        _ => raw_val.trim(),
                    };
                    if !resolved.is_empty() {
                        let cont = on_cell(cur_row.max(1), &cell_ref, resolved);
                        if !cont {
                            break;
                        }
                    }
                    cur_col += 1;
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(_) => return Err(()),
            _ => {}
        }
        buf.clear();
    }

    Ok(row_truncated)
}

pub(crate) fn stream_xlsx_search_first(
    path: &Path,
    matcher: &SearchMatcher,
    max_sheets: Option<usize>,
    max_rows_per_sheet: Option<usize>,
) -> Result<XlsxSearchFirstOut, ()> {
    let file = File::open(path).map_err(|_| ())?;
    let mut archive = ZipArchive::new(BufReader::new(file)).map_err(|_| ())?;
    let sheets = read_workbook_sheets(&mut archive)?;
    let shared = read_shared_strings(&mut archive)?;

    let take_sheets = max_sheets.unwrap_or(sheets.len());
    let beyond = sheets.len().saturating_sub(take_sheets);
    let mut sheets_searched = 0usize;
    let mut sheets_row_truncated = false;
    let mut hit: Option<(String, String)> = None;

    for (sname, target) in sheets.into_iter().take(take_sheets) {
        sheets_searched += 1;
        let Some(zf) = open_zip_entry_ci(&mut archive, &target) else {
            continue;
        };
        if hit.is_some() {
            if let Some(lim) = max_rows_per_sheet {
                if let Ok(trunc) = stream_sheet_rows(zf, &shared, Some(lim), |_, _, _| false) {
                    if trunc {
                        sheets_row_truncated = true;
                    }
                }
            }
            continue;
        }

        let mut active_row = 0usize;
        let mut row_buf = String::new();
        let trunc = stream_sheet_rows(zf, &shared, max_rows_per_sheet, |rnum, _cref, val| {
            if rnum != active_row {
                if !row_buf.is_empty() {
                    if let Some((s, e)) = matcher.find_span(&row_buf) {
                        hit = Some((
                            format!("{} · Satır {}", sname, active_row),
                            make_snippet(&row_buf, s, e),
                        ));
                        return false;
                    }
                    row_buf.clear();
                }
                active_row = rnum;
            }
            if !row_buf.is_empty() {
                row_buf.push_str(" | ");
            }
            row_buf.push_str(val);
            true
        })?;
        if hit.is_none() && !row_buf.is_empty() {
            if let Some((s, e)) = matcher.find_span(&row_buf) {
                hit = Some((
                    format!("{} · Satır {}", sname, active_row),
                    make_snippet(&row_buf, s, e),
                ));
            }
        }
        if trunc {
            sheets_row_truncated = true;
        }
    }

    Ok(XlsxSearchFirstOut {
        sheets_searched,
        sheets_beyond_limit: beyond,
        sheets_row_truncated,
        hit,
    })
}

pub(crate) fn stream_xlsx_find_multi(
    path: &Path,
    disp_path: &str,
    matchers: &[(String, SearchMatcher)],
    max_hits_per_file: usize,
    context_chars: usize,
    max_sheets: Option<usize>,
    max_rows_per_sheet: Option<usize>,
    skip_queries: &[bool],
) -> Result<XlsxFindMultiOut, ()> {
    let file = File::open(path).map_err(|_| ())?;
    let mut archive = ZipArchive::new(BufReader::new(file)).map_err(|_| ())?;
    let sheets = read_workbook_sheets(&mut archive)?;
    let shared = read_shared_strings(&mut archive)?;

    let take_sheets = max_sheets.unwrap_or(sheets.len());
    let beyond = sheets.len().saturating_sub(take_sheets);
    let mut sheets_searched = 0usize;
    let mut sheets_row_truncated = false;
    let mut tracker = PerFileHitTracker::new(matchers.len(), max_hits_per_file, skip_queries);

    for (sname, target) in sheets.into_iter().take(take_sheets) {
        sheets_searched += 1;
        let Some(zf) = open_zip_entry_ci(&mut archive, &target) else {
            continue;
        };
        if tracker.all_capped() {
            tracker.mark_early_stop();
            continue;
        }
        let trunc = stream_sheet_rows(zf, &shared, max_rows_per_sheet, |_rnum, cref, val| {
            if tracker.all_capped() {
                tracker.mark_early_stop();
                return false;
            }
            for (qi, (q_str, m)) in matchers.iter().enumerate() {
                if tracker.is_skipped(qi) {
                    continue;
                }
                if let Some((s, e)) = m.find_span(val) {
                    tracker.record_hit(
                        qi,
                        disp_path,
                        context_chars,
                        q_str,
                        format!("{}!{}", sname, cref),
                        val,
                        s,
                        e,
                    );
                }
            }
            true
        })?;
        if trunc {
            sheets_row_truncated = true;
        }
    }

    Ok(XlsxFindMultiOut {
        sheets_searched,
        sheets_beyond_limit: beyond,
        sheets_row_truncated,
        per_file_cap_hit: tracker.cap_truncated,
        hits: tracker.hits,
    })
}
