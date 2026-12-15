use crate::fs_utils::{is_cloud_placeholder_meta, is_ignored_system_dir, is_protected_system_path, modified_ms};
use crate::CancelState;
use jwalk::WalkDir;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use tauri::{AppHandle, Emitter, State};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanerTargetItem {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanerCategory {
    pub id: String,
    pub risk: String,
    pub total_bytes: u64,
    pub item_count: usize,
    pub items: Vec<CleanerTargetItem>,
    pub all_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmptyFolderItem {
    pub path: String,
    pub name: String,
    pub parent: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateFileInfo {
    pub path: String,
    pub name: String,
    pub parent: String,
    pub modified_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    pub hash: String,
    pub size: u64,
    pub reclaimable_bytes: u64,
    pub files: Vec<DuplicateFileInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateScanResult {
    pub groups: Vec<DuplicateGroup>,
    pub total_groups: usize,
    pub total_duplicate_files: usize,
    pub total_reclaimable_bytes: u64,
    pub skipped_cloud_count: usize,
    pub elapsed_ms: u64,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupExecutionResult {
    pub deleted_count: usize,
    pub freed_bytes: u64,
    pub failed: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZeroByteFileItem {
    pub path: String,
    pub name: String,
    pub parent: String,
    pub modified_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecycleBinInfo {
    pub item_count: usize,
    pub total_bytes: u64,
    pub supported: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CleanerProgress {
    task: String,
    scanned: usize,
    matched: usize,
    detail: String,
}

fn dir_size_bytes(dir: &Path) -> u64 {
    let mut sum = 0u64;
    for ent in WalkDir::new(dir).follow_links(false).skip_hidden(false) {
        if let Ok(e) = ent {
            if !e.file_type.is_dir() {
                if let Ok(m) = fs::symlink_metadata(e.path()) {
                    if !is_cloud_placeholder_meta(&m) {
                        sum = sum.saturating_add(m.len());
                    }
                }
            }
        }
    }
    sum
}

fn collect_cache_dirs(paths: &[PathBuf], older_than_secs: Option<u64>) -> (u64, usize, Vec<CleanerTargetItem>, Vec<String>) {
    let mut total_bytes = 0u64;
    let mut item_count = 0usize;
    let mut items = Vec::new();
    let mut all_paths = Vec::new();
    let now = SystemTime::now();

    for base in paths {
        if !base.is_dir() {
            continue;
        }
        let Ok(rd) = fs::read_dir(base) else { continue };
        for entry in rd.flatten() {
            let p = entry.path();
            if is_protected_system_path(&p) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&p) else { continue };
            if let Some(min_age) = older_than_secs {
                if let Ok(mod_t) = meta.modified() {
                    if let Ok(age) = now.duration_since(mod_t) {
                        if age.as_secs() < min_age {
                            continue;
                        }
                    }
                }
            }
            let is_dir = meta.is_dir();
            if !is_dir && is_cloud_placeholder_meta(&meta) {
                continue;
            }
            let sz = if is_dir { dir_size_bytes(&p) } else { meta.len() };
            total_bytes = total_bytes.saturating_add(sz);
            item_count += 1;
            let p_str = p.to_string_lossy().to_string();
            all_paths.push(p_str.clone());
            if items.len() < 200 {
                items.push(CleanerTargetItem {
                    path: p_str,
                    name: entry.file_name().to_string_lossy().to_string(),
                    size: sz,
                    is_dir,
                });
            }
        }
    }
    items.sort_by(|a, b| b.size.cmp(&a.size));
    (total_bytes, item_count, items, all_paths)
}

#[tauri::command]
pub async fn scan_cleaner_categories() -> Result<Vec<CleanerCategory>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut categories = Vec::new();

        // 1. User Temp (>24h old so active app handles are left untouched)
        let temp_roots = vec![std::env::temp_dir()];
        let (t_bytes, t_cnt, t_items, t_paths) = collect_cache_dirs(&temp_roots, Some(86_400));
        categories.push(CleanerCategory {
            id: "user_temp".to_string(),
            risk: "safe".to_string(),
            total_bytes: t_bytes,
            item_count: t_cnt,
            items: t_items,
            all_paths: t_paths,
        });

        // 2. Browser caches ONLY (never cookies/profiles/passwords)
        let mut browser_cache_dirs = Vec::new();
        if let Some(local) = dirs::cache_dir().or_else(|| std::env::var("LOCALAPPDATA").ok().map(PathBuf::from)) {
            let candidates = [
                local.join("Google").join("Chrome").join("User Data").join("Default").join("Cache").join("Cache_Data"),
                local.join("Google").join("Chrome").join("User Data").join("Default").join("Code Cache"),
                local.join("Microsoft").join("Edge").join("User Data").join("Default").join("Cache").join("Cache_Data"),
                local.join("Microsoft").join("Edge").join("User Data").join("Default").join("Code Cache"),
                local.join("BraveSoftware").join("Brave-Browser").join("User Data").join("Default").join("Cache").join("Cache_Data"),
            ];
            browser_cache_dirs.extend(candidates);
        }
        let (b_bytes, b_cnt, b_items, b_paths) = collect_cache_dirs(&browser_cache_dirs, None);
        categories.push(CleanerCategory {
            id: "browser_cache".to_string(),
            risk: "safe".to_string(),
            total_bytes: b_bytes,
            item_count: b_cnt,
            items: b_items,
            all_paths: b_paths,
        });

        // 3. Developer & packaging caches (pip, npm, pyinstaller, electron, cargo)
        let mut dev_dirs = Vec::new();
        if let Some(local) = std::env::var("LOCALAPPDATA").ok().map(PathBuf::from) {
            dev_dirs.push(local.join("pip").join("Cache"));
            dev_dirs.push(local.join("npm-cache"));
            dev_dirs.push(local.join("pyinstaller"));
            dev_dirs.push(local.join("electron").join("Cache"));
            dev_dirs.push(local.join("electron-builder").join("Cache"));
        }
        if let Some(roam) = dirs::config_dir() {
            dev_dirs.push(roam.join("npm-cache"));
        }
        if let Some(home) = dirs::home_dir() {
            dev_dirs.push(home.join(".cargo").join("registry").join("cache"));
        }
        let (d_bytes, d_cnt, d_items, d_paths) = collect_cache_dirs(&dev_dirs, Some(3600));
        categories.push(CleanerCategory {
            id: "dev_caches".to_string(),
            risk: "review".to_string(),
            total_bytes: d_bytes,
            item_count: d_cnt,
            items: d_items,
            all_paths: d_paths,
        });

        // 4. Crash dumps
        let mut dump_dirs = Vec::new();
        if let Some(local) = std::env::var("LOCALAPPDATA").ok().map(PathBuf::from) {
            dump_dirs.push(local.join("CrashDumps"));
        }
        let (c_bytes, c_cnt, c_items, c_paths) = collect_cache_dirs(&dump_dirs, None);
        categories.push(CleanerCategory {
            id: "crash_dumps".to_string(),
            risk: "safe".to_string(),
            total_bytes: c_bytes,
            item_count: c_cnt,
            items: c_items,
            all_paths: c_paths,
        });

        // 5. Old installer packages in Downloads (>14 days old)
        let mut inst_bytes = 0u64;
        let mut inst_cnt = 0usize;
        let mut inst_items = Vec::new();
        let mut inst_paths = Vec::new();
        let now = SystemTime::now();
        if let Some(dl_dir) = dirs::download_dir() {
            if let Ok(rd) = fs::read_dir(&dl_dir) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    let Ok(meta) = fs::symlink_metadata(&p) else { continue };
                    if meta.is_dir() || is_cloud_placeholder_meta(&meta) {
                        continue;
                    }
                    let ext = p
                        .extension()
                        .map(|e| e.to_string_lossy().to_lowercase())
                        .unwrap_or_default();
                    if !matches!(
                        ext.as_str(),
                        "exe"
                            | "msi"
                            | "fzip"
                            | "msix"
                            | "cab"
                            | "msp"
                            | "dmg"
                            | "pkg"
                            | "deb"
                            | "rpm"
                            | "appimage"
                    ) {
                        continue;
                    }
                    let old_enough = meta
                        .modified()
                        .ok()
                        .and_then(|m| now.duration_since(m).ok())
                        .map(|d| d.as_secs() >= 14 * 86_400)
                        .unwrap_or(false);
                    if !old_enough {
                        continue;
                    }
                    let sz = meta.len();
                    inst_bytes = inst_bytes.saturating_add(sz);
                    inst_cnt += 1;
                    let p_str = p.to_string_lossy().to_string();
                    inst_paths.push(p_str.clone());
                    if inst_items.len() < 200 {
                        inst_items.push(CleanerTargetItem {
                            path: p_str,
                            name: entry.file_name().to_string_lossy().to_string(),
                            size: sz,
                            is_dir: false,
                        });
                    }
                }
            }
        }
        inst_items.sort_by(|a, b| b.size.cmp(&a.size));
        categories.push(CleanerCategory {
            id: "old_installers".to_string(),
            risk: "review".to_string(),
            total_bytes: inst_bytes,
            item_count: inst_cnt,
            items: inst_items,
            all_paths: inst_paths,
        });

        Ok(categories)
    })
    .await
    .map_err(|e| e.to_string())?
}

pub fn find_empty_folders_sync(root_path: &Path, cancel_flag: &AtomicBool) -> Result<Vec<EmptyFolderItem>, String> {
    if !root_path.is_dir() {
        return Err(format!("Klasör bulunamadı: {}", root_path.display()));
    }
    let mut dirs_by_depth: Vec<(usize, PathBuf)> = Vec::new();
    let walker = WalkDir::new(root_path)
        .follow_links(false)
        .skip_hidden(false)
        .process_read_dir(|_d, _p, _s, children| {
            children.retain(|res| match res {
                Ok(ent) => {
                    if ent.file_type.is_dir() {
                        let name = ent.file_name.to_string_lossy();
                        return !name.starts_with('.') && !is_ignored_system_dir(&name);
                    }
                    false
                }
                Err(_) => false,
            });
        });

    for entry in walker.into_iter().flatten() {
        if cancel_flag.load(Ordering::Relaxed) {
            break;
        }
        if entry.depth > 0 && entry.file_type.is_dir() {
            dirs_by_depth.push((entry.depth, entry.path()));
        }
    }

    dirs_by_depth.sort_by(|a, b| b.0.cmp(&a.0));
    let mut empty_set: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    let mut out = Vec::new();

    for (_d, dir) in dirs_by_depth {
        if is_protected_system_path(&dir) {
            continue;
        }
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        let mut all_children_empty = true;
        for child in rd {
            match child {
                Ok(c) => {
                    let cp = c.path();
                    if !empty_set.contains(&cp) {
                        all_children_empty = false;
                        break;
                    }
                }
                Err(_) => {
                    all_children_empty = false;
                    break;
                }
            }
        }
        if all_children_empty {
            empty_set.insert(dir.clone());
            out.push(EmptyFolderItem {
                name: dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                parent: dir.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
                path: dir.to_string_lossy().to_string(),
            });
        }
    }

    Ok(out)
}

#[tauri::command]
pub async fn scan_empty_folders(
    cancel_state: State<'_, CancelState>,
    root_path: String,
) -> Result<Vec<EmptyFolderItem>, String> {
    let flag = cancel_state.reset();
    tauri::async_runtime::spawn_blocking(move || find_empty_folders_sync(Path::new(&root_path), &flag))
        .await
        .map_err(|e| e.to_string())?
}

fn partial_blake3(path: &Path, size: u64) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 4096];
    let n1 = f.read(&mut buf).ok()?;
    hasher.update(&buf[..n1]);
    if size > 8192 {
        if f.seek(SeekFrom::End(-4096)).is_ok() {
            if let Ok(n2) = f.read(&mut buf) {
                hasher.update(&buf[..n2]);
            }
        }
    }
    Some(hasher.finalize().to_hex().to_string())
}

fn full_blake3(path: &Path) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 65_536];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(hasher.finalize().to_hex().to_string())
}

pub fn find_duplicates_sync<F>(
    roots: Vec<String>,
    min_size_bytes: u64,
    include_hidden: bool,
    cancel_flag: Arc<AtomicBool>,
    on_progress: F,
) -> Result<DuplicateScanResult, String>
where
    F: Fn(usize, &str),
{
    let t0 = Instant::now();
    let min_sz = min_size_bytes.max(1);
    let mut by_size: HashMap<u64, Vec<(PathBuf, i64)>> = HashMap::new();
    let mut skipped_cloud_count = 0usize;
    let mut scanned = 0usize;
    let mut cancelled = false;
    let mut last_emit = Instant::now();

    for r_str in &roots {
        if cancel_flag.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }
        let rp = Path::new(r_str);
        if !rp.is_dir() {
            continue;
        }
        let walker = WalkDir::new(rp)
            .follow_links(false)
            .skip_hidden(false)
            .process_read_dir(move |_d, _p, _s, children| {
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

        for ent_res in walker {
            if cancel_flag.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }
            let Ok(ent) = ent_res else { continue };
            if ent.file_type.is_dir() {
                continue;
            }
            let p = ent.path();
            let Ok(meta) = fs::symlink_metadata(&p) else { continue };
            if is_cloud_placeholder_meta(&meta) {
                skipped_cloud_count += 1;
                continue;
            }
            let sz = meta.len();
            if sz < min_sz {
                continue;
            }
            scanned += 1;
            by_size.entry(sz).or_default().push((p, modified_ms(&meta)));
            if scanned % 500 == 0 && last_emit.elapsed() >= Duration::from_millis(120) {
                on_progress(scanned, &ent.file_name.to_string_lossy());
                last_emit = Instant::now();
            }
        }
    }

    // Stage 2: Partial BLAKE3 on size-collision candidates
    let size_candidates: Vec<(u64, PathBuf, i64)> = by_size
        .into_iter()
        .filter(|(_, list)| list.len() > 1)
        .flat_map(|(sz, list)| list.into_iter().map(move |(p, m)| (sz, p, m)))
        .collect();

    let partial_results: Vec<(u64, String, PathBuf, i64)> = size_candidates
        .par_iter()
        .filter_map(|(sz, p, m)| {
            if cancel_flag.load(Ordering::Relaxed) {
                return None;
            }
            let ph = partial_blake3(p, *sz)?;
            Some((*sz, ph, p.clone(), *m))
        })
        .collect();

    let mut by_partial: HashMap<(u64, String), Vec<(PathBuf, i64)>> = HashMap::new();
    for (sz, ph, p, m) in partial_results {
        by_partial.entry((sz, ph)).or_default().push((p, m));
    }

    // Stage 3: Full BLAKE3 on partial-hash collisions
    let full_candidates: Vec<(u64, PathBuf, i64)> = by_partial
        .into_iter()
        .filter(|(_, list)| list.len() > 1)
        .flat_map(|((sz, _), list)| list.into_iter().map(move |(p, m)| (sz, p, m)))
        .collect();

    let full_results: Vec<(u64, String, PathBuf, i64)> = full_candidates
        .par_iter()
        .filter_map(|(sz, p, m)| {
            if cancel_flag.load(Ordering::Relaxed) {
                return None;
            }
            let fh = full_blake3(p)?;
            Some((*sz, fh, p.clone(), *m))
        })
        .collect();

    let mut by_full: HashMap<(u64, String), Vec<(PathBuf, i64)>> = HashMap::new();
    for (sz, fh, p, m) in full_results {
        by_full.entry((sz, fh)).or_default().push((p, m));
    }

    let mut groups = Vec::new();
    let mut total_dup_files = 0usize;
    let mut total_reclaimable = 0u64;

    for ((sz, hash), files) in by_full {
        if files.len() < 2 {
            continue;
        }
        let mut file_infos: Vec<DuplicateFileInfo> = files
            .into_iter()
            .map(|(p, m)| DuplicateFileInfo {
                name: p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                parent: p.parent().map(|pp| pp.to_string_lossy().to_string()).unwrap_or_default(),
                path: p.to_string_lossy().to_string(),
                modified_ms: m,
            })
            .collect();
        file_infos.sort_by(|a, b| a.modified_ms.cmp(&b.modified_ms).then_with(|| a.path.cmp(&b.path)));
        let dup_extra = (file_infos.len() - 1) as u64;
        let reclaimable = sz.saturating_mul(dup_extra);
        total_dup_files += file_infos.len() - 1;
        total_reclaimable = total_reclaimable.saturating_add(reclaimable);
        groups.push(DuplicateGroup {
            hash,
            size: sz,
            reclaimable_bytes: reclaimable,
            files: file_infos,
        });
    }

    groups.sort_by(|a, b| b.reclaimable_bytes.cmp(&a.reclaimable_bytes));
    let total_groups = groups.len();

    Ok(DuplicateScanResult {
        groups,
        total_groups,
        total_duplicate_files: total_dup_files,
        total_reclaimable_bytes: total_reclaimable,
        skipped_cloud_count,
        elapsed_ms: t0.elapsed().as_millis() as u64,
        cancelled,
    })
}

#[tauri::command]
pub async fn scan_duplicates(
    app: AppHandle,
    cancel_state: State<'_, CancelState>,
    roots: Vec<String>,
    min_size_bytes: Option<u64>,
    include_hidden: Option<bool>,
) -> Result<DuplicateScanResult, String> {
    let flag = cancel_state.reset();
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        find_duplicates_sync(
            roots,
            min_size_bytes.unwrap_or(1024),
            include_hidden.unwrap_or(false),
            flag,
            move |scanned, detail| {
                let _ = app_handle.emit(
                    "task:progress",
                    CleanerProgress {
                        task: "duplicates".to_string(),
                        scanned,
                        matched: 0,
                        detail: detail.to_string(),
                    },
                );
            },
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn execute_cleanup(paths: Vec<String>, use_recycle_bin: Option<bool>) -> CleanupExecutionResult {
    let recycle = use_recycle_bin.unwrap_or(true);
    let mut deleted_count = 0usize;
    let mut freed_bytes = 0u64;
    let mut failed = Vec::new();

    for p_str in paths {
        let p = Path::new(&p_str);
        if !p.exists() {
            continue;
        }
        if is_protected_system_path(p) {
            failed.push(format!("Korunan sistem yolu engellendi: {}", p_str));
            continue;
        }
        let sz = match fs::symlink_metadata(p) {
            Ok(m) if m.is_dir() => dir_size_bytes(p),
            Ok(m) if is_cloud_placeholder_meta(&m) => 0,
            Ok(m) => m.len(),
            Err(_) => 0,
        };

        let op_res = if recycle {
            trash::delete(p).map_err(|e| e.to_string())
        } else if p.is_dir() {
            fs::remove_dir_all(p).map_err(|e| e.to_string())
        } else {
            fs::remove_file(p).map_err(|e| e.to_string())
        };

        match op_res {
            Ok(_) => {
                deleted_count += 1;
                freed_bytes = freed_bytes.saturating_add(sz);
            }
            Err(e) => failed.push(format!("{}: {}", p_str, e)),
        }
    }

    CleanupExecutionResult {
        deleted_count,
        freed_bytes,
        failed,
    }
}

pub fn find_zero_byte_files_sync(root_path: &Path, cancel_flag: &AtomicBool) -> Result<Vec<ZeroByteFileItem>, String> {
    if !root_path.is_dir() {
        return Err(format!("Klasör bulunamadı: {}", root_path.display()));
    }
    let mut out = Vec::new();
    let walker = WalkDir::new(root_path)
        .follow_links(false)
        .skip_hidden(false)
        .process_read_dir(|_d, _p, _s, children| {
            children.retain(|res| match res {
                Ok(ent) => {
                    let name = ent.file_name.to_string_lossy();
                    if ent.file_type.is_dir() && (name.starts_with('.') || is_ignored_system_dir(&name)) {
                        return false;
                    }
                    true
                }
                Err(_) => false,
            });
        });

    for entry in walker.into_iter().flatten() {
        if cancel_flag.load(Ordering::Relaxed) || out.len() >= 2000 {
            break;
        }
        if entry.file_type.is_dir() {
            continue;
        }
        let p = entry.path();
        if is_protected_system_path(&p) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&p) else { continue };
        if is_cloud_placeholder_meta(&meta) || meta.len() != 0 {
            continue;
        }
        out.push(ZeroByteFileItem {
            name: entry.file_name.to_string_lossy().to_string(),
            parent: p.parent().map(|pp| pp.to_string_lossy().to_string()).unwrap_or_default(),
            path: p.to_string_lossy().to_string(),
            modified_ms: modified_ms(&meta),
        });
    }
    Ok(out)
}

#[tauri::command]
pub async fn scan_zero_byte_files(
    cancel_state: State<'_, CancelState>,
    root_path: String,
) -> Result<Vec<ZeroByteFileItem>, String> {
    let flag = cancel_state.reset();
    tauri::async_runtime::spawn_blocking(move || find_zero_byte_files_sync(Path::new(&root_path), &flag))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_recycle_bin_info() -> Result<RecycleBinInfo, String> {
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(any(target_os = "windows", all(unix, not(target_os = "macos"))))]
        {
            let items = trash::os_limited::list().map_err(|e| e.to_string())?;
            let item_count = items.len();
            let mut total_bytes = 0u64;
            for item in &items {
                if let Ok(meta) = trash::os_limited::metadata(item) {
                    if let trash::TrashItemSize::Bytes(b) = meta.size {
                        total_bytes = total_bytes.saturating_add(b);
                    }
                }
            }
            Ok(RecycleBinInfo {
                item_count,
                total_bytes,
                supported: true,
            })
        }
        #[cfg(target_os = "macos")]
        {
            Ok(RecycleBinInfo {
                item_count: 0,
                total_bytes: 0,
                supported: false,
            })
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn empty_recycle_bin(confirmed: bool) -> Result<CleanupExecutionResult, String> {
    if !confirmed {
        return Err("Geri Dönüşüm Kutusu temizliği için onay gerekiyor.".to_string());
    }
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(any(target_os = "windows", all(unix, not(target_os = "macos"))))]
        {
            let items = trash::os_limited::list().map_err(|e| e.to_string())?;
            let cnt = items.len();
            let mut freed = 0u64;
            for item in &items {
                if let Ok(meta) = trash::os_limited::metadata(item) {
                    if let trash::TrashItemSize::Bytes(b) = meta.size {
                        freed = freed.saturating_add(b);
                    }
                }
            }
            if cnt > 0 {
                trash::os_limited::purge_all(items).map_err(|e| e.to_string())?;
            }
            Ok(CleanupExecutionResult {
                deleted_count: cnt,
                freed_bytes: freed,
                failed: Vec::new(),
            })
        }
        #[cfg(target_os = "macos")]
        {
            Err("macOS'ta Geri Dönüşüm Kutusu boşaltma desteklenmiyor.".to_string())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}
