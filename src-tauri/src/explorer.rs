use crate::archive_ops::{extract_archive_sync, ArchiveExtractParams};
use crate::fs_utils::{
    classify_kind, is_cloud_placeholder_meta, is_hidden_entry, is_ignored_system_dir,
    is_protected_system_path, modified_ms, natural_cmp,
};
use jwalk::WalkDir;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified_ms: i64,
    pub ext: String,
    pub kind: String,
    pub cloud_only: bool,
    pub hidden: bool,
    pub readonly: bool,
    pub protected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryListing {
    pub path: String,
    pub parent: Option<String>,
    pub entries: Vec<FileEntry>,
    pub total_files: usize,
    pub total_dirs: usize,
    pub total_size: u64,
    pub cloud_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchRenameRule {
    pub find: String,
    pub replace: String,
    pub use_regex: bool,
    pub case_sensitive: bool,
    pub prefix: String,
    pub suffix: String,
    pub add_counter: bool,
    pub counter_start: usize,
    pub counter_pad: usize,
    pub counter_position: String,
    pub case_mode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenamePreviewItem {
    pub original_path: String,
    pub original_name: String,
    pub new_name: String,
    pub new_path: String,
    pub changed: bool,
    pub conflict: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenamePair {
    pub original_path: String,
    pub new_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchOpResult {
    pub ok_count: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentStudioInfo {
    pub installed: bool,
    pub exe_path: String,
    pub edition_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderDiffItem {
    pub rel_path: String,
    pub status: String, // "left_only" | "right_only" | "modified"
    pub is_dir: bool,
    pub left_path: Option<String>,
    pub right_path: Option<String>,
    pub left_size: Option<u64>,
    pub right_size: Option<u64>,
    pub left_modified_ms: Option<i64>,
    pub right_modified_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderDiffResult {
    pub left_dir: String,
    pub right_dir: String,
    pub items: Vec<FolderDiffItem>,
    pub left_only_count: usize,
    pub right_only_count: usize,
    pub modified_count: usize,
    pub same_count: usize,
    pub elapsed_ms: u64,
}

#[tauri::command]
pub fn list_directory(path: String, show_hidden: bool) -> Result<DirectoryListing, String> {
    let dir = PathBuf::from(path.trim());
    if !dir.is_dir() {
        return Err(format!("Klasör bulunamadı: {}", path));
    }

    let rd = fs::read_dir(&dir).map_err(|e| format!("Klasör okunamadı ({}): {}", path, e))?;
    let mut entries = Vec::new();
    let mut total_files = 0usize;
    let mut total_dirs = 0usize;
    let mut total_size = 0u64;
    let mut cloud_count = 0usize;

    for entry_res in rd {
        let entry = match entry_res {
            Ok(e) => e,
            Err(_) => continue,
        };
        let name = entry.file_name().to_string_lossy().to_string();
        let full = entry.path();
        let meta = match fs::symlink_metadata(&full) {
            Ok(m) => m,
            Err(_) => continue,
        };
        let hidden = is_hidden_entry(&name, &meta);
        if hidden && !show_hidden {
            continue;
        }
        let is_dir = meta.is_dir();
        let cloud_only = !is_dir && is_cloud_placeholder_meta(&meta);
        let size = if is_dir { 0 } else { meta.len() };
        let ext = if is_dir {
            String::new()
        } else {
            full.extension()
                .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
                .unwrap_or_default()
        };
        let kind = classify_kind(&ext, is_dir).to_string();
        if is_dir {
            total_dirs += 1;
        } else {
            total_files += 1;
            if cloud_only {
                cloud_count += 1;
            } else {
                total_size = total_size.saturating_add(size);
            }
        }

        entries.push(FileEntry {
            name,
            path: full.to_string_lossy().to_string(),
            is_dir,
            size,
            modified_ms: modified_ms(&meta),
            ext,
            kind,
            cloud_only,
            hidden,
            readonly: meta.permissions().readonly(),
            protected: is_protected_system_path(&full),
        });
    }

    entries.sort_by(|a, b| match (a.is_dir, b.is_dir) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => natural_cmp(&a.name, &b.name),
    });

    let abs_dir = dir
        .canonicalize()
        .map(|p| {
            let s = p.to_string_lossy().to_string();
            s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
        })
        .unwrap_or_else(|_| dir.to_string_lossy().to_string());

    let parent = Path::new(&abs_dir)
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .filter(|s| !s.is_empty());

    Ok(DirectoryListing {
        path: abs_dir,
        parent,
        entries,
        total_files,
        total_dirs,
        total_size,
        cloud_count,
    })
}

fn validate_filename(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return Err("Geçersiz ad.".to_string());
    }
    if trimmed.chars().any(|c| matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
        return Err("Dosya/klasör adı geçersiz karakter içeriyor (\\ / : * ? \" < > |).".to_string());
    }
    Ok(trimmed.to_string())
}

#[tauri::command]
pub fn create_folder(parent: String, name: String) -> Result<String, String> {
    let clean = validate_filename(&name)?;
    let p = Path::new(&parent);
    if !p.is_dir() {
        return Err("Hedef klasör bulunamadı.".to_string());
    }
    let target = p.join(&clean);
    if target.exists() {
        return Err(format!("Zaten mevcut: {}", clean));
    }
    fs::create_dir(&target).map_err(|e| format!("Klasör oluşturulamadı: {}", e))?;
    Ok(target.to_string_lossy().to_string())
}

#[tauri::command]
pub fn rename_item(path: String, new_name: String) -> Result<String, String> {
    let src = PathBuf::from(&path);
    if !src.exists() {
        return Err("Öğe bulunamadı.".to_string());
    }
    if is_protected_system_path(&src) {
        return Err("Korunan sistem yolu yeniden adlandırılamaz.".to_string());
    }
    let clean = validate_filename(&new_name)?;
    let parent = src.parent().ok_or("Üst klasör bulunamadı.")?;
    let dst = parent.join(&clean);
    if dst.exists() && dst != src {
        return Err(format!("Hedef ad zaten mevcut: {}", clean));
    }
    fs::rename(&src, &dst).map_err(|e| format!("Yeniden adlandırılamadı: {}", e))?;
    Ok(dst.to_string_lossy().to_string())
}

fn unique_dest_path(dest_dir: &Path, orig_name: &str) -> PathBuf {
    let cand = dest_dir.join(orig_name);
    if !cand.exists() {
        return cand;
    }
    let orig = Path::new(orig_name);
    let stem = orig.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| orig_name.to_string());
    let ext = orig.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for idx in 1..1000 {
        let label = if idx == 1 {
            format!("{} (kopya){}", stem, ext)
        } else {
            format!("{} (kopya {}){}", stem, idx, ext)
        };
        let next = dest_dir.join(label);
        if !next.exists() {
            return next;
        }
    }
    dest_dir.join(format!("{}_copy{}", stem, ext))
}

fn copy_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(src).map_err(|e| format!("{}: {}", src.display(), e))?;
    if meta.is_dir() {
        fs::create_dir_all(dst).map_err(|e| format!("{}: {}", dst.display(), e))?;
        for entry in fs::read_dir(src).map_err(|e| format!("{}: {}", src.display(), e))? {
            let entry = entry.map_err(|e| e.to_string())?;
            let child_dst = dst.join(entry.file_name());
            copy_recursive(&entry.path(), &child_dst)?;
        }
    } else {
        fs::copy(src, dst).map_err(|e| format!("{}: {}", src.display(), e))?;
    }
    Ok(())
}

#[tauri::command]
pub fn copy_items(sources: Vec<String>, dest_dir: String) -> Result<BatchOpResult, String> {
    let dest = PathBuf::from(&dest_dir);
    if !dest.is_dir() {
        return Err("Hedef klasör bulunamadı.".to_string());
    }
    let mut ok_count = 0usize;
    let mut errors = Vec::new();
    for src_str in sources {
        let src = PathBuf::from(&src_str);
        if !src.exists() {
            errors.push(format!("Bulunamadı: {}", src_str));
            continue;
        }
        let name = match src.file_name() {
            Some(n) => n.to_string_lossy().to_string(),
            None => {
                errors.push(format!("Geçersiz kaynak: {}", src_str));
                continue;
            }
        };
        let dst = unique_dest_path(&dest, &name);
        if src.is_dir() && dst.starts_with(&src) {
            errors.push(format!("Klasör kendi alt klasörüne kopyalanamaz: {}", name));
            continue;
        }
        match copy_recursive(&src, &dst) {
            Ok(_) => ok_count += 1,
            Err(e) => errors.push(e),
        }
    }
    Ok(BatchOpResult { ok_count, errors })
}

#[tauri::command]
pub fn move_items(sources: Vec<String>, dest_dir: String) -> Result<BatchOpResult, String> {
    let dest = PathBuf::from(&dest_dir);
    if !dest.is_dir() {
        return Err("Hedef klasör bulunamadı.".to_string());
    }
    let mut ok_count = 0usize;
    let mut errors = Vec::new();
    for src_str in sources {
        let src = PathBuf::from(&src_str);
        if is_protected_system_path(&src) {
            errors.push(format!("Korunan sistem yolu taşınamaz: {}", src_str));
            continue;
        }
        let name = match src.file_name() {
            Some(n) => n.to_string_lossy().to_string(),
            None => {
                errors.push(format!("Geçersiz kaynak: {}", src_str));
                continue;
            }
        };
        let dst = dest.join(&name);
        if dst == src {
            continue;
        }
        if dst.exists() {
            errors.push(format!("Hedefte zaten var: {}", name));
            continue;
        }
        if src.is_dir() && dest.starts_with(&src) {
            errors.push(format!("Klasör kendi alt klasörüne taşınamaz: {}", name));
            continue;
        }
        match fs::rename(&src, &dst) {
            Ok(_) => ok_count += 1,
            Err(_) => match copy_recursive(&src, &dst) {
                Ok(_) => {
                    let rem = if src.is_dir() {
                        fs::remove_dir_all(&src)
                    } else {
                        fs::remove_file(&src)
                    };
                    match rem {
                        Ok(_) => ok_count += 1,
                        Err(e) => errors.push(format!("Kopyalandı ama kaynak silinemedi ({}): {}", name, e)),
                    }
                }
                Err(e) => errors.push(e),
            },
        }
    }
    Ok(BatchOpResult { ok_count, errors })
}

#[tauri::command]
pub fn trash_items(paths: Vec<String>) -> Result<BatchOpResult, String> {
    let mut ok_count = 0usize;
    let mut errors = Vec::new();
    for p_str in paths {
        let p = Path::new(&p_str);
        if !p.exists() {
            errors.push(format!("Bulunamadı: {}", p_str));
            continue;
        }
        if is_protected_system_path(p) {
            errors.push(format!("Korunan sistem yolu silinemez: {}", p_str));
            continue;
        }
        match trash::delete(p) {
            Ok(_) => ok_count += 1,
            Err(e) => errors.push(format!("{}: {}", p_str, e)),
        }
    }
    Ok(BatchOpResult { ok_count, errors })
}

#[tauri::command]
pub fn permanent_delete_items(paths: Vec<String>, confirmed: bool) -> Result<BatchOpResult, String> {
    if !confirmed {
        return Err("Kalıcı silme için onay gerekiyor.".to_string());
    }
    let mut ok_count = 0usize;
    let mut errors = Vec::new();
    for p_str in paths {
        let p = Path::new(&p_str);
        if !p.exists() {
            errors.push(format!("Bulunamadı: {}", p_str));
            continue;
        }
        if is_protected_system_path(p) {
            errors.push(format!("Korunan sistem yolu silinemez: {}", p_str));
            continue;
        }
        let res = if p.is_dir() {
            fs::remove_dir_all(p)
        } else {
            fs::remove_file(p)
        };
        match res {
            Ok(_) => ok_count += 1,
            Err(e) => errors.push(format!("{}: {}", p_str, e)),
        }
    }
    Ok(BatchOpResult { ok_count, errors })
}

fn to_title_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut capitalize_next = true;
    for ch in s.chars() {
        if ch.is_whitespace() || ch == '_' || ch == '-' || ch == '.' {
            capitalize_next = true;
            out.push(ch);
        } else if capitalize_next {
            for uc in ch.to_uppercase() {
                out.push(uc);
            }
            capitalize_next = false;
        } else {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        }
    }
    out
}

#[tauri::command]
pub fn preview_batch_rename(paths: Vec<String>, rule: BatchRenameRule) -> Result<Vec<RenamePreviewItem>, String> {
    let regex_opt = if rule.use_regex && !rule.find.is_empty() {
        let pat = if rule.case_sensitive {
            rule.find.clone()
        } else {
            format!("(?i){}", rule.find)
        };
        Some(Regex::new(&pat).map_err(|e| format!("Geçersiz Regex: {}", e))?)
    } else {
        None
    };

    let pad = rule.counter_pad.clamp(1, 8);
    let mut seen_targets: HashSet<String> = HashSet::new();
    let mut items = Vec::with_capacity(paths.len());

    for (idx, p_str) in paths.iter().enumerate() {
        let p = Path::new(p_str);
        let orig_name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| p_str.clone());
        let is_dir = p.is_dir();
        let (stem, ext) = if is_dir {
            (orig_name.clone(), String::new())
        } else {
            let st = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| orig_name.clone());
            let ex = p
                .extension()
                .map(|e| format!(".{}", e.to_string_lossy()))
                .unwrap_or_default();
            (st, ex)
        };

        let mut next_stem = stem.clone();
        if !rule.find.is_empty() {
            if let Some(re) = &regex_opt {
                next_stem = re.replace_all(&next_stem, rule.replace.as_str()).to_string();
            } else if rule.case_sensitive {
                next_stem = next_stem.replace(&rule.find, &rule.replace);
            } else {
                let re_lit = Regex::new(&format!("(?i){}", regex::escape(&rule.find)))
                    .map_err(|e| e.to_string())?;
                next_stem = re_lit.replace_all(&next_stem, regex::NoExpand(&rule.replace)).to_string();
            }
        }

        if !rule.prefix.is_empty() {
            next_stem = format!("{}{}", rule.prefix, next_stem);
        }
        if !rule.suffix.is_empty() {
            next_stem = format!("{}{}", next_stem, rule.suffix);
        }

        if rule.add_counter {
            let num_str = format!("{:0width$}", rule.counter_start + idx, width = pad);
            if rule.counter_position == "prefix" {
                next_stem = format!("{}_{}", num_str, next_stem);
            } else {
                next_stem = format!("{}_{}", next_stem, num_str);
            }
        }

        next_stem = match rule.case_mode.as_str() {
            "lower" => next_stem.to_lowercase(),
            "upper" => next_stem.to_uppercase(),
            "title" => to_title_case(&next_stem),
            _ => next_stem,
        };

        let new_name = format!("{}{}", next_stem, ext);
        let parent = p.parent().unwrap_or_else(|| Path::new(""));
        let new_path = parent.join(&new_name).to_string_lossy().to_string();
        let norm_target = new_path.to_lowercase();

        let mut conflict = None;
        if let Err(e) = validate_filename(&new_name) {
            conflict = Some(e);
        } else if !seen_targets.insert(norm_target) {
            conflict = Some("Çakışan hedef dosya adı".to_string());
        } else if new_name != orig_name && Path::new(&new_path).exists() {
            conflict = Some("Diskte aynı isimde dosya zaten var".to_string());
        }

        let changed = new_name != orig_name;
        items.push(RenamePreviewItem {
            original_path: p_str.clone(),
            original_name: orig_name,
            new_name,
            new_path,
            changed,
            conflict,
        });
    }

    Ok(items)
}

#[tauri::command]
pub fn apply_batch_rename(pairs: Vec<RenamePair>) -> Result<BatchOpResult, String> {
    let mut ok_count = 0usize;
    let mut errors = Vec::new();
    for pair in pairs {
        if pair.original_path == pair.new_path {
            continue;
        }
        let src = Path::new(&pair.original_path);
        let dst = Path::new(&pair.new_path);
        if is_protected_system_path(src) {
            errors.push(format!("Korunan yol: {}", pair.original_path));
            continue;
        }
        if dst.exists() {
            errors.push(format!("Zaten mevcut: {}", pair.new_path));
            continue;
        }
        match fs::rename(src, dst) {
            Ok(_) => ok_count += 1,
            Err(e) => errors.push(format!("{}: {}", pair.original_path, e)),
        }
    }
    Ok(BatchOpResult { ok_count, errors })
}

#[tauri::command]
pub fn open_item(path: String) -> Result<(), String> {
    let p = Path::new(&path);
    if !p.exists() {
        return Err(format!("Bulunamadı: {}", path));
    }
    #[cfg(windows)]
    {
        Command::new("cmd")
            .args(["/C", "start", "", &path])
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg(&path).spawn().map_err(|e| e.to_string())?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open").arg(&path).spawn().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn reveal_in_explorer(path: String) -> Result<(), String> {
    let p = Path::new(&path);
    if !p.exists() {
        return Err(format!("Bulunamadı: {}", path));
    }
    #[cfg(windows)]
    {
        Command::new("explorer")
            .arg(format!("/select,{}", path))
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open").args(["-R", &path]).spawn().map_err(|e| e.to_string())?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let target = p.parent().unwrap_or(p);
        Command::new("xdg-open").arg(target).spawn().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn detect_document_studio(custom_path: Option<String>) -> DocumentStudioInfo {
    if let Some(cp) = custom_path {
        let trimmed = cp.trim();
        if !trimmed.is_empty() && Path::new(trimmed).is_file() {
            return DocumentStudioInfo {
                installed: true,
                exe_path: trimmed.to_string(),
                edition_label: Path::new(trimmed)
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "Document Studio".to_string()),
            };
        }
    }

    #[cfg(windows)]
    {
        let mut bases: Vec<PathBuf> = Vec::new();
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            bases.push(PathBuf::from(local).join("Programs"));
        }
        if let Ok(pf) = std::env::var("ProgramFiles") {
            bases.push(PathBuf::from(pf));
        }
        let candidates = [
            ("Document Studio Corporate", "Document Studio Corporate.exe", "Corporate"),
            ("Document Studio Commercial", "Document Studio Commercial.exe", "Commercial"),
            ("Document Studio", "Document Studio.exe", "Public"),
            ("document-studio", "Document Studio.exe", "Public"),
        ];
        for base in &bases {
            for (folder, exe, label) in candidates {
                let p = base.join(folder).join(exe);
                if p.is_file() {
                    return DocumentStudioInfo {
                        installed: true,
                        exe_path: p.to_string_lossy().to_string(),
                        edition_label: label.to_string(),
                    };
                }
            }
        }
    }

    DocumentStudioInfo {
        installed: false,
        exe_path: String::new(),
        edition_label: String::new(),
    }
}

#[tauri::command]
pub fn send_to_document_studio(
    action: String,
    paths: Vec<String>,
    custom_path: Option<String>,
) -> Result<String, String> {
    if paths.is_empty() {
        return Err("En az bir dosya veya klasör seçilmelidir.".to_string());
    }
    let allowed = ["open", "print", "merge", "to-pdf", "direct-print"];
    if !allowed.contains(&action.as_str()) {
        return Err(format!("Geçersiz eylem: {}", action));
    }
    let info = detect_document_studio(custom_path);
    if !info.installed {
        return Err("Document Studio kurulumu bulunamadı. Ayarlar'dan EXE yolunu seçebilirsiniz.".to_string());
    }
    let mut cmd = Command::new(&info.exe_path);
    cmd.arg("--action").arg(&action);
    for p in &paths {
        cmd.arg(p);
    }
    cmd.spawn()
        .map_err(|e| format!("Document Studio başlatılamadı: {}", e))?;
    Ok(info.exe_path)
}

fn add_path_to_zip<W: io::Write + io::Seek>(
    zw: &mut ZipWriter<W>,
    src: &Path,
    archive_prefix: &str,
    opts: SimpleFileOptions,
) -> Result<(), String> {
    let meta = fs::symlink_metadata(src).map_err(|e| format!("{}: {}", src.display(), e))?;
    if meta.is_dir() {
        let dir_entry = format!("{}/", archive_prefix.trim_end_matches('/'));
        zw.add_directory(&dir_entry, opts).map_err(|e| e.to_string())?;
        for child_res in fs::read_dir(src).map_err(|e| format!("{}: {}", src.display(), e))? {
            let child = child_res.map_err(|e| e.to_string())?;
            let child_name = child.file_name().to_string_lossy().to_string();
            let next_prefix = format!("{}/{}", archive_prefix.trim_end_matches('/'), child_name);
            add_path_to_zip(zw, &child.path(), &next_prefix, opts)?;
        }
    } else if !is_cloud_placeholder_meta(&meta) {
        zw.start_file(archive_prefix, opts).map_err(|e| e.to_string())?;
        let mut f = File::open(src).map_err(|e| format!("{}: {}", src.display(), e))?;
        io::copy(&mut f, zw).map_err(|e| format!("{}: {}", src.display(), e))?;
    }
    Ok(())
}

#[tauri::command]
pub fn create_zip_archive(sources: Vec<String>, dest_zip: Option<String>) -> Result<String, String> {
    if sources.is_empty() {
        return Err("Arşivlemek için en az bir dosya veya klasör seçin.".to_string());
    }
    let first = Path::new(&sources[0]);
    let parent = first.parent().unwrap_or_else(|| Path::new("."));
    let out_path = match dest_zip.filter(|s| !s.trim().is_empty()) {
        Some(custom) => PathBuf::from(custom),
        None => {
            let base_name = if sources.len() == 1 {
                let stem = first
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "archive".to_string());
                format!("{}.zip", stem)
            } else {
                let p_name = parent
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "archive".to_string());
                format!("{}_arsiv.zip", p_name)
            };
            unique_dest_path(parent, &base_name)
        }
    };

    let out_file = File::create(&out_path).map_err(|e| format!("ZIP oluşturulamadı: {}", e))?;
    let mut zw = ZipWriter::new(out_file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    for src_str in &sources {
        let src = Path::new(src_str);
        if !src.exists() {
            return Err(format!("Bulunamadı: {}", src_str));
        }
        let name = src
            .file_name()
            .map(|n| n.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|| "item".to_string());
        add_path_to_zip(&mut zw, src, &name, opts)?;
    }
    zw.finish().map_err(|e| format!("ZIP kapatılamadı: {}", e))?;
    Ok(out_path.to_string_lossy().to_string())
}

#[tauri::command]
pub fn extract_zip_archive(zip_path: String, dest_dir: Option<String>) -> Result<String, String> {
    extract_archive(zip_path, dest_dir)
}

#[tauri::command]
pub fn extract_archive(archive_path: String, dest_dir: Option<String>) -> Result<String, String> {
    extract_archive_sync(ArchiveExtractParams {
        archive_path,
        dest_dir,
        selected_entries: None,
        password: None,
    })
    .map(|r| r.dest_dir)
}

struct DiffSideEntry {
    rel_display: String,
    full_path: String,
    is_dir: bool,
    size: u64,
    modified_ms: i64,
}

fn collect_diff_entries(root: &Path, recursive: bool) -> Result<HashMap<String, DiffSideEntry>, String> {
    if !root.is_dir() {
        return Err(format!("Klasör bulunamadı: {}", root.display()));
    }
    let mut map = HashMap::new();
    let max_depth = if recursive { usize::MAX } else { 1 };
    let walker = WalkDir::new(root)
        .follow_links(false)
        .skip_hidden(false)
        .max_depth(max_depth)
        .process_read_dir(|_d, _p, _s, children| {
            children.retain(|res| match res {
                Ok(ent) => {
                    let name = ent.file_name.to_string_lossy();
                    !(ent.file_type.is_dir() && is_ignored_system_dir(&name))
                }
                Err(_) => false,
            });
        });

    for ent_res in walker {
        let Ok(ent) = ent_res else { continue };
        if ent.depth == 0 {
            continue;
        }
        let full = ent.path();
        let Ok(meta) = fs::symlink_metadata(&full) else {
            continue;
        };
        let is_dir = meta.is_dir();
        if is_dir {
            continue;
        }
        let Ok(rel) = full.strip_prefix(root) else {
            continue;
        };
        let rel_display = rel.to_string_lossy().replace('\\', "/");
        let key = rel_display.to_lowercase();
        let size = if is_cloud_placeholder_meta(&meta) {
            meta.len()
        } else {
            meta.len()
        };
        map.insert(
            key,
            DiffSideEntry {
                rel_display,
                full_path: full.to_string_lossy().to_string(),
                is_dir,
                size,
                modified_ms: modified_ms(&meta),
            },
        );
    }
    Ok(map)
}

pub fn compare_folders_sync(left_dir: &Path, right_dir: &Path, recursive: bool) -> Result<FolderDiffResult, String> {
    let t0 = Instant::now();
    let left_map = collect_diff_entries(left_dir, recursive)?;
    let right_map = collect_diff_entries(right_dir, recursive)?;

    let mut all_keys: HashSet<String> = HashSet::new();
    all_keys.extend(left_map.keys().cloned());
    all_keys.extend(right_map.keys().cloned());

    let mut items = Vec::new();
    let mut left_only_count = 0usize;
    let mut right_only_count = 0usize;
    let mut modified_count = 0usize;
    let mut same_count = 0usize;

    for k in all_keys {
        match (left_map.get(&k), right_map.get(&k)) {
            (Some(l), None) => {
                left_only_count += 1;
                items.push(FolderDiffItem {
                    rel_path: l.rel_display.clone(),
                    status: "left_only".to_string(),
                    is_dir: l.is_dir,
                    left_path: Some(l.full_path.clone()),
                    right_path: None,
                    left_size: Some(l.size),
                    right_size: None,
                    left_modified_ms: Some(l.modified_ms),
                    right_modified_ms: None,
                });
            }
            (None, Some(r)) => {
                right_only_count += 1;
                items.push(FolderDiffItem {
                    rel_path: r.rel_display.clone(),
                    status: "right_only".to_string(),
                    is_dir: r.is_dir,
                    left_path: None,
                    right_path: Some(r.full_path.clone()),
                    left_size: None,
                    right_size: Some(r.size),
                    left_modified_ms: None,
                    right_modified_ms: Some(r.modified_ms),
                });
            }
            (Some(l), Some(r)) => {
                let time_diff = (l.modified_ms - r.modified_ms).abs();
                if l.size == r.size && time_diff <= 2000 {
                    same_count += 1;
                } else {
                    modified_count += 1;
                    items.push(FolderDiffItem {
                        rel_path: l.rel_display.clone(),
                        status: "modified".to_string(),
                        is_dir: l.is_dir,
                        left_path: Some(l.full_path.clone()),
                        right_path: Some(r.full_path.clone()),
                        left_size: Some(l.size),
                        right_size: Some(r.size),
                        left_modified_ms: Some(l.modified_ms),
                        right_modified_ms: Some(r.modified_ms),
                    });
                }
            }
            (None, None) => {}
        }
    }

    items.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    if items.len() > 2000 {
        items.truncate(2000);
    }

    Ok(FolderDiffResult {
        left_dir: left_dir.to_string_lossy().to_string(),
        right_dir: right_dir.to_string_lossy().to_string(),
        items,
        left_only_count,
        right_only_count,
        modified_count,
        same_count,
        elapsed_ms: t0.elapsed().as_millis() as u64,
    })
}

#[tauri::command]
pub async fn compare_folders(left_dir: String, right_dir: String, recursive: bool) -> Result<FolderDiffResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        compare_folders_sync(Path::new(left_dir.trim()), Path::new(right_dir.trim()), recursive)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn get_shell_context_menu_status() -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new("reg")
            .args(["query", r"HKCU\Software\Classes\Directory\shell\FileStudio"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[tauri::command]
pub fn set_shell_context_menu(enabled: bool) -> Result<bool, String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let keys = [
            r"HKCU\Software\Classes\Directory\shell\FileStudio",
            r"HKCU\Software\Classes\Directory\Background\shell\FileStudio",
        ];
        let archive_exts = [".zip", ".7z", ".rar", ".tar", ".gz", ".tgz", ".001"];

        if !enabled {
            for k in keys {
                let _ = Command::new("reg")
                    .args(["delete", k, "/f"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output();
            }
            for ext in archive_exts {
                let k = format!(
                    r"HKCU\Software\Classes\SystemFileAssociations\{}\shell\FileStudioArchive",
                    ext
                );
                let _ = Command::new("reg")
                    .args(["delete", &k, "/f"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output();
            }
            return Ok(false);
        }

        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe_clean = exe.to_string_lossy().to_string();
        let exe_clean = exe_clean.strip_prefix(r"\\?\").unwrap_or(&exe_clean);

        let run_reg = |args: &[&str]| -> Result<(), String> {
            let out = Command::new("reg")
                .args(args)
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| e.to_string())?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
            Ok(())
        };

        let icon_val = format!("{},0", exe_clean);
        let cmd_dir = format!("\"{}\" \"%1\"", exe_clean);
        let cmd_bg = format!("\"{}\" \"%V\"", exe_clean);

        run_reg(&["add", keys[0], "/ve", "/t", "REG_SZ", "/d", "File Studio ile Aç", "/f"])?;
        run_reg(&["add", keys[0], "/v", "Icon", "/t", "REG_SZ", "/d", &icon_val, "/f"])?;
        run_reg(&[
            "add",
            &format!(r"{}\command", keys[0]),
            "/ve",
            "/t",
            "REG_SZ",
            "/d",
            &cmd_dir,
            "/f",
        ])?;

        run_reg(&["add", keys[1], "/ve", "/t", "REG_SZ", "/d", "File Studio ile Aç", "/f"])?;
        run_reg(&["add", keys[1], "/v", "Icon", "/t", "REG_SZ", "/d", &icon_val, "/f"])?;
        run_reg(&[
            "add",
            &format!(r"{}\command", keys[1]),
            "/ve",
            "/t",
            "REG_SZ",
            "/d",
            &cmd_bg,
            "/f",
        ])?;

        for ext in archive_exts {
            let k = format!(
                r"HKCU\Software\Classes\SystemFileAssociations\{}\shell\FileStudioArchive",
                ext
            );
            run_reg(&[
                "add",
                &k,
                "/ve",
                "/t",
                "REG_SZ",
                "/d",
                "File Studio Arşiv Stüdyosu ile Aç",
                "/f",
            ])?;
            run_reg(&["add", &k, "/v", "Icon", "/t", "REG_SZ", "/d", &icon_val, "/f"])?;
            run_reg(&[
                "add",
                &format!(r"{}\command", k),
                "/ve",
                "/t",
                "REG_SZ",
                "/d",
                &cmd_dir,
                "/f",
            ])?;
        }

        Ok(true)
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Err("Yalnızca Windows'ta desteklenir.".to_string())
    }
}
