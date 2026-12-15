use crate::fs_utils::is_cloud_placeholder_meta;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use regex::Regex;
use serde::{Deserialize, Serialize};
use sevenz_rust::{
    lzma::LZMA2Options, AesEncoderOptions, Password as SevenZPassword, SevenZArchiveEntry,
    SevenZMethod, SevenZReader, SevenZWriter,
};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use zip::result::ZipError;
use zip::write::FileOptions;
use zip::{AesMode, CompressionMethod, ZipArchive, ZipWriter};

const MAX_INSPECT_ENTRIES: usize = 3000;
const MAX_PREVIEW_EXTRACT_BYTES: u64 = 25 * 1024 * 1024;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveInspectEntry {
    pub name: String,
    pub size: u64,
    pub compressed_size: u64,
    pub is_dir: bool,
    pub encrypted: bool,
    pub modified: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveInspectResult {
    pub path: String,
    pub format: String,
    pub encrypted: bool,
    pub needs_password: bool,
    pub is_split: bool,
    pub split_part_count: usize,
    pub total_files: usize,
    pub total_dirs: usize,
    pub total_uncompressed_bytes: u64,
    pub total_compressed_bytes: u64,
    pub archive_file_size: u64,
    pub compression_ratio_pct: f64,
    pub entries: Vec<ArchiveInspectEntry>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveCreateParams {
    pub sources: Vec<String>,
    pub dest_path: String,
    pub format: String, // "zip" | "7z" | "tar.gz"
    pub level: u8,      // 0 | 3 | 6 | 9
    pub password: Option<String>,
    pub split_size_mb: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveCreateResult {
    pub output_paths: Vec<String>,
    pub total_input_bytes: u64,
    pub total_output_bytes: u64,
    pub savings_pct: f64,
    pub file_count: usize,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveExtractParams {
    pub archive_path: String,
    pub dest_dir: Option<String>,
    pub selected_entries: Option<Vec<String>>,
    pub password: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveExtractResult {
    pub dest_dir: String,
    pub extracted_files: usize,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveTestResult {
    pub ok: bool,
    pub checked_files: usize,
    pub failed_entries: Vec<String>,
    pub elapsed_ms: u64,
}

pub fn sanitize_rel_archive_path(raw: &Path) -> Option<PathBuf> {
    let mut clean = PathBuf::new();
    for comp in raw.components() {
        match comp {
            Component::Normal(c) => clean.push(c),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if clean.as_os_str().is_empty() {
        None
    } else {
        Some(clean)
    }
}

fn normalize_entry_key(s: &str) -> String {
    s.replace('\\', "/").trim_matches('/').to_string()
}

fn split_part_base(path: &Path) -> Option<PathBuf> {
    let fname = path.file_name()?.to_string_lossy().to_string();
    let dot_pos = fname.rfind('.')?;
    let suffix = &fname[dot_pos + 1..];
    if suffix.len() == 3 && suffix.chars().all(|c| c.is_ascii_digit()) {
        let base_name = &fname[..dot_pos];
        if !base_name.is_empty() {
            return Some(path.with_file_name(base_name));
        }
    }
    None
}

fn detect_format_from_name(name: &str) -> Option<&'static str> {
    let low = name.to_lowercase();
    if low.ends_with(".tar.gz") || low.ends_with(".tgz") {
        Some("tar.gz")
    } else if low.ends_with(".tar.bz2") || low.ends_with(".tbz2") {
        Some("tar.bz2")
    } else if low.ends_with(".tar.xz") || low.ends_with(".txz") {
        Some("tar.xz")
    } else if low.ends_with(".tar.zst") || low.ends_with(".tzst") {
        Some("tar.zst")
    } else if low.ends_with(".tar") {
        Some("tar")
    } else if low.ends_with(".zip") {
        Some("zip")
    } else if low.ends_with(".7z") {
        Some("7z")
    } else if low.ends_with(".rar") {
        Some("rar")
    } else if low.ends_with(".iso") {
        Some("iso")
    } else if low.ends_with(".cab") {
        Some("cab")
    } else {
        None
    }
}

pub fn is_supported_archive_path(path: &Path) -> bool {
    let fname = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    if detect_format_from_name(&fname).is_some() {
        return true;
    }
    if let Some(base) = split_part_base(path) {
        let bname = base
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        return detect_format_from_name(&bname).is_some();
    }
    false
}

struct ResolvedArchive {
    effective_path: PathBuf,
    format: String,
    is_split: bool,
    split_part_count: usize,
    total_archive_size: u64,
    temp_file: Option<PathBuf>,
}

impl Drop for ResolvedArchive {
    fn drop(&mut self) {
        if let Some(ref tmp) = self.temp_file {
            let _ = fs::remove_file(tmp);
        }
    }
}

impl ResolvedArchive {
    fn resolve(path: &Path) -> Result<Self, String> {
        if !path.is_file() {
            return Err(format!("Arşiv dosyası bulunamadı: {}", path.display()));
        }
        if let Some(base) = split_part_base(path) {
            let base_name = base
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let fmt = detect_format_from_name(&base_name)
                .ok_or_else(|| format!("Desteklenmeyen bölünmüş arşiv biçimi: {}", base_name))?;

            let mut parts: Vec<PathBuf> = Vec::new();
            let mut total_size = 0u64;
            for idx in 1..=999usize {
                let part = PathBuf::from(format!("{}.{:03}", base.display(), idx));
                if !part.is_file() {
                    break;
                }
                let meta = fs::metadata(&part).map_err(|e| e.to_string())?;
                total_size = total_size.saturating_add(meta.len());
                parts.push(part);
            }
            if parts.is_empty() {
                return Err(format!("Bölünmüş arşiv parçaları bulunamadı (.001): {}", path.display()));
            }

            let uniq = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let temp_path = std::env::temp_dir().join(format!(
                "fs_rejoin_{}_{}.{}",
                std::process::id(),
                uniq,
                fmt
            ));
            let mut out_f = File::create(&temp_path)
                .map_err(|e| format!("Bölünmüş arşiv birleştirilemedi: {}", e))?;
            for part in &parts {
                let mut pf = File::open(part)
                    .map_err(|e| format!("Parça okunamadı ({}): {}", part.display(), e))?;
                io::copy(&mut pf, &mut out_f)
                    .map_err(|e| format!("Parça birleştirme hatası: {}", e))?;
            }
            out_f.flush().map_err(|e| e.to_string())?;

            return Ok(Self {
                effective_path: temp_path.clone(),
                format: fmt.to_string(),
                is_split: true,
                split_part_count: parts.len(),
                total_archive_size: total_size,
                temp_file: Some(temp_path),
            });
        }

        let fname = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let fmt = detect_format_from_name(&fname)
            .ok_or_else(|| format!("Desteklenmeyen arşiv biçimi: {}", fname))?;
        let meta = fs::metadata(path).map_err(|e| e.to_string())?;
        Ok(Self {
            effective_path: path.to_path_buf(),
            format: fmt.to_string(),
            is_split: false,
            split_part_count: 1,
            total_archive_size: meta.len(),
            temp_file: None,
        })
    }
}

fn is_bsdtar_format(fmt: &str) -> bool {
    matches!(fmt, "rar" | "tar.bz2" | "tar.xz" | "tar.zst" | "iso" | "cab")
}

pub fn detect_bsdtar() -> Option<String> {
    let mut cmd = Command::new("tar");
    cmd.arg("--version");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let first_line = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if first_line.is_empty() {
        None
    } else {
        Some(first_line)
    }
}

fn bsdtar_verbose_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^([dlcbps-])\S+\s+\d+\s+\S+\s+\S+\s+(\d+)\s+(.{12})\s+(.+)$")
            .expect("valid bsdtar regex")
    })
}

fn run_bsdtar_command(args: &[&str]) -> Result<std::process::Output, String> {
    let mut cmd = Command::new("tar");
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.output()
        .map_err(|e| format!("Sistem tar/libarchive (bsdtar) çalıştırılamadı: {}", e))
}

fn list_bsdtar_entries(path: &Path) -> Result<Vec<ArchiveInspectEntry>, String> {
    let path_str = path.to_string_lossy().to_string();
    let verbose = run_bsdtar_command(&["-tvf", &path_str])?;
    if !verbose.status.success() {
        let err = String::from_utf8_lossy(&verbose.stderr).trim().to_string();
        return Err(if err.is_empty() {
            "Arşiv okunamadı (şifreli veya bozuk olabilir).".to_string()
        } else {
            err
        });
    }

    let re = bsdtar_verbose_regex();
    let mut entries = Vec::new();
    for line in String::from_utf8_lossy(&verbose.stdout).lines() {
        let trimmed_end = line.trim_end_matches('\r');
        if let Some(caps) = re.captures(trimmed_end) {
            let kind_char = &caps[1];
            let size: u64 = caps[2].parse().unwrap_or(0);
            let mod_str = caps[3].trim().to_string();
            let raw_name = caps[4].trim().to_string();
            let is_dir = kind_char == "d" || raw_name.ends_with('/') || raw_name.ends_with('\\');
            entries.push(ArchiveInspectEntry {
                name: normalize_entry_key(&raw_name),
                size,
                compressed_size: size,
                is_dir,
                encrypted: false,
                modified: if mod_str.is_empty() { None } else { Some(mod_str) },
            });
        }
    }

    if entries.is_empty() {
        let plain = run_bsdtar_command(&["-tf", &path_str])?;
        if plain.status.success() {
            for line in String::from_utf8_lossy(&plain.stdout).lines() {
                let raw = line.trim();
                if raw.is_empty() {
                    continue;
                }
                let is_dir = raw.ends_with('/') || raw.ends_with('\\');
                entries.push(ArchiveInspectEntry {
                    name: normalize_entry_key(raw),
                    size: 0,
                    compressed_size: 0,
                    is_dir,
                    encrypted: false,
                    modified: None,
                });
            }
        }
    }
    Ok(entries)
}

fn format_zip_datetime(dt: Option<zip::DateTime>) -> Option<String> {
    let d = dt?;
    if d.year() < 1980 {
        return None;
    }
    Some(format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        d.year(),
        d.month(),
        d.day(),
        d.hour(),
        d.minute()
    ))
}

fn clean_optional_password(pw: Option<&str>) -> Option<String> {
    pw.map(|s| s.to_string()).filter(|s| !s.is_empty())
}

pub fn inspect_archive_sync(
    archive_path: &str,
    password: Option<&str>,
) -> Result<ArchiveInspectResult, String> {
    let ap = Path::new(archive_path.trim());
    let resolved = ResolvedArchive::resolve(ap)?;
    let pw_opt = clean_optional_password(password);

    let mut entries: Vec<ArchiveInspectEntry> = Vec::new();
    let mut total_files = 0usize;
    let mut total_dirs = 0usize;
    let mut total_uncompressed = 0u64;
    let mut total_compressed = 0u64;
    let mut any_encrypted = false;
    let mut needs_password = false;
    let mut truncated = false;

    match resolved.format.as_str() {
        "zip" => {
            let f = File::open(&resolved.effective_path)
                .map_err(|e| format!("ZIP açılamadı: {}", e))?;
            let mut archive =
                ZipArchive::new(f).map_err(|e| format!("Geçersiz ZIP arşivi: {}", e))?;
            for i in 0..archive.len() {
                let entry = archive.by_index_raw(i).map_err(|e| e.to_string())?;
                let is_dir = entry.is_dir();
                let size = entry.size();
                let comp = entry.compressed_size();
                let enc = entry.encrypted();
                if enc {
                    any_encrypted = true;
                }
                if is_dir {
                    total_dirs += 1;
                } else {
                    total_files += 1;
                    total_uncompressed = total_uncompressed.saturating_add(size);
                    total_compressed = total_compressed.saturating_add(comp);
                }
                if entries.len() < MAX_INSPECT_ENTRIES {
                    entries.push(ArchiveInspectEntry {
                        name: normalize_entry_key(entry.name()),
                        size,
                        compressed_size: comp,
                        is_dir,
                        encrypted: enc,
                        modified: format_zip_datetime(entry.last_modified()),
                    });
                } else {
                    truncated = true;
                }
            }
        }
        "7z" => {
            let sz_pw = match pw_opt.as_deref() {
                Some(p) => SevenZPassword::from(p),
                None => SevenZPassword::empty(),
            };
            match SevenZReader::open(&resolved.effective_path, sz_pw) {
                Ok(sz) => {
                    let has_aes_coder = sz.archive().folders.iter().any(|folder| {
                        folder
                            .coders
                            .iter()
                            .any(|c| c.decompression_method_id() == SevenZMethod::AES256SHA256.id())
                    });
                    if has_aes_coder || pw_opt.is_some() {
                        any_encrypted = true;
                    }
                    for entry in &sz.archive().files {
                        let is_dir = entry.is_directory();
                        let size = entry.size();
                        let comp = entry.compressed_size;
                        let enc = has_aes_coder || pw_opt.is_some();
                        if is_dir {
                            total_dirs += 1;
                        } else {
                            total_files += 1;
                            total_uncompressed = total_uncompressed.saturating_add(size);
                            total_compressed = total_compressed.saturating_add(comp);
                        }
                        if entries.len() < MAX_INSPECT_ENTRIES {
                            entries.push(ArchiveInspectEntry {
                                name: normalize_entry_key(entry.name()),
                                size,
                                compressed_size: comp,
                                is_dir,
                                encrypted: enc,
                                modified: None,
                            });
                        } else {
                            truncated = true;
                        }
                    }
                }
                Err(e) => {
                    if pw_opt.is_none() {
                        any_encrypted = true;
                        needs_password = true;
                    } else {
                        return Err(format!("Şifre hatalı veya 7Z arşivi okunamadı: {}", e));
                    }
                }
            }
        }
        "tar" | "tar.gz" => {
            let f = File::open(&resolved.effective_path)
                .map_err(|e| format!("TAR açılamadı: {}", e))?;
            let box_reader: Box<dyn Read> = if resolved.format == "tar.gz" {
                Box::new(GzDecoder::new(f))
            } else {
                Box::new(f)
            };
            let mut tar_a = tar::Archive::new(box_reader);
            let tar_entries = tar_a
                .entries()
                .map_err(|e| format!("TAR girdileri okunamadı: {}", e))?;
            for ent_res in tar_entries {
                let ent = ent_res.map_err(|e| e.to_string())?;
                let is_dir = ent.header().entry_type().is_dir();
                let size = ent.header().size().unwrap_or(0);
                let name = ent
                    .path()
                    .map(|p| normalize_entry_key(&p.to_string_lossy()))
                    .unwrap_or_default();
                if name.is_empty() {
                    continue;
                }
                if is_dir {
                    total_dirs += 1;
                } else {
                    total_files += 1;
                    total_uncompressed = total_uncompressed.saturating_add(size);
                    total_compressed = total_compressed.saturating_add(size);
                }
                if entries.len() < MAX_INSPECT_ENTRIES {
                    entries.push(ArchiveInspectEntry {
                        name,
                        size,
                        compressed_size: size,
                        is_dir,
                        encrypted: false,
                        modified: None,
                    });
                } else {
                    truncated = true;
                }
            }
        }
        fmt if is_bsdtar_format(fmt) => {
            let raw_entries = list_bsdtar_entries(&resolved.effective_path)?;
            for item in raw_entries {
                if item.is_dir {
                    total_dirs += 1;
                } else {
                    total_files += 1;
                    total_uncompressed = total_uncompressed.saturating_add(item.size);
                    total_compressed = total_compressed.saturating_add(item.size);
                }
                if entries.len() < MAX_INSPECT_ENTRIES {
                    entries.push(item);
                } else {
                    truncated = true;
                }
            }
        }
        other => return Err(format!("Desteklenmeyen biçim: {}", other)),
    }

    let compression_ratio_pct = if total_uncompressed > 0 {
        let ratio = (1.0 - (resolved.total_archive_size as f64 / total_uncompressed as f64)) * 100.0;
        (ratio * 10.0).round() / 10.0
    } else {
        0.0
    };

    Ok(ArchiveInspectResult {
        path: ap.to_string_lossy().to_string(),
        format: resolved.format.clone(),
        encrypted: any_encrypted,
        needs_password,
        is_split: resolved.is_split,
        split_part_count: resolved.split_part_count,
        total_files,
        total_dirs,
        total_uncompressed_bytes: total_uncompressed,
        total_compressed_bytes: total_compressed,
        archive_file_size: resolved.total_archive_size,
        compression_ratio_pct,
        entries,
        truncated,
    })
}

fn collect_input_tree(
    src: &Path,
    prefix: &str,
    files: &mut Vec<(PathBuf, String, u64)>,
    dirs: &mut Vec<(PathBuf, String)>,
    total_bytes: &mut u64,
) -> Result<(), String> {
    let meta = fs::symlink_metadata(src).map_err(|e| format!("{}: {}", src.display(), e))?;
    if meta.is_dir() {
        let dir_rel = normalize_entry_key(prefix);
        if !dir_rel.is_empty() {
            dirs.push((src.to_path_buf(), dir_rel.clone()));
        }
        for child_res in fs::read_dir(src).map_err(|e| format!("{}: {}", src.display(), e))? {
            let child = child_res.map_err(|e| e.to_string())?;
            let cname = child.file_name().to_string_lossy().to_string();
            let next_rel = if dir_rel.is_empty() {
                cname
            } else {
                format!("{}/{}", dir_rel, cname)
            };
            collect_input_tree(&child.path(), &next_rel, files, dirs, total_bytes)?;
        }
    } else if !is_cloud_placeholder_meta(&meta) {
        let sz = meta.len();
        *total_bytes = total_bytes.saturating_add(sz);
        files.push((src.to_path_buf(), normalize_entry_key(prefix), sz));
    }
    Ok(())
}

fn default_create_dest_path(sources: &[String], format: &str) -> PathBuf {
    let first = Path::new(&sources[0]);
    let parent = first.parent().unwrap_or_else(|| Path::new("."));
    let ext = match format {
        "7z" => "7z",
        "tar.gz" => "tar.gz",
        _ => "zip",
    };
    let stem = if sources.len() == 1 {
        first
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "archive".to_string())
    } else {
        parent
            .file_name()
            .map(|s| format!("{}_arsiv", s.to_string_lossy()))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "archive".to_string())
    };
    let mut cand = parent.join(format!("{}.{}", stem, ext));
    for idx in 1..1000 {
        if !cand.exists() && !PathBuf::from(format!("{}.001", cand.display())).exists() {
            return cand;
        }
        cand = parent.join(format!("{}_{}.{}", stem, idx, ext));
    }
    cand
}

fn ensure_dest_extension(dest: &Path, fmt: &str) -> PathBuf {
    let s = dest.to_string_lossy().to_string();
    let low = s.to_lowercase();
    let expected_suffix = format!(".{}", fmt);
    if low.ends_with(&expected_suffix) || (fmt == "tar.gz" && low.ends_with(".tgz")) {
        dest.to_path_buf()
    } else {
        PathBuf::from(format!("{}{}", s, expected_suffix))
    }
}

pub fn create_advanced_archive_with_chunk_bytes(
    params: ArchiveCreateParams,
    split_chunk_bytes: Option<u64>,
) -> Result<ArchiveCreateResult, String> {
    let t0 = Instant::now();
    if params.sources.is_empty() {
        return Err("Arşivlemek için en az bir dosya veya klasör seçin.".to_string());
    }
    let fmt = match params.format.to_lowercase().as_str() {
        "zip" => "zip",
        "7z" => "7z",
        "tar.gz" | "tgz" => "tar.gz",
        other => return Err(format!("Desteklenmeyen oluşturma biçimi: {}", other)),
    };

    let mut files: Vec<(PathBuf, String, u64)> = Vec::new();
    let mut dirs: Vec<(PathBuf, String)> = Vec::new();
    let mut total_input_bytes = 0u64;

    for src_str in &params.sources {
        let src = Path::new(src_str.trim());
        if !src.exists() {
            return Err(format!("Kaynak bulunamadı: {}", src_str));
        }
        let base_name = src
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "item".to_string());
        collect_input_tree(src, &base_name, &mut files, &mut dirs, &mut total_input_bytes)?;
    }

    if files.is_empty() && dirs.is_empty() {
        return Err("Arşivlenecek yerel dosya bulunamadı (OneDrive bulut dosyaları atlandı).".to_string());
    }

    let raw_dest = if params.dest_path.trim().is_empty() {
        default_create_dest_path(&params.sources, fmt)
    } else {
        ensure_dest_extension(Path::new(params.dest_path.trim()), fmt)
    };
    if let Some(parent) = raw_dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Hedef klasör oluşturulamadı: {}", e))?;
    }

    let clean_pw = clean_optional_password(params.password.as_deref());
    let chunk_bytes = split_chunk_bytes
        .or_else(|| params.split_size_mb.filter(|&mb| mb > 0).map(|mb| mb * 1024 * 1024));

    let work_path = if chunk_bytes.is_some() {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        raw_dest.with_file_name(format!(
            ".fs_build_{}_{}.tmp",
            std::process::id(),
            uniq
        ))
    } else {
        raw_dest.clone()
    };

    let level = params.level.min(9);

    let build_res: Result<(), String> = match fmt {
        "zip" => (|| {
            let out_f = File::create(&work_path).map_err(|e| format!("ZIP oluşturulamadı: {}", e))?;
            let mut zw = ZipWriter::new(out_f);
            let mut opts: FileOptions<'_, ()> = if level == 0 {
                FileOptions::default().compression_method(CompressionMethod::Stored)
            } else {
                FileOptions::default()
                    .compression_method(CompressionMethod::Deflated)
                    .compression_level(Some(level as i64))
            };
            if let Some(ref pw) = clean_pw {
                opts = opts.with_aes_encryption(AesMode::Aes256, pw.as_str());
            }
            for (_, rel) in &dirs {
                let d_name = format!("{}/", rel.trim_end_matches('/'));
                zw.add_directory(&d_name, opts).map_err(|e| e.to_string())?;
            }
            for (src_p, rel, _) in &files {
                zw.start_file(rel, opts).map_err(|e| e.to_string())?;
                let mut f = File::open(src_p).map_err(|e| format!("{}: {}", src_p.display(), e))?;
                io::copy(&mut f, &mut zw).map_err(|e| format!("{}: {}", src_p.display(), e))?;
            }
            zw.finish().map_err(|e| format!("ZIP kapatılamadı: {}", e))?;
            Ok(())
        })(),
        "7z" => (|| {
            let mut sz = SevenZWriter::create(&work_path)
                .map_err(|e| format!("7Z oluşturulamadı: {}", e))?;
            if let Some(ref pw) = clean_pw {
                sz.set_encrypt_header(true);
                sz.set_content_methods(vec![
                    AesEncoderOptions::new(pw.as_str().into()).into(),
                    LZMA2Options::with_preset(level as u32).into(),
                ]);
            } else {
                sz.set_content_methods(vec![LZMA2Options::with_preset(level as u32).into()]);
            }
            for (dir_p, rel) in &dirs {
                let entry = SevenZArchiveEntry::from_path(dir_p, rel.clone());
                sz.push_archive_entry(entry, None::<std::fs::File>)
                    .map_err(|e| format!("7Z klasör ekleme hatası: {}", e))?;
            }
            for (src_p, rel, _) in &files {
                let entry = SevenZArchiveEntry::from_path(src_p, rel.clone());
                let f = File::open(src_p).map_err(|e| format!("{}: {}", src_p.display(), e))?;
                sz.push_archive_entry(entry, Some(f))
                    .map_err(|e| format!("7Z dosya ekleme hatası ({}): {}", rel, e))?;
            }
            sz.finish().map_err(|e| format!("7Z kapatılamadı: {}", e))?;
            Ok(())
        })(),
        "tar.gz" => (|| {
            let out_f =
                File::create(&work_path).map_err(|e| format!("TAR.GZ oluşturulamadı: {}", e))?;
            let enc = GzEncoder::new(out_f, Compression::new(level as u32));
            let mut tb = tar::Builder::new(enc);
            for (dir_p, rel) in &dirs {
                tb.append_dir(rel, dir_p)
                    .map_err(|e| format!("TAR klasör hatası ({}): {}", rel, e))?;
            }
            for (src_p, rel, _) in &files {
                let mut f = File::open(src_p).map_err(|e| format!("{}: {}", src_p.display(), e))?;
                tb.append_file(rel, &mut f)
                    .map_err(|e| format!("TAR dosya hatası ({}): {}", rel, e))?;
            }
            let enc_back = tb.into_inner().map_err(|e| e.to_string())?;
            enc_back.finish().map_err(|e| e.to_string())?;
            Ok(())
        })(),
        _ => unreachable!(),
    };

    if let Err(e) = build_res {
        let _ = fs::remove_file(&work_path);
        return Err(e);
    }

    let mut output_paths: Vec<String> = Vec::new();
    let mut total_output_bytes = 0u64;

    if let Some(chunk) = chunk_bytes {
        let built_len = fs::metadata(&work_path).map(|m| m.len()).unwrap_or(0);
        if built_len > chunk && chunk > 0 {
            let mut src_f = File::open(&work_path).map_err(|e| e.to_string())?;
            let mut buf = vec![0u8; 256 * 1024];
            let mut part_idx = 1usize;
            loop {
                let part_path = PathBuf::from(format!("{}.{:03}", raw_dest.display(), part_idx));
                let mut part_f = File::create(&part_path).map_err(|e| e.to_string())?;
                let mut written_in_part = 0u64;
                let mut reached_eof = false;
                while written_in_part < chunk {
                    let want = ((chunk - written_in_part) as usize).min(buf.len());
                    let n = src_f.read(&mut buf[..want]).map_err(|e| e.to_string())?;
                    if n == 0 {
                        reached_eof = true;
                        break;
                    }
                    part_f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                    written_in_part += n as u64;
                }
                part_f.flush().map_err(|e| e.to_string())?;
                drop(part_f);

                if written_in_part == 0 {
                    let _ = fs::remove_file(&part_path);
                    break;
                }
                total_output_bytes = total_output_bytes.saturating_add(written_in_part);
                output_paths.push(part_path.to_string_lossy().to_string());
                part_idx += 1;
                if reached_eof {
                    break;
                }
            }
            let _ = fs::remove_file(&work_path);
        } else {
            if raw_dest.exists() {
                let _ = fs::remove_file(&raw_dest);
            }
            fs::rename(&work_path, &raw_dest).map_err(|e| e.to_string())?;
            total_output_bytes = built_len;
            output_paths.push(raw_dest.to_string_lossy().to_string());
        }
    } else {
        total_output_bytes = fs::metadata(&raw_dest).map(|m| m.len()).unwrap_or(0);
        output_paths.push(raw_dest.to_string_lossy().to_string());
    }

    let savings_pct = if total_input_bytes > 0 {
        let s = (1.0 - (total_output_bytes as f64 / total_input_bytes as f64)) * 100.0;
        (s * 10.0).round() / 10.0
    } else {
        0.0
    };

    Ok(ArchiveCreateResult {
        output_paths,
        total_input_bytes,
        total_output_bytes,
        savings_pct,
        file_count: files.len(),
        elapsed_ms: t0.elapsed().as_millis() as u64,
    })
}

pub fn create_advanced_archive_sync(
    params: ArchiveCreateParams,
) -> Result<ArchiveCreateResult, String> {
    create_advanced_archive_with_chunk_bytes(params, None)
}

#[tauri::command]
pub async fn inspect_archive_details(
    archive_path: String,
    password: Option<String>,
) -> Result<ArchiveInspectResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        inspect_archive_sync(&archive_path, password.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn create_advanced_archive(
    params: ArchiveCreateParams,
) -> Result<ArchiveCreateResult, String> {
    tauri::async_runtime::spawn_blocking(move || create_advanced_archive_sync(params))
        .await
        .map_err(|e| e.to_string())?
}

fn default_extract_dest(ap: &Path) -> PathBuf {
    let parent = ap.parent().unwrap_or_else(|| Path::new("."));
    let mut name = ap
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "extracted".to_string());
    if let Some(base) = split_part_base(ap) {
        name = base
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or(name);
    }
    let low = name.to_lowercase();
    let stem = [
        ".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tgz", ".tbz2", ".txz", ".tzst", ".tar",
        ".zip", ".7z", ".rar", ".iso", ".cab",
    ]
    .iter()
    .find_map(|ext| {
        if low.ends_with(ext) && name.len() > ext.len() {
            Some(name[..name.len() - ext.len()].to_string())
        } else {
            None
        }
    })
    .unwrap_or_else(|| format!("{}_extracted", name));

    let mut cand = parent.join(&stem);
    for idx in 1..1000 {
        if !cand.exists() {
            return cand;
        }
        cand = parent.join(format!("{} ({})", stem, idx));
    }
    cand
}

fn entry_matches_selection(norm_entry: &str, selected_set: &Option<HashSet<String>>) -> bool {
    let Some(set) = selected_set else {
        return true;
    };
    if set.contains(norm_entry) {
        return true;
    }
    for sel in set {
        if norm_entry.starts_with(&format!("{}/", sel)) {
            return true;
        }
    }
    false
}

fn map_zip_open_err(err: ZipError) -> String {
    match err {
        ZipError::InvalidPassword => "ZIP şifresi yanlış veya eksik.".to_string(),
        ZipError::UnsupportedArchive(msg) => {
            if msg.to_lowercase().contains("password") {
                "Bu ZIP dosyası şifreli — lütfen parolayı girin.".to_string()
            } else {
                format!("Desteklenmeyen ZIP: {}", msg)
            }
        }
        other => other.to_string(),
    }
}

pub fn extract_archive_sync(params: ArchiveExtractParams) -> Result<ArchiveExtractResult, String> {
    let t0 = Instant::now();
    let ap = Path::new(params.archive_path.trim());
    let resolved = ResolvedArchive::resolve(ap)?;
    let target_dir = match params.dest_dir.filter(|s| !s.trim().is_empty()) {
        Some(custom) => PathBuf::from(custom),
        None => default_extract_dest(ap),
    };
    fs::create_dir_all(&target_dir)
        .map_err(|e| format!("Hedef klasör oluşturulamadı: {}", e))?;

    let selected_set: Option<HashSet<String>> = params.selected_entries.and_then(|list| {
        let cleaned: HashSet<String> = list
            .into_iter()
            .map(|s| normalize_entry_key(&s))
            .filter(|s| !s.is_empty())
            .collect();
        if cleaned.is_empty() {
            None
        } else {
            Some(cleaned)
        }
    });

    let pw_opt = clean_optional_password(params.password.as_deref());
    let mut extracted_files = 0usize;

    match resolved.format.as_str() {
        "zip" => {
            let f = File::open(&resolved.effective_path)
                .map_err(|e| format!("ZIP açılamadı: {}", e))?;
            let mut archive =
                ZipArchive::new(f).map_err(|e| format!("Geçersiz ZIP arşivi: {}", e))?;
            for i in 0..archive.len() {
                let raw_name = {
                    let raw = archive.by_index_raw(i).map_err(|e| e.to_string())?;
                    normalize_entry_key(raw.name())
                };
                if !entry_matches_selection(&raw_name, &selected_set) {
                    continue;
                }
                let mut entry = match pw_opt.as_deref() {
                    Some(pw) => archive.by_index_decrypt(i, pw.as_bytes()).map_err(map_zip_open_err)?,
                    None => archive.by_index(i).map_err(map_zip_open_err)?,
                };
                let Some(rel_path) = entry
                    .enclosed_name()
                    .as_ref()
                    .and_then(|p| sanitize_rel_archive_path(p))
                else {
                    continue;
                };
                let out_path = target_dir.join(rel_path);
                if entry.is_dir() {
                    fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
                } else {
                    if let Some(p) = out_path.parent() {
                        fs::create_dir_all(p).map_err(|e| e.to_string())?;
                    }
                    let mut out_f = File::create(&out_path).map_err(|e| e.to_string())?;
                    io::copy(&mut entry, &mut out_f).map_err(|e| e.to_string())?;
                    extracted_files += 1;
                }
            }
        }
        "7z" => {
            let sz_pw = match pw_opt.as_deref() {
                Some(p) => SevenZPassword::from(p),
                None => SevenZPassword::empty(),
            };
            let mut sz = SevenZReader::open(&resolved.effective_path, sz_pw)
                .map_err(|e| format!("7Z açılamadı (şifre gerekli veya hatalı olabilir): {}", e))?;
            sz.for_each_entries(|entry, reader| {
                let norm = normalize_entry_key(entry.name());
                if !entry_matches_selection(&norm, &selected_set) {
                    return Ok(true);
                }
                if let Some(rel_path) = sanitize_rel_archive_path(Path::new(&norm)) {
                    let out_path = target_dir.join(rel_path);
                    if entry.is_directory() {
                        fs::create_dir_all(&out_path)?;
                    } else {
                        if let Some(p) = out_path.parent() {
                            fs::create_dir_all(p)?;
                        }
                        let mut out_f = File::create(&out_path)?;
                        io::copy(reader, &mut out_f)?;
                        extracted_files += 1;
                    }
                }
                Ok(true)
            })
            .map_err(|e| format!("7Z çıkartılamadı: {}", e))?;
        }
        "tar" | "tar.gz" => {
            let f = File::open(&resolved.effective_path)
                .map_err(|e| format!("TAR açılamadı: {}", e))?;
            let box_reader: Box<dyn Read> = if resolved.format == "tar.gz" {
                Box::new(GzDecoder::new(f))
            } else {
                Box::new(f)
            };
            let mut tar_a = tar::Archive::new(box_reader);
            let entries = tar_a.entries().map_err(|e| format!("TAR açılamadı: {}", e))?;
            for entry_res in entries {
                let mut entry = entry_res.map_err(|e| format!("TAR girdisi okunamadı: {}", e))?;
                let raw_path = entry.path().map_err(|e| e.to_string())?.to_path_buf();
                let norm = normalize_entry_key(&raw_path.to_string_lossy());
                if !entry_matches_selection(&norm, &selected_set) {
                    continue;
                }
                let Some(rel_path) = sanitize_rel_archive_path(&raw_path) else {
                    continue;
                };
                let out_path = target_dir.join(rel_path);
                if entry.header().entry_type().is_dir() {
                    fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
                } else if entry.header().entry_type().is_file() {
                    if let Some(p) = out_path.parent() {
                        fs::create_dir_all(p).map_err(|e| e.to_string())?;
                    }
                    let mut out_f = File::create(&out_path).map_err(|e| e.to_string())?;
                    io::copy(&mut entry, &mut out_f).map_err(|e| e.to_string())?;
                    extracted_files += 1;
                }
            }
        }
        fmt if is_bsdtar_format(fmt) => {
            // Zip Slip guard: inspect names first before letting bsdtar extract
            let inspected = list_bsdtar_entries(&resolved.effective_path)?;
            for item in &inspected {
                if sanitize_rel_archive_path(Path::new(&item.name)).is_none() && !item.name.is_empty()
                {
                    return Err(format!("Güvensiz arşiv yolu reddedildi: {}", item.name));
                }
            }
            let src_s = resolved.effective_path.to_string_lossy().to_string();
            let dst_s = target_dir.to_string_lossy().to_string();
            let mut args: Vec<String> = vec!["-xf".into(), src_s, "-C".into(), dst_s];
            if let Some(ref set) = selected_set {
                for item in &inspected {
                    if entry_matches_selection(&item.name, &Some(set.clone())) {
                        args.push(item.name.clone());
                    }
                }
            }
            let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
            let out = run_bsdtar_command(&arg_refs)?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(if err.is_empty() {
                    "Arşiv bsdtar tarafından çıkartılamadı.".to_string()
                } else {
                    err
                });
            }
            extracted_files = inspected
                .iter()
                .filter(|x| !x.is_dir && entry_matches_selection(&x.name, &selected_set))
                .count();
        }
        other => return Err(format!("Desteklenmeyen biçim: {}", other)),
    }

    Ok(ArchiveExtractResult {
        dest_dir: target_dir.to_string_lossy().to_string(),
        extracted_files,
        elapsed_ms: t0.elapsed().as_millis() as u64,
    })
}

#[tauri::command]
pub async fn extract_archive_advanced(
    params: ArchiveExtractParams,
) -> Result<ArchiveExtractResult, String> {
    tauri::async_runtime::spawn_blocking(move || extract_archive_sync(params))
        .await
        .map_err(|e| e.to_string())?
}

fn cleanup_stale_preview_dirs(root: &Path) {
    let Ok(rd) = fs::read_dir(root) else {
        return;
    };
    let now = SystemTime::now();
    for entry in rd.flatten() {
        let p = entry.path();
        if let Ok(meta) = fs::metadata(&p) {
            if let Ok(mod_t) = meta.modified() {
                if let Ok(age) = now.duration_since(mod_t) {
                    if age.as_secs() > 3600 {
                        let _ = fs::remove_dir_all(&p);
                    }
                }
            }
        }
    }
}

pub fn extract_archive_entry_for_preview_sync(
    archive_path: &str,
    entry_name: &str,
    password: Option<&str>,
) -> Result<String, String> {
    let ap = Path::new(archive_path.trim());
    let resolved = ResolvedArchive::resolve(ap)?;
    let target_key = normalize_entry_key(entry_name);
    if target_key.is_empty() {
        return Err("Önizlenecek girdi seçilmedi.".to_string());
    }

    let preview_root = std::env::temp_dir().join("FileStudioPreview");
    let _ = fs::create_dir_all(&preview_root);
    cleanup_stale_preview_dirs(&preview_root);

    let uniq = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let session_dir = preview_root.join(format!("{}_{}", std::process::id(), uniq));
    fs::create_dir_all(&session_dir).map_err(|e| e.to_string())?;

    let safe_file_name = Path::new(&target_key)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "preview.bin".to_string());
    let out_path = session_dir.join(safe_file_name);
    let pw_opt = clean_optional_password(password);

    match resolved.format.as_str() {
        "zip" => {
            let f = File::open(&resolved.effective_path).map_err(|e| e.to_string())?;
            let mut archive = ZipArchive::new(f).map_err(|e| e.to_string())?;
            let mut found_idx: Option<usize> = None;
            for i in 0..archive.len() {
                let raw = archive.by_index_raw(i).map_err(|e| e.to_string())?;
                if normalize_entry_key(raw.name()) == target_key && !raw.is_dir() {
                    if raw.size() > MAX_PREVIEW_EXTRACT_BYTES {
                        return Err("Önizleme sınırı aşıldı (> 25 MB). Önce diske çıkarın.".to_string());
                    }
                    found_idx = Some(i);
                    break;
                }
            }
            let idx = found_idx.ok_or_else(|| format!("Arşivde bulunamadı: {}", entry_name))?;
            let mut entry = match pw_opt.as_deref() {
                Some(pw) => archive.by_index_decrypt(idx, pw.as_bytes()).map_err(map_zip_open_err)?,
                None => archive.by_index(idx).map_err(map_zip_open_err)?,
            };
            let mut out_f = File::create(&out_path).map_err(|e| e.to_string())?;
            io::copy(&mut entry, &mut out_f).map_err(|e| e.to_string())?;
        }
        "7z" => {
            let sz_pw = match pw_opt.as_deref() {
                Some(p) => SevenZPassword::from(p),
                None => SevenZPassword::empty(),
            };
            let mut sz = SevenZReader::open(&resolved.effective_path, sz_pw)
                .map_err(|e| format!("7Z açılamadı: {}", e))?;
            let mut matched = false;
            let mut too_large = false;
            sz.for_each_entries(|entry, reader| {
                if !entry.is_directory() && normalize_entry_key(entry.name()) == target_key {
                    if entry.size() > MAX_PREVIEW_EXTRACT_BYTES {
                        too_large = true;
                        return Ok(false);
                    }
                    let mut out_f = File::create(&out_path)?;
                    io::copy(reader, &mut out_f)?;
                    matched = true;
                    return Ok(false);
                }
                Ok(true)
            })
            .map_err(|e| format!("7Z önizleme çıkarılamadı: {}", e))?;
            if too_large {
                return Err("Önizleme sınırı aşıldı (> 25 MB). Önce diske çıkarın.".to_string());
            }
            if !matched {
                return Err(format!("Arşivde bulunamadı: {}", entry_name));
            }
        }
        "tar" | "tar.gz" => {
            let f = File::open(&resolved.effective_path).map_err(|e| e.to_string())?;
            let box_reader: Box<dyn Read> = if resolved.format == "tar.gz" {
                Box::new(GzDecoder::new(f))
            } else {
                Box::new(f)
            };
            let mut tar_a = tar::Archive::new(box_reader);
            let mut matched = false;
            for ent_res in tar_a.entries().map_err(|e| e.to_string())? {
                let mut ent = ent_res.map_err(|e| e.to_string())?;
                if ent.header().entry_type().is_dir() {
                    continue;
                }
                let norm = ent
                    .path()
                    .map(|p| normalize_entry_key(&p.to_string_lossy()))
                    .unwrap_or_default();
                if norm == target_key {
                    if ent.header().size().unwrap_or(0) > MAX_PREVIEW_EXTRACT_BYTES {
                        return Err("Önizleme sınırı aşıldı (> 25 MB). Önce diske çıkarın.".to_string());
                    }
                    let mut out_f = File::create(&out_path).map_err(|e| e.to_string())?;
                    io::copy(&mut ent, &mut out_f).map_err(|e| e.to_string())?;
                    matched = true;
                    break;
                }
            }
            if !matched {
                return Err(format!("Arşivde bulunamadı: {}", entry_name));
            }
        }
        fmt if is_bsdtar_format(fmt) => {
            let src_s = resolved.effective_path.to_string_lossy().to_string();
            let dst_s = session_dir.to_string_lossy().to_string();
            let out = run_bsdtar_command(&["-xf", &src_s, "-C", &dst_s, &target_key])?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
            let rel = sanitize_rel_archive_path(Path::new(&target_key))
                .ok_or_else(|| "Geçersiz girdi yolu.".to_string())?;
            let extracted_nested = session_dir.join(rel);
            if extracted_nested.is_file() {
                return Ok(extracted_nested.to_string_lossy().to_string());
            }
            return Err(format!("Girdi çıkarılamadı: {}", entry_name));
        }
        other => return Err(format!("Desteklenmeyen biçim: {}", other)),
    }

    Ok(out_path.to_string_lossy().to_string())
}

#[tauri::command]
pub async fn extract_archive_entry_for_preview(
    archive_path: String,
    entry_name: String,
    password: Option<String>,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        extract_archive_entry_for_preview_sync(&archive_path, &entry_name, password.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?
}

pub fn test_archive_integrity_sync(
    archive_path: &str,
    password: Option<&str>,
) -> Result<ArchiveTestResult, String> {
    let t0 = Instant::now();
    let ap = Path::new(archive_path.trim());
    let resolved = ResolvedArchive::resolve(ap)?;
    let pw_opt = clean_optional_password(password);

    let mut checked_files = 0usize;
    let mut failed_entries: Vec<String> = Vec::new();

    match resolved.format.as_str() {
        "zip" => {
            let f = File::open(&resolved.effective_path).map_err(|e| e.to_string())?;
            let mut archive = ZipArchive::new(f).map_err(|e| e.to_string())?;
            for i in 0..archive.len() {
                let (raw_name, is_dir) = {
                    let raw = archive.by_index_raw(i).map_err(|e| e.to_string())?;
                    (normalize_entry_key(raw.name()), raw.is_dir())
                };
                if is_dir {
                    continue;
                }
                checked_files += 1;
                let res = match pw_opt.as_deref() {
                    Some(pw) => archive.by_index_decrypt(i, pw.as_bytes()).map_err(map_zip_open_err),
                    None => archive.by_index(i).map_err(map_zip_open_err),
                };
                match res {
                    Ok(mut entry) => {
                        if let Err(e) = io::copy(&mut entry, &mut io::sink()) {
                            failed_entries.push(format!("{}: {}", raw_name, e));
                        }
                    }
                    Err(e) => {
                        failed_entries.push(format!("{}: {}", raw_name, e));
                    }
                }
            }
        }
        "7z" => {
            let sz_pw = match pw_opt.as_deref() {
                Some(p) => SevenZPassword::from(p),
                None => SevenZPassword::empty(),
            };
            let mut sz = SevenZReader::open(&resolved.effective_path, sz_pw)
                .map_err(|e| format!("7Z açılamadı (şifre gerekli veya hatalı): {}", e))?;
            if let Err(e) = sz.for_each_entries(|entry, reader| {
                if !entry.is_directory() {
                    checked_files += 1;
                    io::copy(reader, &mut io::sink())?;
                }
                Ok(true)
            }) {
                failed_entries.push(e.to_string());
            }
        }
        "tar" | "tar.gz" => {
            let f = File::open(&resolved.effective_path).map_err(|e| e.to_string())?;
            let box_reader: Box<dyn Read> = if resolved.format == "tar.gz" {
                Box::new(GzDecoder::new(f))
            } else {
                Box::new(f)
            };
            let mut tar_a = tar::Archive::new(box_reader);
            match tar_a.entries() {
                Ok(entries) => {
                    for ent_res in entries {
                        match ent_res {
                            Ok(mut ent) => {
                                if ent.header().entry_type().is_file() {
                                    checked_files += 1;
                                    if let Err(e) = io::copy(&mut ent, &mut io::sink()) {
                                        failed_entries.push(e.to_string());
                                    }
                                }
                            }
                            Err(e) => failed_entries.push(e.to_string()),
                        }
                    }
                }
                Err(e) => failed_entries.push(e.to_string()),
            }
        }
        fmt if is_bsdtar_format(fmt) => {
            let src_s = resolved.effective_path.to_string_lossy().to_string();
            let out = run_bsdtar_command(&["-tf", &src_s])?;
            if out.status.success() {
                checked_files = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .filter(|l| !l.trim().is_empty() && !l.trim_end().ends_with('/'))
                    .count();
            } else {
                failed_entries.push(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
        }
        other => return Err(format!("Desteklenmeyen biçim: {}", other)),
    }

    Ok(ArchiveTestResult {
        ok: failed_entries.is_empty(),
        checked_files,
        failed_entries,
        elapsed_ms: t0.elapsed().as_millis() as u64,
    })
}

#[tauri::command]
pub async fn test_archive_integrity(
    archive_path: String,
    password: Option<String>,
) -> Result<ArchiveTestResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        test_archive_integrity_sync(&archive_path, password.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?
}

pub fn convert_archive_format_sync(
    archive_path: &str,
    target_format: &str,
    level: u8,
    source_password: Option<&str>,
    target_password: Option<&str>,
) -> Result<ArchiveCreateResult, String> {
    let ap = Path::new(archive_path.trim());
    if !ap.is_file() {
        return Err(format!("Arşiv bulunamadı: {}", archive_path));
    }

    let uniq = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let staging_dir =
        std::env::temp_dir().join(format!("fs_conv_{}_{}", std::process::id(), uniq));

    let res = (|| -> Result<ArchiveCreateResult, String> {
        extract_archive_sync(ArchiveExtractParams {
            archive_path: archive_path.to_string(),
            dest_dir: Some(staging_dir.to_string_lossy().to_string()),
            selected_entries: None,
            password: source_password.map(|s| s.to_string()),
        })?;

        let mut sources = Vec::new();
        for ent in fs::read_dir(&staging_dir).map_err(|e| e.to_string())? {
            let ent = ent.map_err(|e| e.to_string())?;
            sources.push(ent.path().to_string_lossy().to_string());
        }
        if sources.is_empty() {
            return Err("Dönüştürülecek arşiv boş.".to_string());
        }

        let parent = ap.parent().unwrap_or_else(|| Path::new("."));
        let mut fname = ap
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "converted".to_string());
        if let Some(base) = split_part_base(ap) {
            fname = base
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or(fname);
        }
        let stem = fname
            .rsplit_once('.')
            .map(|(s, _)| s.trim_end_matches(".tar").to_string())
            .unwrap_or(fname);

        let ext = match target_format.to_lowercase().as_str() {
            "7z" => "7z",
            "tar.gz" | "tgz" => "tar.gz",
            _ => "zip",
        };
        let mut out_dest = parent.join(format!("{}.{}", stem, ext));
        if out_dest == ap || out_dest.exists() {
            out_dest = parent.join(format!("{}_donusturulen.{}", stem, ext));
        }

        create_advanced_archive_sync(ArchiveCreateParams {
            sources,
            dest_path: out_dest.to_string_lossy().to_string(),
            format: ext.to_string(),
            level,
            password: target_password.map(|s| s.to_string()),
            split_size_mb: None,
        })
    })();

    let _ = fs::remove_dir_all(&staging_dir);
    res
}

#[tauri::command]
pub async fn convert_archive_format(
    archive_path: String,
    target_format: String,
    level: u8,
    source_password: Option<String>,
    target_password: Option<String>,
) -> Result<ArchiveCreateResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        convert_archive_format_sync(
            &archive_path,
            &target_format,
            level,
            source_password.as_deref(),
            target_password.as_deref(),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}
