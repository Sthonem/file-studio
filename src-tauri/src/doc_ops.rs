use crate::fs_utils::{is_cloud_placeholder_meta, is_hidden_entry, is_ignored_system_dir};
use crate::preview::{extract_docx_text, extract_pptx_text};
use crate::search::{
    fold_tr_case, fold_tr_with_byte_map, SearchCoverage, SearchMatcher,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use calamine::{open_workbook_auto, Data, DataType, Range, Reader as CalamineReader, SheetVisible};
use chrono::{Duration, NaiveDate, Utc};
use jwalk::WalkDir;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

// ---------- Shared helpers ----------

pub fn format_u32_ranges(nums: &[u32]) -> String {
    if nums.is_empty() {
        return String::new();
    }
    let mut parts: Vec<String> = Vec::new();
    let mut start = nums[0];
    let mut prev = nums[0];
    for &n in &nums[1..] {
        if n == prev + 1 {
            prev = n;
        } else {
            if start == prev {
                parts.push(start.to_string());
            } else {
                parts.push(format!("{}-{}", start, prev));
            }
            start = n;
            prev = n;
        }
    }
    if start == prev {
        parts.push(start.to_string());
    } else {
        parts.push(format!("{}-{}", start, prev));
    }
    parts.join(",")
}

pub fn parse_1based_ranges(spec: Option<&str>, total: usize) -> Vec<usize> {
    if total == 0 {
        return Vec::new();
    }
    let Some(raw) = spec.map(|s| s.trim()).filter(|s| !s.is_empty()) else {
        return (1..=total).collect();
    };
    if matches!(raw.to_lowercase().as_str(), "all" | "*") {
        return (1..=total).collect();
    }
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for part in raw.split(',') {
        let tok = part.trim();
        if tok.is_empty() {
            continue;
        }
        if let Some((a_raw, b_raw)) = tok.split_once('-') {
            let start = if a_raw.trim().is_empty() {
                1usize
            } else if let Ok(v) = a_raw.trim().parse::<usize>() {
                v.max(1)
            } else {
                continue;
            };
            let end = if b_raw.trim().is_empty() {
                total
            } else if let Ok(v) = b_raw.trim().parse::<usize>() {
                v.min(total)
            } else {
                continue;
            };
            if start <= end {
                for p in start..=end {
                    if p >= 1 && p <= total && seen.insert(p) {
                        out.push(p);
                    }
                }
            } else {
                for p in (end.max(1)..=start.min(total)).rev() {
                    if seen.insert(p) {
                        out.push(p);
                    }
                }
            }
        } else if let Ok(p) = tok.parse::<usize>() {
            if p >= 1 && p <= total && seen.insert(p) {
                out.push(p);
            }
        }
    }
    out
}

pub fn col_idx_to_letters(mut idx0: usize) -> String {
    let mut chars = Vec::new();
    loop {
        let rem = idx0 % 26;
        chars.push((b'A' + rem as u8) as char);
        if idx0 < 26 {
            break;
        }
        idx0 = (idx0 / 26) - 1;
    }
    chars.reverse();
    chars.into_iter().collect()
}

pub fn parse_col_letters_to_idx0(s: &str) -> Option<usize> {
    let t = s.trim();
    if t.is_empty() || t.len() > 3 || !t.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut acc = 0usize;
    for b in t.to_ascii_uppercase().bytes() {
        acc = acc * 26 + ((b - b'A') as usize + 1);
    }
    Some(acc.saturating_sub(1))
}

pub fn excel_serial_to_iso(serial: f64) -> String {
    if !serial.is_finite() {
        return String::new();
    }
    // Lotus 1-2-3 leap-year bug: Excel treats 1900-02-29 as serial 60.
    let days = serial.floor() as i64;
    let frac = serial - (days as f64);
    let base = NaiveDate::from_ymd_opt(1899, 12, 30).unwrap();
    let adjusted_days = if serial > 0.0 && serial < 60.0 {
        days + 1
    } else {
        days
    };
    let Some(date) = base.checked_add_signed(Duration::days(adjusted_days)) else {
        return serial.to_string();
    };
    let total_secs = (frac * 86_400.0).round() as i64;
    if total_secs <= 0 || total_secs >= 86_400 {
        date.format("%Y-%m-%d").to_string()
    } else {
        let h = total_secs / 3600;
        let m = (total_secs % 3600) / 60;
        let s = total_secs % 60;
        format!("{}T{:02}:{:02}:{:02}", date.format("%Y-%m-%d"), h, m, s)
    }
}

pub fn format_calamine_cell(cell: &Data) -> String {
    match cell {
        Data::Empty => String::new(),
        Data::String(s) => s.replace(['\r', '\n', '\t'], " ").trim().to_string(),
        Data::Int(i) => i.to_string(),
        Data::Float(f) => {
            if f.is_finite() && f.fract().abs() < 1e-9 && f.abs() < 1e15 {
                format!("{}", *f as i64)
            } else {
                format!("{}", f)
            }
        }
        Data::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        Data::DateTime(dt) => excel_serial_to_iso(dt.as_f64()),
        Data::DateTimeIso(s) => s.clone(),
        Data::DurationIso(s) => s.clone(),
        Data::Error(e) => format!("#{:?}", e),
    }
}

pub fn utf8_truncate_with_flag(s: &str, max_chars: usize) -> (String, bool) {
    let char_cnt = s.chars().count();
    if char_cnt <= max_chars {
        return (s.to_string(), false);
    }
    let cut_byte = s
        .char_indices()
        .nth(max_chars)
        .map(|(idx, _)| idx)
        .unwrap_or(s.len());
    (s[..cut_byte].to_string(), true)
}

pub fn relative_display_path(path: &Path, root: Option<&Path>) -> String {
    if let Some(r) = root {
        if let Ok(rel) = path.strip_prefix(r) {
            let s = rel.to_string_lossy().replace('\\', "/");
            if !s.is_empty() {
                return s;
            }
        }
    }
    path.to_string_lossy().to_string()
}

fn parse_delimited_rows(content: &str, delim: char) -> Vec<Vec<String>> {
    let clean = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut cur_row: Vec<String> = Vec::new();
    let mut cur_field = String::new();
    let mut in_quotes = false;
    let mut chars = clean.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur_field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur_field.push(ch);
            }
        } else if ch == '"' && cur_field.is_empty() {
            in_quotes = true;
        } else if ch == delim {
            cur_row.push(cur_field.trim().to_string());
            cur_field.clear();
        } else if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            cur_row.push(cur_field.trim().to_string());
            cur_field.clear();
            rows.push(cur_row);
            cur_row = Vec::new();
        } else if ch == '\n' {
            cur_row.push(cur_field.trim().to_string());
            cur_field.clear();
            rows.push(cur_row);
            cur_row = Vec::new();
        } else {
            cur_field.push(ch);
        }
    }
    if !cur_field.is_empty() || !cur_row.is_empty() {
        cur_row.push(cur_field.trim().to_string());
        rows.push(cur_row);
    }
    while rows.last().map(|r| r.iter().all(|c| c.is_empty())).unwrap_or(false) {
        rows.pop();
    }
    rows
}

pub fn read_delimited_table(path: &Path, is_tsv: bool) -> Result<Vec<Vec<String>>, String> {
    let bytes = fs::read(path).map_err(|e| format!("Dosya okunamadı: {}", e))?;
    let content = String::from_utf8_lossy(&bytes);
    let delim = if is_tsv {
        '\t'
    } else {
        let first_line = content.lines().next().unwrap_or("");
        if first_line.matches(';').count() > first_line.matches(',').count() {
            ';'
        } else {
            ','
        }
    };
    Ok(parse_delimited_rows(&content, delim))
}

pub fn parse_numeric_flexible(raw: &str) -> Option<f64> {
    let mut s = raw
        .trim()
        .replace([' ', '\u{a0}', '$', '€', '₺', '£'], "");
    for cur in ["USD", "EUR", "TRY", "GBP", "TL"] {
        if let Some(stripped) = s.strip_prefix(cur) {
            s = stripped.to_string();
        }
        if let Some(stripped) = s.strip_suffix(cur) {
            s = stripped.to_string();
        }
    }
    if s.is_empty() {
        return None;
    }
    if let Ok(v) = s.parse::<f64>() {
        return Some(v);
    }
    let last_dot = s.rfind('.');
    let last_comma = s.rfind(',');
    let normalized = match (last_dot, last_comma) {
        (Some(d), Some(c)) if c > d => s.replace('.', "").replace(',', "."),
        (Some(d), Some(c)) if d > c => s.replace(',', ""),
        (None, Some(_)) => {
            if s.matches(',').count() > 1 {
                s.replace(',', "")
            } else {
                s.replace(',', ".")
            }
        }
        _ => s,
    };
    normalized.parse::<f64>().ok()
}

// ---------- E10: .msg & .eml reader ----------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailAttachmentMeta {
    pub name: String,
    pub size: usize,
}

#[derive(Debug, Clone)]
pub struct MailAttachmentData {
    pub name: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct ParsedMail {
    pub format: String,
    pub from: String,
    pub to: String,
    pub cc: String,
    pub date: String,
    pub subject: String,
    pub body: String,
    pub attachments: Vec<MailAttachmentData>,
}

fn decode_mapi_bytes(raw: &[u8], prop_type: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    if prop_type == "001f" {
        let mut units = Vec::with_capacity(raw.len() / 2);
        for chunk in raw.chunks_exact(2) {
            let u = u16::from_le_bytes([chunk[0], chunk[1]]);
            if u == 0 {
                break;
            }
            units.push(u);
        }
        return String::from_utf16_lossy(&units).trim().to_string();
    }
    let clean = match raw.iter().position(|&b| b == 0) {
        Some(pos) => &raw[..pos],
        None => raw,
    };
    if let Ok(s) = std::str::from_utf8(clean) {
        return s.trim().to_string();
    }
    clean.iter().map(|&b| b as char).collect::<String>().trim().to_string()
}

fn filetime_to_iso(ft: u64) -> String {
    const EPOCH_DIFF_SECS: i64 = 11_644_473_600;
    let secs_win = (ft / 10_000_000) as i64;
    let unix_secs = secs_win - EPOCH_DIFF_SECS;
    chrono::DateTime::<Utc>::from_timestamp(unix_secs, 0)
        .map(|dt| dt.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_default()
}

fn strip_html_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    let mut tag_buf = String::new();
    let mut skip_block = false;
    for ch in html.chars() {
        if in_tag {
            if ch == '>' {
                in_tag = false;
                let low = tag_buf.trim().to_lowercase();
                if low.starts_with("script") || low.starts_with("style") {
                    skip_block = true;
                } else if low.starts_with("/script") || low.starts_with("/style") {
                    skip_block = false;
                } else if !skip_block
                    && (low == "br"
                        || low == "br/"
                        || low.starts_with("p")
                        || low.starts_with("/p")
                        || low.starts_with("div")
                        || low.starts_with("/div")
                        || low.starts_with("tr")
                        || low.starts_with("/tr")
                        || low.starts_with("li"))
                {
                    if !out.ends_with('\n') && !out.is_empty() {
                        out.push('\n');
                    }
                }
                tag_buf.clear();
            } else {
                tag_buf.push(ch);
            }
        } else if ch == '<' {
            in_tag = true;
            tag_buf.clear();
        } else if !skip_block {
            out.push(ch);
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .trim()
        .to_string()
}

fn extract_header_date(headers: &str) -> String {
    for line in headers.lines() {
        if let Some(rest) = line.strip_prefix("Date:").or_else(|| line.strip_prefix("date:")) {
            return rest.trim().to_string();
        }
    }
    String::new()
}

fn parse_msg_file(path: &Path) -> Result<ParsedMail, String> {
    let mut comp = cfb::open(path).map_err(|e| format!("Outlook .msg açılamadı: {}", e))?;
    let mut entry_paths: Vec<PathBuf> = Vec::new();
    for ent in comp.walk() {
        if ent.is_stream() {
            entry_paths.push(ent.path().to_path_buf());
        }
    }

    let mut props_text: HashMap<String, String> = HashMap::new();
    let mut props_prio: HashMap<String, u8> = HashMap::new();
    let mut root_props_bin: Vec<u8> = Vec::new();
    let mut attach_groups: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();

    for ep in entry_paths {
        let segs: Vec<String> = ep
            .components()
            .filter_map(|c| match c {
                std::path::Component::Normal(s) => Some(s.to_string_lossy().to_string()),
                _ => None,
            })
            .collect();
        if segs.len() == 1 {
            let low = segs[0].to_lowercase();
            if low == "__properties_version1.0" {
                if let Ok(mut st) = comp.open_stream(&ep) {
                    let _ = st.read_to_end(&mut root_props_bin);
                }
            } else if low.starts_with("__substg1.0_") && low.len() >= 20 {
                let tag = &low[12..16];
                let ptype = &low[16..20];
                if ptype == "001f" || ptype == "001e" {
                    let prio = if ptype == "001f" { 2 } else { 1 };
                    if props_prio.get(tag).copied().unwrap_or(0) < prio {
                        if let Ok(mut st) = comp.open_stream(&ep) {
                            let mut buf = Vec::new();
                            if st.read_to_end(&mut buf).is_ok() {
                                let val = decode_mapi_bytes(&buf, ptype);
                                if !val.is_empty() {
                                    props_text.insert(tag.to_string(), val);
                                    props_prio.insert(tag.to_string(), prio);
                                }
                            }
                        }
                    }
                }
            }
        } else if segs.len() == 2 && segs[0].to_lowercase().starts_with("__attach_version1.0_") {
            attach_groups.entry(segs[0].clone()).or_default().push(ep);
        }
    }

    let mut date = props_text
        .get("007d")
        .map(|h| extract_header_date(h))
        .unwrap_or_default();
    if date.is_empty() && root_props_bin.len() >= 48 {
        // __properties_version1.0 (root has 32-byte header, then 16-byte fixed property entries)
        let mut off = 32usize;
        while off + 16 <= root_props_bin.len() {
            let prop_tag = u32::from_le_bytes(root_props_bin[off..off + 4].try_into().unwrap());
            let ptype = prop_tag & 0xffff;
            let pid = (prop_tag >> 16) & 0xffff;
            if ptype == 0x0040 && (pid == 0x0e06 || pid == 0x0039) {
                let ft = u64::from_le_bytes(root_props_bin[off + 8..off + 16].try_into().unwrap());
                if ft > 0 {
                    date = filetime_to_iso(ft);
                    if pid == 0x0e06 {
                        break;
                    }
                }
            }
            off += 16;
        }
    }

    let mut attachments = Vec::new();
    for (_grp, streams) in attach_groups {
        let mut att_props: HashMap<String, String> = HashMap::new();
        let mut att_prio: HashMap<String, u8> = HashMap::new();
        let mut att_data = Vec::new();
        for sp in streams {
            let Some(fname) = sp.file_name().map(|s| s.to_string_lossy().to_lowercase()) else {
                continue;
            };
            if fname == "__substg1.0_37010102" {
                if let Ok(mut st) = comp.open_stream(&sp) {
                    let _ = st.read_to_end(&mut att_data);
                }
            } else if fname.starts_with("__substg1.0_") && fname.len() >= 20 {
                let tag = &fname[12..16];
                let ptype = &fname[16..20];
                if ptype == "001f" || ptype == "001e" {
                    let prio = if ptype == "001f" { 2 } else { 1 };
                    if att_prio.get(tag).copied().unwrap_or(0) < prio {
                        if let Ok(mut st) = comp.open_stream(&sp) {
                            let mut buf = Vec::new();
                            if st.read_to_end(&mut buf).is_ok() {
                                let tv = decode_mapi_bytes(&buf, ptype);
                                if !tv.is_empty() {
                                    att_props.insert(tag.to_string(), tv);
                                    att_prio.insert(tag.to_string(), prio);
                                }
                            }
                        }
                    }
                }
            }
        }
        let name = att_props
            .get("3707")
            .or_else(|| att_props.get("3704"))
            .cloned()
            .unwrap_or_default();
        if !name.is_empty() {
            attachments.push(MailAttachmentData {
                name,
                data: att_data,
            });
        }
    }

    let sender_name = props_text
        .get("0c1a")
        .or_else(|| props_text.get("0042"))
        .cloned()
        .unwrap_or_default();
    let sender_email = props_text
        .get("0c1f")
        .or_else(|| props_text.get("0065"))
        .cloned()
        .unwrap_or_default();
    let from = if !sender_name.is_empty() && !sender_email.is_empty() && !sender_name.contains(&sender_email) {
        format!("{} <{}>", sender_name, sender_email)
    } else if !sender_email.is_empty() {
        sender_email
    } else {
        sender_name
    };

    let body = props_text
        .get("1000")
        .filter(|b| !b.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| {
            props_text
                .get("1013")
                .map(|h| strip_html_tags(h))
                .unwrap_or_default()
        });

    Ok(ParsedMail {
        format: "msg".to_string(),
        from,
        to: props_text.get("0e04").cloned().unwrap_or_default(),
        cc: props_text.get("0e03").cloned().unwrap_or_default(),
        date,
        subject: props_text
            .get("0037")
            .or_else(|| props_text.get("0e1d"))
            .cloned()
            .unwrap_or_default(),
        body,
        attachments,
    })
}

fn split_headers_body(raw: &str) -> (&str, &str) {
    if let Some(pos) = raw.find("\r\n\r\n") {
        (&raw[..pos], &raw[pos + 4..])
    } else if let Some(pos) = raw.find("\n\n") {
        (&raw[..pos], &raw[pos + 2..])
    } else {
        (raw, "")
    }
}

fn unfold_headers(hdr_raw: &str) -> Vec<(String, String)> {
    let mut unfolded: Vec<String> = Vec::new();
    for line in hdr_raw.lines() {
        let clean = line.trim_end_matches('\r');
        if (clean.starts_with(' ') || clean.starts_with('\t')) && !unfolded.is_empty() {
            let last = unfolded.last_mut().unwrap();
            last.push(' ');
            last.push_str(clean.trim_start());
        } else if !clean.is_empty() {
            unfolded.push(clean.to_string());
        }
    }
    let mut out = Vec::new();
    for line in unfolded {
        if let Some((k, v)) = line.split_once(':') {
            out.push((k.trim().to_lowercase(), v.trim().to_string()));
        }
    }
    out
}

fn decode_quoted_printable(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'=' {
            if i + 2 <= bytes.len() && bytes.get(i + 1) == Some(&b'\r') && bytes.get(i + 2) == Some(&b'\n') {
                i += 3;
                continue;
            }
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 2;
                continue;
            }
            if i + 2 < bytes.len() {
                let hex_str = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                if let Ok(b) = u8::from_str_radix(hex_str, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

fn decode_rfc2047_words(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find("=?") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let parts: Vec<&str> = after.splitn(4, '?').collect();
        if parts.len() == 4 {
            let enc = parts[1].to_ascii_uppercase();
            let encoded_txt = parts[2];
            if let Some(end_rel) = after.find("?=") {
                let prefix_len = parts[0].len() + 1 + parts[1].len() + 1;
                if end_rel >= prefix_len {
                    let payload = &after[prefix_len..end_rel];
                    let decoded_bytes = if enc == "B" {
                        BASE64.decode(payload.trim()).unwrap_or_default()
                    } else if enc == "Q" {
                        decode_quoted_printable(&payload.replace('_', " "))
                    } else {
                        Vec::new()
                    };
                    if !decoded_bytes.is_empty() {
                        out.push_str(&String::from_utf8_lossy(&decoded_bytes));
                        rest = &after[end_rel + 2..];
                        continue;
                    }
                }
            }
            let _ = encoded_txt;
        }
        out.push_str("=?");
        rest = after;
    }
    out.push_str(rest);
    out
}

fn extract_mime_param(val: &str, param_name: &str) -> Option<String> {
    let low_target = format!("{}=", param_name.to_lowercase());
    for part in val.split(';') {
        let trimmed = part.trim();
        let low = trimmed.to_lowercase();
        if low.starts_with(&low_target) {
            let raw_v = trimmed[low_target.len()..].trim();
            let unquoted = raw_v.trim_matches('"').trim_matches('\'').trim();
            if !unquoted.is_empty() {
                return Some(decode_rfc2047_words(unquoted));
            }
        }
    }
    None
}

fn decode_transfer_bytes(body: &str, encoding: &str) -> Vec<u8> {
    match encoding.trim().to_lowercase().as_str() {
        "base64" => {
            let clean: String = body.chars().filter(|c| !c.is_whitespace()).collect();
            BASE64.decode(clean.as_bytes()).unwrap_or_else(|_| body.as_bytes().to_vec())
        }
        "quoted-printable" => decode_quoted_printable(body),
        _ => body.as_bytes().to_vec(),
    }
}

fn collect_eml_parts(
    raw: &str,
    plain_bodies: &mut Vec<String>,
    html_bodies: &mut Vec<String>,
    attachments: &mut Vec<MailAttachmentData>,
    depth: usize,
) {
    if depth > 6 {
        return;
    }
    let (hdr_raw, body_raw) = split_headers_body(raw);
    let hdrs = unfold_headers(hdr_raw);
    let get_hdr = |k: &str| -> String {
        hdrs.iter()
            .find(|(hk, _)| hk == k)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };

    let ctype = get_hdr("content-type");
    let ctype_low = ctype.to_lowercase();
    let cte = get_hdr("content-transfer-encoding");
    let disp = get_hdr("content-disposition");
    let disp_low = disp.to_lowercase();

    if ctype_low.contains("multipart/") {
        if let Some(boundary) = extract_mime_param(&ctype, "boundary") {
            let delim = format!("--{}", boundary);
            let mut segments = body_raw.split(&delim).skip(1);
            for seg in segments.by_ref() {
                if seg.starts_with("--") {
                    break;
                }
                let trimmed = seg.strip_prefix("\r\n").or_else(|| seg.strip_prefix('\n')).unwrap_or(seg);
                let trimmed = trimmed.trim_end_matches("\r\n").trim_end_matches('\n');
                if !trimmed.is_empty() {
                    collect_eml_parts(trimmed, plain_bodies, html_bodies, attachments, depth + 1);
                }
            }
            return;
        }
    }

    let filename = extract_mime_param(&disp, "filename")
        .or_else(|| extract_mime_param(&ctype, "name"));
    let is_attachment = disp_low.contains("attachment") || filename.is_some();

    let decoded = decode_transfer_bytes(body_raw, &cte);
    if is_attachment {
        let att_name = filename.unwrap_or_else(|| format!("attachment_{}.bin", attachments.len() + 1));
        attachments.push(MailAttachmentData {
            name: att_name,
            data: decoded,
        });
        return;
    }

    let text = String::from_utf8_lossy(&decoded).to_string();
    if ctype_low.contains("text/html") {
        html_bodies.push(strip_html_tags(&text));
    } else {
        plain_bodies.push(text.trim().to_string());
    }
}

fn parse_eml_file(path: &Path) -> Result<ParsedMail, String> {
    let bytes = fs::read(path).map_err(|e| format!("EML okunamadı: {}", e))?;
    let raw = String::from_utf8_lossy(&bytes);
    let (hdr_raw, _) = split_headers_body(&raw);
    let hdrs = unfold_headers(hdr_raw);
    let get_hdr = |k: &str| -> String {
        hdrs.iter()
            .find(|(hk, _)| hk == k)
            .map(|(_, v)| decode_rfc2047_words(v))
            .unwrap_or_default()
    };

    let mut plain_bodies = Vec::new();
    let mut html_bodies = Vec::new();
    let mut attachments = Vec::new();
    collect_eml_parts(&raw, &mut plain_bodies, &mut html_bodies, &mut attachments, 0);

    let body = if !plain_bodies.is_empty() {
        plain_bodies.join("\n\n")
    } else {
        html_bodies.join("\n\n")
    };

    Ok(ParsedMail {
        format: "eml".to_string(),
        from: get_hdr("from"),
        to: get_hdr("to"),
        cc: get_hdr("cc"),
        date: get_hdr("date"),
        subject: get_hdr("subject"),
        body,
        attachments,
    })
}

pub fn parse_mail_file(path: &Path) -> Result<ParsedMail, String> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "msg" => parse_msg_file(path),
        "eml" => parse_eml_file(path),
        _ => Err(format!("Desteklenmeyen posta uzantısı: .{}", ext)),
    }
}

pub fn read_mail_structured(path: &Path, max_chars: usize) -> Result<Value, String> {
    let parsed = parse_mail_file(path)?;
    let (body_out, truncated) = utf8_truncate_with_flag(&parsed.body, max_chars);
    let att_meta: Vec<MailAttachmentMeta> = parsed
        .attachments
        .iter()
        .map(|a| MailAttachmentMeta {
            name: a.name.clone(),
            size: a.data.len(),
        })
        .collect();
    Ok(json!({
        "path": path.to_string_lossy().to_string(),
        "format": parsed.format,
        "from": parsed.from,
        "to": parsed.to,
        "cc": parsed.cc,
        "date": parsed.date,
        "subject": parsed.subject,
        "body": body_out,
        "truncated": truncated,
        "attachmentCount": att_meta.len(),
        "attachments": att_meta,
    }))
}

pub fn extract_mail_searchable_text(path: &Path, ext: &str) -> Result<String, String> {
    let parsed = match ext {
        "msg" => parse_msg_file(path)?,
        "eml" => parse_eml_file(path)?,
        _ => return Err("Desteklenmeyen posta biçimi".to_string()),
    };
    let att_names: Vec<&str> = parsed.attachments.iter().map(|a| a.name.as_str()).collect();
    Ok(format!(
        "Subject: {}\nFrom: {}\nTo: {}\nCc: {}\nDate: {}\nAttachments: {}\n\n{}",
        parsed.subject,
        parsed.from,
        parsed.to,
        parsed.cc,
        parsed.date,
        att_names.join(", "),
        parsed.body
    ))
}

fn sanitize_attachment_filename(raw: &str, fallback_idx: usize) -> String {
    let base = Path::new(raw)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let cleaned: String = base
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        format!("attachment_{}.bin", fallback_idx + 1)
    } else {
        trimmed.to_string()
    }
}

pub fn extract_mail_attachments(
    path: &Path,
    dest_dir: &Path,
    selected: Option<&[String]>,
) -> Result<Value, String> {
    let parsed = parse_mail_file(path)?;
    if parsed.attachments.is_empty() {
        return Ok(json!({
            "mailPath": path.to_string_lossy().to_string(),
            "destDir": dest_dir.to_string_lossy().to_string(),
            "extractedCount": 0,
            "files": [],
        }));
    }
    fs::create_dir_all(dest_dir).map_err(|e| format!("Hedef klasör oluşturulamadı: {}", e))?;

    let selected_set: Option<Vec<String>> = selected.map(|arr| {
        arr.iter()
            .map(|s| fold_tr_case(s.trim()))
            .filter(|s| !s.is_empty())
            .collect()
    });

    let mut targets: Vec<(String, PathBuf, &[u8])> = Vec::new();
    for (idx, att) in parsed.attachments.iter().enumerate() {
        if let Some(ref sel) = selected_set {
            if !sel.contains(&fold_tr_case(&att.name)) {
                continue;
            }
        }
        let safe_name = sanitize_attachment_filename(&att.name, idx);
        let out_path = dest_dir.join(&safe_name);
        if out_path.exists() {
            return Err(format!(
                "Hedef ek dosyası zaten mevcut (üzerine yazma engellendi): {}",
                out_path.display()
            ));
        }
        targets.push((safe_name, out_path, &att.data));
    }

    let mut extracted = Vec::with_capacity(targets.len());
    for (safe_name, out_path, data) in targets {
        let mut f = File::create(&out_path)
            .map_err(|e| format!("Ek yazılamadı '{}': {}", out_path.display(), e))?;
        f.write_all(data)
            .map_err(|e| format!("Ek verisi yazılamadı '{}': {}", out_path.display(), e))?;
        extracted.push(json!({
            "name": safe_name,
            "path": out_path.to_string_lossy().to_string(),
            "size": data.len(),
        }));
    }

    Ok(json!({
        "mailPath": path.to_string_lossy().to_string(),
        "destDir": dest_dir.to_string_lossy().to_string(),
        "extractedCount": extracted.len(),
        "files": extracted,
    }))
}

// ---------- E2: Ranged full document reading ----------

pub struct ReadDocParams {
    pub path: PathBuf,
    pub page_range: Option<String>,
    pub sheet_name: Option<String>,
    pub all_sheets: bool,
    pub row_range: Option<String>,
    pub columns: Option<Vec<String>>,
    pub line_range: Option<String>,
    pub max_chars: usize,
    pub offset_chars: usize,
}

fn select_column_indices(
    headers: &[String],
    total_cols: usize,
    columns_opt: Option<&[String]>,
) -> Vec<usize> {
    let Some(req_cols) = columns_opt.filter(|c| !c.is_empty()) else {
        return (0..total_cols).collect();
    };
    let mut picked = Vec::new();
    let mut seen = BTreeSet::new();
    for spec in req_cols {
        let s = spec.trim();
        if s.is_empty() {
            continue;
        }
        if let Some(idx) = parse_col_letters_to_idx0(s) {
            if idx < total_cols && seen.insert(idx) {
                picked.push(idx);
                continue;
            }
        }
        let target = fold_tr_case(s);
        if let Some(pos) = headers.iter().position(|h| fold_tr_case(h) == target) {
            if seen.insert(pos) {
                picked.push(pos);
            }
        }
    }
    if picked.is_empty() {
        (0..total_cols).collect()
    } else {
        picked
    }
}

pub fn read_document_ranged(params: ReadDocParams) -> Result<Value, String> {
    let meta = fs::symlink_metadata(&params.path)
        .map_err(|e| format!("Dosya okunamadı: {}", e))?;
    if !meta.is_file() {
        return Err(format!("Dosya bulunamadı: {}", params.path.display()));
    }
    let size = meta.len();
    let ext = params
        .path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let max_chars = params.max_chars.clamp(256, 200_000);
    let path_str = params.path.to_string_lossy().to_string();

    if ext == "pdf" {
        let mut total_pages_seen = 0usize;
        let mut out = String::new();
        let mut pages_returned: Vec<u32> = Vec::new();
        let mut pages_no_text: Vec<u32> = Vec::new();
        let mut truncated = false;
        let mut next_offset: Option<usize> = None;

        let wanted: Option<Vec<usize>> = if let Some(ref pr) = params.page_range {
            let probe = crate::pdf_reader::extract_pdf_pages(&params.path, Some(&[]), Some(0), |_, _| false)?;
            total_pages_seen = probe.total_pages;
            Some(parse_1based_ranges(Some(pr.as_str()), probe.total_pages))
        } else {
            None
        };

        let mut hit_cap = false;
        let walk = crate::pdf_reader::extract_pdf_pages(
            &params.path,
            wanted.as_deref(),
            None,
            |pno, txt| {
                if hit_cap {
                    next_offset = Some(pno as usize);
                    return false;
                }
                let trimmed = txt.trim();
                let non_ws = trimmed.chars().filter(|c| !c.is_whitespace()).count();
                if non_ws < 10 {
                    pages_no_text.push(pno);
                }
                let block = if trimmed.is_empty() {
                    format!("[Sayfa {}]\n(metin katmanı yok)", pno)
                } else {
                    format!("[Sayfa {}]\n{}", pno, trimmed)
                };
                let add_len = block.chars().count() + if out.is_empty() { 0 } else { 2 };
                if !out.is_empty() && out.chars().count() + add_len > max_chars {
                    truncated = true;
                    next_offset = Some(pno as usize);
                    return false;
                }
                if !out.is_empty() {
                    out.push_str("\n\n");
                }
                if out.is_empty() && block.chars().count() > max_chars {
                    let (sliced, _) = utf8_truncate_with_flag(&block, max_chars);
                    out.push_str(&sliced);
                    pages_returned.push(pno);
                    truncated = true;
                    hit_cap = true;
                    return true;
                }
                out.push_str(&block);
                pages_returned.push(pno);
                true
            },
        )?;
        let total_pages = if total_pages_seen > 0 { total_pages_seen } else { walk.total_pages };

        let target_count = wanted.as_ref().map(|w| w.len()).unwrap_or(total_pages);
        let is_scanned = target_count > 0
            && !pages_returned.is_empty()
            && pages_no_text.len() == pages_returned.len()
            && pages_returned.iter().all(|p| pages_no_text.contains(p));
        let pdf_is_pdfium = walk.backend == "pdfium";
        let warning = if !pages_no_text.is_empty() {
            Some(if pdf_is_pdfium {
                format!(
                    "{} sayfada gömülü metin katmanı bulunamadı (taranmış/OCR'sız).",
                    pages_no_text.len()
                )
            } else {
                format!(
                    "{} sayfadan metin çıkarılamadı (taranmış olabilir veya PDFium yüklü değil).",
                    pages_no_text.len()
                )
            })
        } else {
            None
        };

        let mut obj = serde_json::Map::new();
        obj.insert("path".to_string(), json!(path_str));
        obj.insert("kind".to_string(), json!("pdf"));
        obj.insert("pdfEngine".to_string(), json!(walk.backend));
        obj.insert("size".to_string(), json!(size));
        obj.insert("pageCount".to_string(), json!(total_pages));
        obj.insert("pagesReturned".to_string(), json!(format_u32_ranges(&pages_returned)));
        if !pages_no_text.is_empty() {
            obj.insert("pagesNoText".to_string(), json!(format_u32_ranges(&pages_no_text)));
        }
        obj.insert("isScannedPdf".to_string(), json!(is_scanned));
        if let Some(w) = warning {
            obj.insert("warning".to_string(), json!(w));
        }
        obj.insert("text".to_string(), json!(out));
        obj.insert("truncated".to_string(), json!(truncated));
        if let Some(no) = next_offset {
            obj.insert("nextOffset".to_string(), json!(no));
        }
        return Ok(serde_json::Value::Object(obj));
    }

    if matches!(ext.as_str(), "xlsx" | "xls" | "xlsm" | "xlsb" | "ods") {
        let mut wb = open_workbook_auto(&params.path)
            .map_err(|e| format!("Excel okunamadı: {}", e))?;
        let sheet_metas_raw = wb.sheets_metadata().to_vec();
        let mut sheet_infos = Vec::new();
        let mut sheet_names_all = Vec::new();
        for sm in &sheet_metas_raw {
            sheet_names_all.push(sm.name.clone());
            let (rows, cols) = wb
                .worksheet_range(&sm.name)
                .map(|r| (r.height(), r.width()))
                .unwrap_or((0, 0));
            sheet_infos.push(json!({
                "name": sm.name,
                "rows": rows,
                "cols": cols,
                "hidden": !matches!(sm.visible, SheetVisible::Visible),
            }));
        }

        let target_sheets: Vec<String> = if params.all_sheets {
            sheet_names_all.clone()
        } else if let Some(ref req_s) = params.sheet_name {
            let trimmed = req_s.trim();
            if let Some(found) = sheet_names_all.iter().find(|n| fold_tr_case(n) == fold_tr_case(trimmed)) {
                vec![found.clone()]
            } else {
                return Err(format!("Sekme bulunamadı: '{}'", trimmed));
            }
        } else {
            sheet_names_all.iter().take(1).cloned().collect()
        };

        let mut out = String::new();
        let mut truncated = false;
        let mut next_offset: Option<usize> = None;
        let mut rows_returned = 0usize;

        for sname in &target_sheets {
            let Ok(range) = wb.worksheet_range(sname) else {
                continue;
            };
            let total_rows = range.height();
            let total_cols = range.width();
            if total_rows == 0 || total_cols == 0 {
                continue;
            }
            let first_row: Vec<String> = range
                .rows()
                .next()
                .map(|r| r.iter().map(format_calamine_cell).collect())
                .unwrap_or_default();
            let col_indices = select_column_indices(&first_row, total_cols, params.columns.as_deref());
            let target_rows = parse_1based_ranges(params.row_range.as_deref(), total_rows);

            if params.all_sheets {
                let hdr_line = format!("# {} ({}x{})\n", sname, total_rows, total_cols);
                if out.chars().count() + hdr_line.chars().count() > max_chars {
                    truncated = true;
                    break;
                }
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&hdr_line);
            }

            let all_rows_vec: Vec<&[Data]> = range.rows().collect();
            for r1 in target_rows {
                let Some(row_cells) = all_rows_vec.get(r1 - 1) else {
                    continue;
                };
                let vals: Vec<String> = col_indices
                    .iter()
                    .map(|&ci| {
                        row_cells
                            .get(ci)
                            .map(format_calamine_cell)
                            .unwrap_or_default()
                    })
                    .collect();
                let line = vals.join("\t");
                let add = line.chars().count() + 1;
                if !out.is_empty() && out.chars().count() + add > max_chars {
                    truncated = true;
                    if !params.all_sheets {
                        next_offset = Some(r1);
                    }
                    break;
                }
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(&line);
                rows_returned += 1;
            }
            if truncated {
                break;
            }
        }

        return Ok(json!({
            "path": path_str,
            "kind": "excel",
            "size": size,
            "sheets": sheet_infos,
            "activeSheet": target_sheets.first().cloned(),
            "rowsReturned": rows_returned,
            "text": out,
            "truncated": truncated,
            "nextOffset": next_offset,
        }));
    }

    if matches!(ext.as_str(), "csv" | "tsv") {
        let rows = read_delimited_table(&params.path, ext == "tsv")?;
        let total_rows = rows.len();
        let total_cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        let first_row = rows.first().cloned().unwrap_or_default();
        let col_indices = select_column_indices(&first_row, total_cols, params.columns.as_deref());
        let target_rows = parse_1based_ranges(params.row_range.as_deref(), total_rows);

        let mut out = String::new();
        let mut truncated = false;
        let mut next_offset = None;
        let mut rows_returned = 0usize;
        for r1 in target_rows {
            let row = &rows[r1 - 1];
            let vals: Vec<String> = col_indices
                .iter()
                .map(|&ci| row.get(ci).cloned().unwrap_or_default())
                .collect();
            let line = vals.join("\t");
            let add = line.chars().count() + 1;
            if !out.is_empty() && out.chars().count() + add > max_chars {
                truncated = true;
                next_offset = Some(r1);
                break;
            }
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&line);
            rows_returned += 1;
        }
        return Ok(json!({
            "path": path_str,
            "kind": ext,
            "size": size,
            "totalRows": total_rows,
            "totalCols": total_cols,
            "rowsReturned": rows_returned,
            "text": out,
            "truncated": truncated,
            "nextOffset": next_offset,
        }));
    }

    if matches!(ext.as_str(), "msg" | "eml") {
        return read_mail_structured(&params.path, max_chars);
    }

    if ext == "docx" {
        let txt = extract_docx_text(&params.path, usize::MAX / 4)?;
        let total_chars = txt.chars().count();
        let sliced: String = txt.chars().skip(params.offset_chars).take(max_chars).collect();
        let end_pos = params.offset_chars + sliced.chars().count();
        let truncated = end_pos < total_chars;
        return Ok(json!({
            "path": path_str,
            "kind": "docx",
            "size": size,
            "totalChars": total_chars,
            "text": sliced,
            "truncated": truncated,
            "nextOffset": if truncated { Some(end_pos) } else { None },
        }));
    }

    if ext == "pptx" {
        let txt = extract_pptx_text(&params.path, usize::MAX / 4)?;
        let total_chars = txt.chars().count();
        let sliced: String = txt.chars().skip(params.offset_chars).take(max_chars).collect();
        let end_pos = params.offset_chars + sliced.chars().count();
        let truncated = end_pos < total_chars;
        return Ok(json!({
            "path": path_str,
            "kind": "pptx",
            "size": size,
            "totalChars": total_chars,
            "text": sliced,
            "truncated": truncated,
            "nextOffset": if truncated { Some(end_pos) } else { None },
        }));
    }

    // Plain text / code / log / config — streaming line-by-line (no 256 KB cap)
    let file = File::open(&params.path).map_err(|e| format!("Dosya açılamadı: {}", e))?;
    let mut reader = BufReader::new(file);
    let mut lines_all: Vec<String> = Vec::new();
    let mut raw_buf = Vec::new();
    loop {
        raw_buf.clear();
        let n = reader.read_until(b'\n', &mut raw_buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        let s = String::from_utf8_lossy(&raw_buf)
            .trim_end_matches(['\r', '\n'])
            .to_string();
        lines_all.push(s);
    }
    let total_lines = lines_all.len();
    let target_lines = parse_1based_ranges(params.line_range.as_deref(), total_lines);
    let mut out = String::new();
    let mut lines_returned = 0usize;
    let mut truncated = false;
    let mut next_offset = None;

    for l1 in target_lines {
        let ln = &lines_all[l1 - 1];
        let add = ln.chars().count() + 1;
        if !out.is_empty() && out.chars().count() + add > max_chars {
            truncated = true;
            next_offset = Some(l1);
            break;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        if out.is_empty() && ln.chars().count() > max_chars {
            let (sl, _) = utf8_truncate_with_flag(ln, max_chars);
            out.push_str(&sl);
            lines_returned += 1;
            truncated = true;
            if l1 < total_lines {
                next_offset = Some(l1 + 1);
            }
            break;
        }
        out.push_str(ln);
        lines_returned += 1;
    }

    Ok(json!({
        "path": path_str,
        "kind": "text",
        "size": size,
        "lineCount": total_lines,
        "linesReturned": lines_returned,
        "text": out,
        "truncated": truncated,
        "nextOffset": next_offset,
    }))
}

// ---------- E6: describe_workbook & query_table ----------

fn is_text_like_cell(cell: &Data) -> bool {
    match cell {
        Data::String(s) => !s.trim().is_empty() && parse_numeric_flexible(s).is_none(),
        _ => false,
    }
}

fn infer_header_row_idx0_calamine(range: &Range<Data>) -> usize {
    let mut best_idx = 0usize;
    let mut best_score: isize = -1;
    for (idx, row) in range.rows().take(15).enumerate() {
        let non_empty = row.iter().filter(|c| !c.is_empty()).count();
        if non_empty < 2 {
            continue;
        }
        let text_cells = row.iter().filter(|c| is_text_like_cell(c)).count();
        let score = (text_cells as isize * 3) + non_empty as isize;
        if score > best_score {
            best_score = score;
            best_idx = idx;
        }
    }
    best_idx
}

fn infer_header_row_idx0_strings(rows: &[Vec<String>]) -> usize {
    let mut best_idx = 0usize;
    let mut best_score: isize = -1;
    for (idx, row) in rows.iter().take(15).enumerate() {
        let non_empty = row.iter().filter(|c| !c.trim().is_empty()).count();
        if non_empty < 2 {
            continue;
        }
        let text_cells = row
            .iter()
            .filter(|c| !c.trim().is_empty() && parse_numeric_flexible(c).is_none())
            .count();
        let score = (text_cells as isize * 3) + non_empty as isize;
        if score > best_score {
            best_score = score;
            best_idx = idx;
        }
    }
    best_idx
}

pub fn describe_workbook(path: &Path) -> Result<Value, String> {
    if !path.is_file() {
        return Err(format!("Dosya bulunamadı: {}", path.display()));
    }
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();

    if matches!(ext.as_str(), "csv" | "tsv") {
        let rows = read_delimited_table(path, ext == "tsv")?;
        let total_rows = rows.len();
        let total_cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        let h_idx0 = infer_header_row_idx0_strings(&rows);
        let headers = rows.get(h_idx0).cloned().unwrap_or_default();
        let sample_rows: Vec<Vec<String>> = rows.iter().skip(h_idx0 + 1).take(3).cloned().collect();
        let sheet_name = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "data".to_string());
        return Ok(json!({
            "path": path.to_string_lossy().to_string(),
            "format": ext,
            "sheetCount": 1,
            "sheets": [{
                "name": sheet_name,
                "rows": total_rows,
                "cols": total_cols,
                "hidden": false,
                "headerRow": h_idx0 + 1,
                "headers": headers,
                "sampleRows": sample_rows,
            }],
        }));
    }

    let mut wb = open_workbook_auto(path).map_err(|e| format!("Çalışma kitabı açılamadı: {}", e))?;
    let metas = wb.sheets_metadata().to_vec();
    let mut sheets_out = Vec::with_capacity(metas.len());
    for sm in metas {
        let hidden = !matches!(sm.visible, SheetVisible::Visible);
        if let Ok(range) = wb.worksheet_range(&sm.name) {
            let total_rows = range.height();
            let total_cols = range.width();
            let h_idx0 = infer_header_row_idx0_calamine(&range);
            let mut row_iter = range.rows();
            let headers: Vec<String> = row_iter
                .nth(h_idx0)
                .map(|r| r.iter().map(format_calamine_cell).collect())
                .unwrap_or_default();
            let sample_rows: Vec<Vec<String>> = range
                .rows()
                .skip(h_idx0 + 1)
                .take(3)
                .map(|r| r.iter().map(format_calamine_cell).collect())
                .collect();
            sheets_out.push(json!({
                "name": sm.name,
                "rows": total_rows,
                "cols": total_cols,
                "hidden": hidden,
                "headerRow": if total_rows > 0 { h_idx0 + 1 } else { 0 },
                "headers": headers,
                "sampleRows": sample_rows,
            }));
        } else {
            sheets_out.push(json!({
                "name": sm.name,
                "rows": 0,
                "cols": 0,
                "hidden": hidden,
                "headerRow": 0,
                "headers": [],
                "sampleRows": [],
            }));
        }
    }

    Ok(json!({
        "path": path.to_string_lossy().to_string(),
        "format": ext,
        "sheetCount": sheets_out.len(),
        "sheets": sheets_out,
    }))
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WhereClause {
    pub column: String,
    pub op: String, // "=" | "!=" | "contains" | ">" | "<" | ">=" | "<=" | "between"
    pub value: Value,
    pub value2: Option<Value>,
}

pub struct QueryTableParams {
    pub path: PathBuf,
    pub sheet: Option<String>,
    pub header_row: Option<usize>,
    pub where_clauses: Vec<WhereClause>,
    pub columns: Option<Vec<String>>,
    pub limit: usize,
    pub offset: usize,
    pub find_anywhere: Option<String>,
}

fn value_to_filter_str(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        other => other.to_string(),
    }
}

fn matches_where_clause(cell: &str, clause: &WhereClause) -> bool {
    let op = clause.op.trim().to_lowercase();
    let v1_str = value_to_filter_str(&clause.value);
    let cell_fold = fold_tr_case(cell.trim());
    let v1_fold = fold_tr_case(&v1_str);

    match op.as_str() {
        "=" | "==" | "eq" => {
            if let (Some(cn), Some(vn)) = (parse_numeric_flexible(cell), parse_numeric_flexible(&v1_str)) {
                (cn - vn).abs() < 1e-9
            } else {
                cell_fold == v1_fold
            }
        }
        "!=" | "<>" | "ne" => {
            if let (Some(cn), Some(vn)) = (parse_numeric_flexible(cell), parse_numeric_flexible(&v1_str)) {
                (cn - vn).abs() >= 1e-9
            } else {
                cell_fold != v1_fold
            }
        }
        "contains" => !v1_fold.is_empty() && cell_fold.contains(&v1_fold),
        ">" | "gt" => match (parse_numeric_flexible(cell), parse_numeric_flexible(&v1_str)) {
            (Some(cn), Some(vn)) => cn > vn,
            _ => cell.trim() > v1_str.as_str(),
        },
        "<" | "lt" => match (parse_numeric_flexible(cell), parse_numeric_flexible(&v1_str)) {
            (Some(cn), Some(vn)) => cn < vn,
            _ => cell.trim() < v1_str.as_str(),
        },
        ">=" | "gte" => match (parse_numeric_flexible(cell), parse_numeric_flexible(&v1_str)) {
            (Some(cn), Some(vn)) => cn >= vn,
            _ => cell.trim() >= v1_str.as_str(),
        },
        "<=" | "lte" => match (parse_numeric_flexible(cell), parse_numeric_flexible(&v1_str)) {
            (Some(cn), Some(vn)) => cn <= vn,
            _ => cell.trim() <= v1_str.as_str(),
        },
        "between" => {
            let v2_str = clause
                .value2
                .as_ref()
                .map(value_to_filter_str)
                .unwrap_or_default();
            if let (Some(cn), Some(n1), Some(n2)) = (
                parse_numeric_flexible(cell),
                parse_numeric_flexible(&v1_str),
                parse_numeric_flexible(&v2_str),
            ) {
                let (lo, hi) = if n1 <= n2 { (n1, n2) } else { (n2, n1) };
                cn >= lo && cn <= hi
            } else {
                let c_trim = cell.trim();
                let (lo, hi) = if v1_str <= v2_str {
                    (v1_str.as_str(), v2_str.as_str())
                } else {
                    (v2_str.as_str(), v1_str.as_str())
                };
                c_trim >= lo && c_trim <= hi
            }
        }
        _ => false,
    }
}

fn load_sheet_as_strings(wb: &mut calamine::Sheets<BufReader<File>>, sname: &str) -> Result<Vec<Vec<String>>, String> {
    let range = wb
        .worksheet_range(sname)
        .map_err(|e| format!("Sekme okunamadı '{}': {}", sname, e))?;
    Ok(range
        .rows()
        .map(|r| r.iter().map(format_calamine_cell).collect())
        .collect())
}

pub fn query_table(params: QueryTableParams) -> Result<Value, String> {
    if !params.path.is_file() {
        return Err(format!("Dosya bulunamadı: {}", params.path.display()));
    }
    let ext = params
        .path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let limit = params.limit.clamp(1, 1000);
    let is_delim = matches!(ext.as_str(), "csv" | "tsv");

    // findAnywhere across all sheets (or CSV/TSV table)
    if let Some(ref needle_raw) = params.find_anywhere {
        let needle_fold = fold_tr_case(needle_raw.trim());
        if needle_fold.is_empty() {
            return Err("findAnywhere sorgusu boş olamaz.".to_string());
        }
        let mut matches_out: Vec<Value> = Vec::new();
        let mut total_matches = 0usize;

        if is_delim {
            let rows = read_delimited_table(&params.path, ext == "tsv")?;
            let sname = params
                .path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "data".to_string());
            for (r0, row) in rows.iter().enumerate() {
                for (c0, cell) in row.iter().enumerate() {
                    if !cell.is_empty() && fold_tr_case(cell).contains(&needle_fold) {
                        total_matches += 1;
                        if total_matches > params.offset && matches_out.len() < limit {
                            let coord = format!("{}!{}{}", sname, col_idx_to_letters(c0), r0 + 1);
                            matches_out.push(json!({
                                "sheet": sname,
                                "cell": coord,
                                "row": r0 + 1,
                                "col": col_idx_to_letters(c0),
                                "value": cell,
                                "rowText": row.join("\t"),
                            }));
                        }
                    }
                }
            }
        } else {
            let mut wb = open_workbook_auto(&params.path)
                .map_err(|e| format!("Çalışma kitabı açılamadı: {}", e))?;
            let sheet_names = wb.sheet_names().to_vec();
            let scan_sheets: Vec<String> = if let Some(ref req_s) = params.sheet {
                let target = fold_tr_case(req_s.trim());
                sheet_names
                    .into_iter()
                    .filter(|s| fold_tr_case(s) == target)
                    .collect()
            } else {
                sheet_names
            };
            for sname in scan_sheets {
                let Ok(range) = wb.worksheet_range(&sname) else {
                    continue;
                };
                for (r0, row) in range.rows().enumerate() {
                    let mut formatted_row: Option<Vec<String>> = None;
                    for (c0, cell) in row.iter().enumerate() {
                        if cell.is_empty() {
                            continue;
                        }
                        let cell_str = format_calamine_cell(cell);
                        if !cell_str.is_empty() && fold_tr_case(&cell_str).contains(&needle_fold) {
                            total_matches += 1;
                            if total_matches > params.offset && matches_out.len() < limit {
                                let row_strs = formatted_row.get_or_insert_with(|| {
                                    row.iter()
                                        .take(24)
                                        .map(format_calamine_cell)
                                        .collect::<Vec<_>>()
                                });
                                let coord = format!("{}!{}{}", sname, col_idx_to_letters(c0), r0 + 1);
                                matches_out.push(json!({
                                    "sheet": sname,
                                    "cell": coord,
                                    "row": r0 + 1,
                                    "col": col_idx_to_letters(c0),
                                    "value": cell_str,
                                    "rowText": row_strs.join("\t"),
                                }));
                            }
                        }
                    }
                }
            }
        }

        let returned = matches_out.len();
        let truncated = total_matches > params.offset + returned;
        return Ok(json!({
            "path": params.path.to_string_lossy().to_string(),
            "mode": "findAnywhere",
            "query": needle_raw,
            "matchedCount": total_matches,
            "returnedCount": returned,
            "truncated": truncated,
            "nextOffset": if truncated { Some(params.offset + returned) } else { None },
            "matches": matches_out,
        }));
    }

    // Structured table query
    let (sheet_used, rows): (String, Vec<Vec<String>>) = if is_delim {
        let rows = read_delimited_table(&params.path, ext == "tsv")?;
        let sname = params
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "data".to_string());
        (sname, rows)
    } else {
        let mut wb = open_workbook_auto(&params.path)
            .map_err(|e| format!("Çalışma kitabı açılamadı: {}", e))?;
        let sheet_names = wb.sheet_names().to_vec();
        let target_sheet = if let Some(ref req_s) = params.sheet {
            let trimmed = req_s.trim();
            sheet_names
                .iter()
                .find(|s| fold_tr_case(s) == fold_tr_case(trimmed))
                .cloned()
                .ok_or_else(|| format!("Sekme bulunamadı: '{}'", trimmed))?
        } else {
            sheet_names
                .first()
                .cloned()
                .ok_or_else(|| "Çalışma kitabında sekme bulunamadı.".to_string())?
        };
        let rows = load_sheet_as_strings(&mut wb, &target_sheet)?;
        (target_sheet, rows)
    };

    if rows.is_empty() {
        return Ok(json!({
            "path": params.path.to_string_lossy().to_string(),
            "sheet": sheet_used,
            "headerRow": 0,
            "totalRows": 0,
            "matchedCount": 0,
            "returnedCount": 0,
            "truncated": false,
            "nextOffset": null,
            "tsv": "",
        }));
    }

    let h_idx0 = params
        .header_row
        .map(|r1| r1.saturating_sub(1).min(rows.len() - 1))
        .unwrap_or_else(|| infer_header_row_idx0_strings(&rows));
    let total_cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    let headers: Vec<String> = (0..total_cols)
        .map(|ci| {
            rows[h_idx0]
                .get(ci)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| col_idx_to_letters(ci))
        })
        .collect();

    // Resolve where column indices once
    let mut resolved_clauses: Vec<(usize, &WhereClause)> = Vec::with_capacity(params.where_clauses.len());
    for clause in &params.where_clauses {
        let col_spec = clause.column.trim();
        let col_fold = fold_tr_case(col_spec);
        let idx = headers
            .iter()
            .position(|h| fold_tr_case(h) == col_fold)
            .or_else(|| parse_col_letters_to_idx0(col_spec).filter(|&i| i < total_cols))
            .ok_or_else(|| format!("Sütun bulunamadı: '{}'", col_spec))?;
        resolved_clauses.push((idx, clause));
    }

    let proj_cols = select_column_indices(&headers, total_cols, params.columns.as_deref());
    let proj_headers: Vec<String> = proj_cols.iter().map(|&ci| headers[ci].clone()).collect();

    let mut matched_count = 0usize;
    let mut tsv_lines = Vec::new();
    tsv_lines.push(proj_headers.join("\t"));
    let mut returned_count = 0usize;

    for row in rows.iter().skip(h_idx0 + 1) {
        if row.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        let pass = resolved_clauses.iter().all(|(ci, cl)| {
            let val = row.get(*ci).map(|s| s.as_str()).unwrap_or("");
            matches_where_clause(val, cl)
        });
        if !pass {
            continue;
        }
        matched_count += 1;
        if matched_count > params.offset && returned_count < limit {
            let line: Vec<String> = proj_cols
                .iter()
                .map(|&ci| row.get(ci).cloned().unwrap_or_default())
                .collect();
            tsv_lines.push(line.join("\t"));
            returned_count += 1;
        }
    }

    let truncated = matched_count > params.offset + returned_count;
    Ok(json!({
        "path": params.path.to_string_lossy().to_string(),
        "sheet": sheet_used,
        "headerRow": h_idx0 + 1,
        "totalRows": rows.len().saturating_sub(h_idx0 + 1),
        "matchedCount": matched_count,
        "returnedCount": returned_count,
        "truncated": truncated,
        "nextOffset": if truncated { Some(params.offset + returned_count) } else { None },
        "tsv": tsv_lines.join("\n"),
    }))
}

// ---------- E4: find_in_documents ----------

pub struct FindInDocsParams {
    pub paths: Option<Vec<PathBuf>>,
    pub root: Option<PathBuf>,
    pub extensions: Vec<String>,
    pub queries: Vec<String>,
    pub use_regex: bool,
    pub case_insensitive: bool,
    pub max_hits_per_file: usize,
    pub max_hits: usize,
    pub context_chars: usize,
    pub max_pages_per_pdf: Option<usize>,
    pub max_sheets: Option<usize>,
    pub max_rows_per_sheet: Option<usize>,
    pub max_file_bytes: Option<u64>,
    pub max_plain_read_bytes: Option<usize>,
    pub time_budget_ms: Option<u64>,
    pub max_chars: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DocHit {
    pub(crate) query: String,
    pub(crate) path: String,
    pub(crate) location: String,
    pub(crate) snippet: String,
}

fn find_all_spans(matcher: &SearchMatcher, haystack: &str, max_take: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    if haystack.is_empty() || max_take == 0 {
        return out;
    }
    match matcher {
        SearchMatcher::Regex(re) => {
            for m in re.find_iter(haystack).take(max_take) {
                out.push((m.start(), m.end()));
            }
        }
        SearchMatcher::Literal {
            raw,
            lower,
            case_sensitive,
        } => {
            if *case_sensitive {
                let mut pos = 0usize;
                while out.len() < max_take && pos <= haystack.len() {
                    if let Some(rel) = haystack[pos..].find(raw.as_str()) {
                        let s = pos + rel;
                        let e = s + raw.len();
                        out.push((s, e));
                        pos = e.max(pos + 1);
                    } else {
                        break;
                    }
                }
            } else {
                let (folded, byte_map) = fold_tr_with_byte_map(haystack);
                let mut pos = 0usize;
                while out.len() < max_take && pos <= folded.len() {
                    if let Some(rel) = folded[pos..].find(lower.as_str()) {
                        let fs = pos + rel;
                        let fe = (fs + lower.len()).min(folded.len());
                        let mut orig_start = byte_map[fs];
                        while orig_start < haystack.len() && !haystack.is_char_boundary(orig_start) {
                            orig_start -= 1;
                        }
                        let mut orig_end = byte_map[fe];
                        while orig_end < haystack.len() && !haystack.is_char_boundary(orig_end) {
                            orig_end += 1;
                        }
                        out.push((orig_start, orig_end));
                        pos = fe.max(pos + 1);
                    } else {
                        break;
                    }
                }
            }
        }
    }
    out
}

pub(crate) fn build_context_snippet(text: &str, start: usize, end: usize, ctx_chars: usize) -> String {
    let mut lo = start.saturating_sub(ctx_chars / 2);
    while lo > 0 && !text.is_char_boundary(lo) {
        lo -= 1;
    }
    let mut hi = (end + ctx_chars / 2 + 20).min(text.len());
    while hi < text.len() && !text.is_char_boundary(hi) {
        hi += 1;
    }
    let slice = text[lo..hi].replace(['\r', '\n', '\t'], " ");
    let trimmed = slice.split_whitespace().collect::<Vec<_>>().join(" ");
    let (capped, was_cut) = utf8_truncate_with_flag(&trimmed, ctx_chars.max(24));
    let prefix = if lo > 0 { "…" } else { "" };
    let suffix = if hi < text.len() || was_cut { "…" } else { "" };
    format!("{}{}{}", prefix, capped, suffix)
}

#[derive(Default)]
struct PerFileScanResult {
    hits: Vec<DocHit>,
    content_searched: bool,
    per_file_cap_hit: bool,
    unreadable_ext: Option<String>,
    skipped_unsupported_ext: Option<String>,
    pdf_engine: Option<&'static str>,
    pdf_pages_searched: usize,
    pdf_pages_no_text: usize,
    pdf_pages_beyond_limit: usize,
    pdf_scanned_no_text: bool,
    sheets_searched: usize,
    sheets_beyond_limit: usize,
    sheets_row_truncated: bool,
    plain_bytes_truncated: bool,
}

pub(crate) struct PerFileHitTracker {
    pub(crate) hits: Vec<DocHit>,
    counts: Vec<usize>,
    globally_skipped: Vec<bool>,
    max_per_query: usize,
    pub(crate) cap_truncated: bool,
}

impl PerFileHitTracker {
    pub(crate) fn new(query_count: usize, max_per_query: usize, skip_queries: &[bool]) -> Self {
        let mut counts = vec![0usize; query_count];
        let mut globally_skipped = vec![false; query_count];
        for qi in 0..query_count {
            if skip_queries.get(qi).copied().unwrap_or(false) {
                counts[qi] = max_per_query;
                globally_skipped[qi] = true;
            }
        }
        Self {
            hits: Vec::new(),
            counts,
            globally_skipped,
            max_per_query,
            cap_truncated: false,
        }
    }

    pub(crate) fn is_skipped(&self, qi: usize) -> bool {
        self.globally_skipped.get(qi).copied().unwrap_or(false)
    }

    pub(crate) fn remaining_for(&self, qi: usize) -> usize {
        self.max_per_query.saturating_sub(self.counts[qi])
    }

    pub(crate) fn all_capped(&self) -> bool {
        !self.counts.is_empty() && self.counts.iter().all(|&c| c >= self.max_per_query)
    }

    pub(crate) fn mark_early_stop(&mut self) {
        if self
            .counts
            .iter()
            .enumerate()
            .any(|(i, &c)| !self.globally_skipped[i] && c >= self.max_per_query)
        {
            self.cap_truncated = true;
        }
    }

    pub(crate) fn record_hit(
        &mut self,
        qi: usize,
        disp_path: &str,
        ctx_chars: usize,
        query: &str,
        loc: String,
        hay: &str,
        s: usize,
        e: usize,
    ) {
        if self.globally_skipped[qi] {
            return;
        }
        if self.counts[qi] < self.max_per_query {
            self.counts[qi] += 1;
            self.hits.push(DocHit {
                query: query.to_string(),
                path: disp_path.to_string(),
                location: loc,
                snippet: build_context_snippet(hay, s, e, ctx_chars),
            });
        } else {
            self.cap_truncated = true;
        }
    }
}

fn scan_single_file_multi(
    path: &Path,
    disp_path: &str,
    ext: &str,
    matchers: &[(String, SearchMatcher)],
    params: &FindInDocsParams,
    skip_queries: &[bool],
) -> PerFileScanResult {
    let mut res = PerFileScanResult::default();
    let max_per_file = params.max_hits_per_file;
    let mut tracker = PerFileHitTracker::new(matchers.len(), max_per_file, skip_queries);

    match ext {
        "txt" | "md" | "json" | "csv" | "tsv" | "xml" | "html" | "htm" | "log" | "yml"
        | "yaml" | "toml" | "ini" | "cfg" | "py" | "ts" | "tsx" | "js" | "jsx" | "rs" | "css"
        | "sql" | "sh" | "ps1" => {
            let ext_lbl = format!(".{}", ext);
            let Ok(f) = File::open(path) else {
                res.unreadable_ext = Some(ext_lbl);
                return res;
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
                        if tracker.all_capped() {
                            tracker.mark_early_stop();
                            break;
                        }
                        if let Some(limit) = params.max_plain_read_bytes {
                            if bytes_read >= limit {
                                res.plain_bytes_truncated = true;
                                break;
                            }
                            if bytes_read + n > limit {
                                line_buf.truncate(limit - bytes_read);
                                res.plain_bytes_truncated = true;
                            }
                        }
                        bytes_read += n;
                        line_no += 1;
                        let line_cow = String::from_utf8_lossy(&line_buf);
                        let line = line_cow.trim_end_matches(['\r', '\n']);
                        for (qi, (q_str, m)) in matchers.iter().enumerate() {
                            if tracker.is_skipped(qi) {
                                continue;
                            }
                            let want = tracker.remaining_for(qi).saturating_add(1);
                            for (s, e) in find_all_spans(m, line, want) {
                                tracker.record_hit(
                                    qi,
                                    disp_path,
                                    params.context_chars,
                                    q_str,
                                    format!("l.{}", line_no),
                                    line,
                                    s,
                                    e,
                                );
                            }
                        }
                    }
                    Err(_) => {
                        if line_no == 0 {
                            res.unreadable_ext = Some(ext_lbl);
                            return res;
                        }
                        break;
                    }
                }
            }
            res.content_searched = true;
            res.hits = tracker.hits;
            res.per_file_cap_hit = tracker.cap_truncated;
        }
        "pdf" => {
            let mut total_non_ws = 0usize;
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
                        return true;
                    }
                    if tracker.all_capped() {
                        tracker.mark_early_stop();
                        return false;
                    }
                    for (qi, (q_str, m)) in matchers.iter().enumerate() {
                        if tracker.is_skipped(qi) {
                            continue;
                        }
                        let want = tracker.remaining_for(qi).saturating_add(1);
                        for (s, e) in find_all_spans(m, &txt, want) {
                            tracker.record_hit(
                                qi,
                                disp_path,
                                params.context_chars,
                                q_str,
                                format!("s.{}", pno),
                                &txt,
                                s,
                                e,
                            );
                        }
                    }
                    true
                },
            );
            match walk_res {
                Ok(summary) => {
                    res.content_searched = true;
                    res.pdf_engine = Some(summary.backend);
                    res.pdf_pages_searched = summary.pages_visited;
                    res.pdf_pages_no_text = pages_no_text;
                    res.pdf_pages_beyond_limit = summary.pages_beyond_limit;
                    res.hits = tracker.hits;
                    res.per_file_cap_hit = tracker.cap_truncated;
                    if summary.total_pages > 0 && res.hits.is_empty() && total_non_ws < 20 {
                        res.pdf_scanned_no_text = true;
                    }
                }
                Err(_) => {
                    res.unreadable_ext = Some(".pdf".to_string());
                }
            }
        }
        "xlsx" | "xlsm" => {
            if let Ok(st) = crate::xlsx_stream::stream_xlsx_find_multi(
                path,
                disp_path,
                matchers,
                max_per_file,
                params.context_chars,
                params.max_sheets,
                params.max_rows_per_sheet,
                skip_queries,
            ) {
                res.content_searched = true;
                res.sheets_searched = st.sheets_searched;
                res.sheets_beyond_limit = st.sheets_beyond_limit;
                res.sheets_row_truncated = st.sheets_row_truncated;
                res.per_file_cap_hit = st.per_file_cap_hit;
                res.hits = st.hits;
                return res;
            }
            let _guard = crate::xlsx_stream::CALAMINE_EXCEL_LOCK.lock().ok();
            let Ok(mut wb) = open_workbook_auto(path) else {
                res.unreadable_ext = Some(format!(".{}", ext));
                return res;
            };
            res.content_searched = true;
            let sheet_names = wb.sheet_names().to_vec();
            let take_sheets = params.max_sheets.unwrap_or(sheet_names.len());
            if sheet_names.len() > take_sheets {
                res.sheets_beyond_limit += sheet_names.len() - take_sheets;
            }
            for sname in sheet_names.into_iter().take(take_sheets) {
                res.sheets_searched += 1;
                let Ok(range) = wb.worksheet_range(&sname) else {
                    continue;
                };
                let total_rows = range.height();
                let take_rows = params.max_rows_per_sheet.unwrap_or(total_rows);
                if total_rows > take_rows {
                    res.sheets_row_truncated = true;
                }
                if tracker.all_capped() {
                    tracker.mark_early_stop();
                    continue;
                }
                for (r0, row) in range.rows().take(take_rows).enumerate() {
                    if tracker.all_capped() {
                        tracker.mark_early_stop();
                        break;
                    }
                    for (c0, cell) in row.iter().enumerate() {
                        if cell.is_empty() {
                            continue;
                        }
                        if tracker.all_capped() {
                            tracker.mark_early_stop();
                            break;
                        }
                        let cell_str = format_calamine_cell(cell);
                        if cell_str.is_empty() {
                            continue;
                        }
                        for (qi, (q_str, m)) in matchers.iter().enumerate() {
                            if tracker.is_skipped(qi) {
                                continue;
                            }
                            if let Some((s, e)) = m.find_span(&cell_str) {
                                tracker.record_hit(
                                    qi,
                                    disp_path,
                                    params.context_chars,
                                    q_str,
                                    format!("{}!{}{}", sname, col_idx_to_letters(c0), r0 + 1),
                                    &cell_str,
                                    s,
                                    e,
                                );
                            }
                        }
                    }
                }
            }
            res.hits = tracker.hits;
            res.per_file_cap_hit = tracker.cap_truncated;
        }
        "xls" | "xlsb" | "ods" => {
            let _guard = crate::xlsx_stream::CALAMINE_EXCEL_LOCK.lock().ok();
            let Ok(mut wb) = open_workbook_auto(path) else {
                res.unreadable_ext = Some(format!(".{}", ext));
                return res;
            };
            res.content_searched = true;
            let sheet_names = wb.sheet_names().to_vec();
            let take_sheets = params.max_sheets.unwrap_or(sheet_names.len());
            if sheet_names.len() > take_sheets {
                res.sheets_beyond_limit += sheet_names.len() - take_sheets;
            }
            for sname in sheet_names.into_iter().take(take_sheets) {
                res.sheets_searched += 1;
                let Ok(range) = wb.worksheet_range(&sname) else {
                    continue;
                };
                let total_rows = range.height();
                let take_rows = params.max_rows_per_sheet.unwrap_or(total_rows);
                if total_rows > take_rows {
                    res.sheets_row_truncated = true;
                }
                if tracker.all_capped() {
                    tracker.mark_early_stop();
                    continue;
                }
                for (r0, row) in range.rows().take(take_rows).enumerate() {
                    if tracker.all_capped() {
                        tracker.mark_early_stop();
                        break;
                    }
                    for (c0, cell) in row.iter().enumerate() {
                        if cell.is_empty() {
                            continue;
                        }
                        if tracker.all_capped() {
                            tracker.mark_early_stop();
                            break;
                        }
                        let cell_str = format_calamine_cell(cell);
                        if cell_str.is_empty() {
                            continue;
                        }
                        for (qi, (q_str, m)) in matchers.iter().enumerate() {
                            if tracker.is_skipped(qi) {
                                continue;
                            }
                            if let Some((s, e)) = m.find_span(&cell_str) {
                                tracker.record_hit(
                                    qi,
                                    disp_path,
                                    params.context_chars,
                                    q_str,
                                    format!("{}!{}{}", sname, col_idx_to_letters(c0), r0 + 1),
                                    &cell_str,
                                    s,
                                    e,
                                );
                            }
                        }
                    }
                }
            }
            res.hits = tracker.hits;
            res.per_file_cap_hit = tracker.cap_truncated;
        }
        "docx" => {
            match extract_docx_text(path, 2_000_000) {
                Ok(txt) => {
                    res.content_searched = true;
                    for (idx, line) in txt.lines().enumerate() {
                        if tracker.all_capped() {
                            tracker.mark_early_stop();
                            break;
                        }
                        for (qi, (q_str, m)) in matchers.iter().enumerate() {
                            if tracker.is_skipped(qi) {
                                continue;
                            }
                            let want = tracker.remaining_for(qi).saturating_add(1);
                            for (s, e) in find_all_spans(m, line, want) {
                                tracker.record_hit(
                                    qi,
                                    disp_path,
                                    params.context_chars,
                                    q_str,
                                    format!("p.{}", idx + 1),
                                    line,
                                    s,
                                    e,
                                );
                            }
                        }
                    }
                    res.hits = tracker.hits;
                    res.per_file_cap_hit = tracker.cap_truncated;
                }
                Err(_) => {
                    res.unreadable_ext = Some(".docx".to_string());
                }
            }
        }
        "pptx" => {
            match extract_pptx_text(path, 2_000_000) {
                Ok(txt) => {
                    res.content_searched = true;
                    for (qi, (q_str, m)) in matchers.iter().enumerate() {
                        if tracker.is_skipped(qi) {
                            continue;
                        }
                        let want = tracker.remaining_for(qi).saturating_add(1);
                        for (s, e) in find_all_spans(m, &txt, want) {
                            tracker.record_hit(
                                qi,
                                disp_path,
                                params.context_chars,
                                q_str,
                                "sl".to_string(),
                                &txt,
                                s,
                                e,
                            );
                        }
                    }
                    res.hits = tracker.hits;
                    res.per_file_cap_hit = tracker.cap_truncated;
                }
                Err(_) => {
                    res.unreadable_ext = Some(".pptx".to_string());
                }
            }
        }
        "msg" | "eml" => {
            match extract_mail_searchable_text(path, ext) {
                Ok(txt) => {
                    res.content_searched = true;
                    for (idx, line) in txt.lines().enumerate() {
                        if tracker.all_capped() {
                            tracker.mark_early_stop();
                            break;
                        }
                        for (qi, (q_str, m)) in matchers.iter().enumerate() {
                            if tracker.is_skipped(qi) {
                                continue;
                            }
                            let loc = if idx <= 5 {
                                "mail:header".to_string()
                            } else {
                                format!("mail:l.{}", idx + 1)
                            };
                            let want = tracker.remaining_for(qi).saturating_add(1);
                            for (s, e) in find_all_spans(m, line, want) {
                                tracker.record_hit(
                                    qi,
                                    disp_path,
                                    params.context_chars,
                                    q_str,
                                    loc.clone(),
                                    line,
                                    s,
                                    e,
                                );
                            }
                        }
                    }
                    res.hits = tracker.hits;
                    res.per_file_cap_hit = tracker.cap_truncated;
                }
                Err(_) => {
                    res.unreadable_ext = Some(format!(".{}", ext));
                }
            }
        }
        other => {
            res.skipped_unsupported_ext = Some(if other.is_empty() {
                "(uzantısız)".to_string()
            } else {
                format!(".{}", other)
            });
        }
    }

    res
}

fn push_sample(samples: &mut Vec<String>, val: String) {
    if samples.len() < 3 && !samples.contains(&val) {
        samples.push(val);
    }
}

fn find_in_docs_common_root(paths: &[PathBuf]) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = paths
        .iter()
        .filter_map(|p| if p.is_dir() { Some(p.clone()) } else { p.parent().map(|pp| pp.to_path_buf()) })
        .collect();
    let first = dirs.pop()?;
    let mut common = first;
    for d in dirs {
        while !d.starts_with(&common) {
            if !common.pop() {
                return None;
            }
        }
    }
    Some(common)
}

pub fn find_in_documents(params: FindInDocsParams) -> Result<Value, String> {
    let t0 = Instant::now();
    if params.queries.is_empty() {
        return Err("En az bir arama sorgusu ('queries') verilmelidir.".to_string());
    }
    let case_sensitive = !params.case_insensitive;
    let mut matchers = Vec::with_capacity(params.queries.len());
    for q in &params.queries {
        if let Some(m) = SearchMatcher::build(q, params.use_regex, case_sensitive)? {
            matchers.push((q.clone(), m));
        }
    }
    if matchers.is_empty() {
        return Err("Geçerli arama sorgusu bulunamadı.".to_string());
    }

    let ext_filter: Vec<String> = params
        .extensions
        .iter()
        .map(|e| e.trim().trim_start_matches('.').to_lowercase())
        .filter(|e| !e.is_empty())
        .collect();

    let mut candidate_paths: Vec<PathBuf> = Vec::new();
    let root_ref = params.root.as_deref();
    if let Some(ref paths) = params.paths {
        for p in paths {
            if p.is_file() {
                candidate_paths.push(p.clone());
            } else if p.is_dir() {
                let walker = WalkDir::new(p)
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
                        candidate_paths.push(ent.path());
                    }
                }
            }
        }
    } else if let Some(root) = root_ref {
        if !root.is_dir() {
            return Err(format!("Klasör bulunamadı: {}", root.display()));
        }
        let walker = WalkDir::new(root)
            .follow_links(false)
            .skip_hidden(false)
            .process_read_dir(|_d, _p, _s, children| {
                children.retain(|res| match res {
                    Ok(ent) => {
                        let nm = ent.file_name.to_string_lossy();
                        !(ent.file_type.is_dir() && is_ignored_system_dir(&nm)) && !nm.starts_with('.')
                    }
                    Err(_) => false,
                });
            });
        for ent in walker.into_iter().flatten() {
            if ent.depth > 0 && ent.file_type.is_file() {
                candidate_paths.push(ent.path());
            }
        }
    } else {
        return Err("'paths' veya 'root' verilmelidir.".to_string());
    }

    let mut coverage = SearchCoverage::default();
    let mut normal_files: Vec<(PathBuf, String, String)> = Vec::new();
    let mut large_files: Vec<(PathBuf, String, String)> = Vec::new();
    let common_base = if root_ref.is_none() {
        find_in_docs_common_root(&candidate_paths)
    } else {
        None
    };
    let rel_base = root_ref.or(common_base.as_deref());
    const LARGE_FILE_THRESHOLD: u64 = 10 * 1024 * 1024;

    for p in candidate_paths {
        let Ok(meta) = fs::symlink_metadata(&p) else {
            continue;
        };
        let fname = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if is_hidden_entry(&fname, &meta) || !meta.is_file() {
            continue;
        }
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if !ext_filter.is_empty() && !ext_filter.contains(&ext) {
            continue;
        }
        let disp = relative_display_path(&p, rel_base);
        coverage.files_seen += 1;
        if is_cloud_placeholder_meta(&meta) {
            coverage.skipped_cloud += 1;
            push_sample(&mut coverage.skipped_cloud_samples, disp);
            continue;
        }
        if let Some(max_b) = params.max_file_bytes {
            if meta.len() > max_b {
                coverage.skipped_too_large += 1;
                push_sample(&mut coverage.skipped_too_large_samples, disp);
                continue;
            }
        }
        let is_excel_ext = matches!(ext.as_str(), "xlsx" | "xlsm" | "xls" | "xlsb" | "ods");
        if is_excel_ext || meta.len() > LARGE_FILE_THRESHOLD {
            large_files.push((p, disp, ext));
        } else {
            normal_files.push((p, disp, ext));
        }
    }

    let mut incomplete = false;
    let chunk_size = 16usize;
    let mut all_hits: Vec<DocHit> = Vec::new();
    let mut skipped_scanned_pdf_count = 0usize;
    let mut per_file_cap_files = 0usize;
    let mut global_query_counts = vec![0usize; matchers.len()];
    let mut skip_queries = vec![false; matchers.len()];
    let mut global_cap_truncated = false;

    fn merge_per_file_scan(
        coverage: &mut SearchCoverage,
        skipped_scanned_pdf_count: &mut usize,
        per_file_cap_files: &mut usize,
        global_query_counts: &mut [usize],
        matchers: &[(String, SearchMatcher)],
        all_hits: &mut Vec<DocHit>,
        disp: String,
        r: PerFileScanResult,
    ) {
        if r.content_searched {
            coverage.files_content_searched += 1;
        }
        if r.per_file_cap_hit {
            *per_file_cap_files += 1;
        }
        if let Some(bad_ext) = r.unreadable_ext {
            coverage.files_unreadable += 1;
            *coverage.files_unreadable_by_ext.entry(bad_ext).or_insert(0) += 1;
            push_sample(&mut coverage.files_unreadable_samples, disp.clone());
        }
        if let Some(uext) = r.skipped_unsupported_ext {
            *coverage.skipped_unsupported_type.entry(uext).or_insert(0) += 1;
        }
        if let Some(eng) = r.pdf_engine {
            coverage.pdf_engine = Some(eng.to_string());
        }
        coverage.pdf_pages_searched += r.pdf_pages_searched;
        if r.pdf_pages_no_text > 0 {
            coverage.pdf_pages_no_text += r.pdf_pages_no_text;
            push_sample(&mut coverage.pdf_pages_no_text_samples, disp.clone());
        }
        if r.pdf_scanned_no_text {
            *skipped_scanned_pdf_count += 1;
        }
        if r.pdf_pages_beyond_limit > 0 {
            coverage.pdf_pages_beyond_limit += r.pdf_pages_beyond_limit;
            push_sample(&mut coverage.pdf_pages_beyond_limit_samples, disp.clone());
        }
        coverage.sheets_searched += r.sheets_searched;
        if r.sheets_beyond_limit > 0 {
            coverage.sheets_beyond_limit += r.sheets_beyond_limit;
            push_sample(&mut coverage.sheets_beyond_limit_samples, disp.clone());
        }
        if r.sheets_row_truncated {
            coverage.sheets_row_truncated += 1;
            push_sample(&mut coverage.sheets_row_truncated_samples, disp.clone());
        }
        if r.plain_bytes_truncated {
            coverage.plain_bytes_truncated += 1;
            push_sample(&mut coverage.plain_bytes_truncated_samples, disp);
        }
        for h in r.hits {
            if let Some(qi) = matchers.iter().position(|(q, _)| q == &h.query) {
                global_query_counts[qi] += 1;
            }
            all_hits.push(h);
        }
    }

    let normal_chunks: Vec<&[(PathBuf, String, String)]> = normal_files.chunks(chunk_size).collect();
    for (ci, chunk) in normal_chunks.iter().enumerate() {
        if let Some(budget) = params.time_budget_ms {
            if t0.elapsed().as_millis() as u64 >= budget {
                incomplete = true;
                break;
            }
        }
        let chunk_res: Vec<(String, PerFileScanResult)> = chunk
            .par_iter()
            .map(|(p, disp, ext)| {
                let r = scan_single_file_multi(p, disp, ext, &matchers, &params, &skip_queries);
                (disp.clone(), r)
            })
            .collect();

        for (disp, r) in chunk_res {
            merge_per_file_scan(
                &mut coverage,
                &mut skipped_scanned_pdf_count,
                &mut per_file_cap_files,
                &mut global_query_counts,
                &matchers,
                &mut all_hits,
                disp,
                r,
            );
        }
        for qi in 0..skip_queries.len() {
            if global_query_counts[qi] >= params.max_hits {
                skip_queries[qi] = true;
            }
        }
        let has_more_files = ci + 1 < normal_chunks.len() || !large_files.is_empty();
        if has_more_files && skip_queries.iter().any(|&s| s) {
            global_cap_truncated = true;
        }
        if skip_queries.iter().all(|&s| s) {
            break;
        }
    }

    // Large files (>10 MiB) run serially one-by-one so concurrent buffers never spike memory
    if !incomplete && !skip_queries.iter().all(|&s| s) {
        for (li, (p, disp, ext)) in large_files.iter().enumerate() {
            if let Some(budget) = params.time_budget_ms {
                if t0.elapsed().as_millis() as u64 >= budget {
                    incomplete = true;
                    break;
                }
            }
            let r = scan_single_file_multi(p, disp, ext, &matchers, &params, &skip_queries);
            merge_per_file_scan(
                &mut coverage,
                &mut skipped_scanned_pdf_count,
                &mut per_file_cap_files,
                &mut global_query_counts,
                &matchers,
                &mut all_hits,
                disp.clone(),
                r,
            );
            for qi in 0..skip_queries.len() {
                if global_query_counts[qi] >= params.max_hits {
                    skip_queries[qi] = true;
                }
            }
            let has_more_large = li + 1 < large_files.len();
            if has_more_large && skip_queries.iter().any(|&s| s) {
                global_cap_truncated = true;
            }
            if skip_queries.iter().all(|&s| s) {
                break;
            }
        }
    }

    let total_found = all_hits.len();
    let mut hit_truncated = global_cap_truncated || per_file_cap_files > 0;
    if total_found > params.max_hits {
        hit_truncated = true;
    }
    if matchers.len() > 1 && all_hits.len() > 1 {
        // Always interleave round-robin across query buckets so maxHits OR maxChars truncation stays fair.
        let cap = params.max_hits.min(all_hits.len());
        let mut buckets: Vec<std::collections::VecDeque<DocHit>> =
            (0..matchers.len()).map(|_| std::collections::VecDeque::new()).collect();
        for h in all_hits.drain(..) {
            let qi = matchers.iter().position(|(q, _)| q == &h.query).unwrap_or(0);
            buckets[qi].push_back(h);
        }
        while all_hits.len() < cap {
            let mut progressed = false;
            for b in &mut buckets {
                if let Some(h) = b.pop_front() {
                    all_hits.push(h);
                    progressed = true;
                    if all_hits.len() >= cap {
                        break;
                    }
                }
            }
            if !progressed {
                break;
            }
        }
    } else if all_hits.len() > params.max_hits {
        all_hits.truncate(params.max_hits);
    }

    // Build compact TSV/line representation bounded by maxChars (default 4000)
    let mut compact_lines: Vec<String> = Vec::with_capacity(all_hits.len());
    let mut returned_query_counts = vec![0usize; matchers.len()];
    let mut chars_truncated = false;
    let mut chars_used = 0usize;
    let overhead_budget = 650usize + matchers.len() * 55;
    let body_budget = params.max_chars.saturating_sub(overhead_budget).max(500);
    for h in &all_hits {
        let line = format!("{}\t{}\t{}\t{}", h.query, h.path, h.location, h.snippet);
        let lchars = line.chars().count() + 1;
        if !compact_lines.is_empty() && chars_used + lchars > body_budget {
            hit_truncated = true;
            chars_truncated = true;
            break;
        }
        chars_used += lchars;
        if let Some(qi) = matchers.iter().position(|(q, _)| q == &h.query) {
            returned_query_counts[qi] += 1;
        }
        compact_lines.push(line);
    }

    let mut warnings = Vec::new();
    let pdf_is_pdfium = coverage
        .pdf_engine
        .as_deref()
        .unwrap_or_else(|| crate::pdf_reader::pdf_backend_name())
        == "pdfium";
    if coverage.files_unreadable > 0 {
        warnings.push(format!(
            "{} dosya okunamadı veya bozuk olduğu için içerik aramasına girmedi.",
            coverage.files_unreadable
        ));
    }
    if coverage.pdf_pages_no_text > 0 {
        let msg = if pdf_is_pdfium {
            format!(
                "{} PDF sayfasında ({} dosya) metin katmanı bulunamadı (taranmış/OCR'sız).",
                coverage.pdf_pages_no_text, skipped_scanned_pdf_count
            )
        } else {
            format!(
                "{} PDF sayfasından ({} dosya) metin çıkarılamadı (taranmış olabilir veya PDFium yüklü değil).",
                coverage.pdf_pages_no_text, skipped_scanned_pdf_count
            )
        };
        warnings.push(msg);
    }
    if coverage.skipped_too_large > 0 {
        warnings.push(format!(
            "{} dosya boyut sınırı nedeniyle atlandı.",
            coverage.skipped_too_large
        ));
    }
    if coverage.pdf_pages_beyond_limit > 0 {
        warnings.push(format!(
            "{} PDF sayfası sayfa sınırı dışında kaldı.",
            coverage.pdf_pages_beyond_limit
        ));
    }
    if coverage.sheets_beyond_limit > 0 || coverage.sheets_row_truncated > 0 {
        warnings.push(format!(
            "Excel kapsam sınırı: {} sekme atlandı, {} dosyada satır sınırı aşıldı.",
            coverage.sheets_beyond_limit, coverage.sheets_row_truncated
        ));
    }
    if coverage.skipped_cloud > 0 {
        warnings.push(format!(
            "{} OneDrive bulut taslağı indirilmeden atlandı.",
            coverage.skipped_cloud
        ));
    }
    if per_file_cap_files > 0 {
        warnings.push(format!(
            "Dosya/sorgu başına isabet sınırı ({}) {} dosyada doldu; tam sonuç için maxHitsPerFile değerini artırın.",
            params.max_hits_per_file, per_file_cap_files
        ));
    }
    if global_cap_truncated || total_found > params.max_hits {
        warnings.push(format!(
            "Toplam isabet sınırı ({}) dolduğu için sonuçlar kısaltıldı.",
            params.max_hits
        ));
    }
    if chars_truncated {
        warnings.push(format!(
            "Çıktı karakter bütçesi ({}) dolduğu için {} isabetten {} tanesi döndürüldü; daha fazla sonuç için maxChars değerini artırın.",
            params.max_chars,
            total_found,
            compact_lines.len()
        ));
    }
    if incomplete {
        warnings.push("Zaman bütçesi dolduğu için arama kısmi sonuçlarla durduruldu.".to_string());
    }

    let query_stats: Vec<Value> = matchers
        .iter()
        .enumerate()
        .map(|(qi, (q, _))| {
            json!({
                "query": q,
                "matched": global_query_counts[qi],
                "returned": returned_query_counts[qi],
            })
        })
        .collect();

    Ok(json!({
        "root": root_ref.map(|r| r.to_string_lossy().to_string()),
        "matchedCount": total_found,
        "returnedCount": compact_lines.len(),
        "truncated": hit_truncated,
        "incomplete": incomplete,
        "elapsedMs": t0.elapsed().as_millis() as u64,
        "hitsTsv": compact_lines.join("\n"),
        "queryStats": query_stats,
        "warnings": warnings,
        "coverage": coverage,
    }))
}
