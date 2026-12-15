use crate::fs_utils::{
    is_cloud_placeholder_meta, is_ignored_system_dir, is_protected_system_path, modified_ms,
};
use crate::CancelState;
use jwalk::WalkDirGeneric;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};

const MAX_CHILDREN_PER_NODE: usize = 24;
const MAX_TOP_FILES: usize = 100;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeNode {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub disk_bytes: u64,
    pub logical_bytes: u64,
    pub file_count: usize,
    pub cloud_count: usize,
    pub protected: bool,
    pub children: Vec<TreeNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LargeFileItem {
    pub name: String,
    pub path: String,
    pub parent: String,
    pub ext: String,
    pub size: u64,
    pub modified_ms: i64,
    pub protected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtBreakdownItem {
    pub ext: String,
    pub category: String,
    pub total_bytes: u64,
    pub file_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeavyFolderHint {
    pub name: String,
    pub path: String,
    pub kind: String,
    pub disk_bytes: u64,
    pub file_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskXRayResult {
    pub root: TreeNode,
    pub total_disk_bytes: u64,
    pub total_logical_bytes: u64,
    pub total_files: usize,
    pub total_dirs: usize,
    pub cloud_file_count: usize,
    pub cloud_logical_bytes: u64,
    pub top_files: Vec<LargeFileItem>,
    pub by_extension: Vec<ExtBreakdownItem>,
    pub heavy_dev_folders: Vec<HeavyFolderHint>,
    pub elapsed_ms: u64,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct XRayProgress {
    task: String,
    scanned: usize,
    matched: usize,
    detail: String,
}

struct DirAccum {
    disk_bytes: u64,
    logical_bytes: u64,
    file_count: usize,
    cloud_count: usize,
}

fn ext_category(ext: &str) -> &'static str {
    match ext {
        ".mp4" | ".mkv" | ".mov" | ".avi" | ".webm" => "Video",
        ".zip" | ".7z" | ".rar" | ".tar" | ".gz" | ".iso" => "Archives",
        ".pdf" | ".docx" | ".doc" | ".xlsx" | ".xls" | ".xlsm" | ".pptx" | ".ppt" => "Documents",
        ".png" | ".jpg" | ".jpeg" | ".webp" | ".gif" | ".bmp" | ".svg" | ".psd" => "Images",
        ".exe" | ".msi" | ".dll" | ".dmg" | ".deb" | ".appimage" => "Installers / Binaries",
        ".js" | ".ts" | ".tsx" | ".py" | ".rs" | ".rlib" | ".pdb" | ".o" | ".obj" | ".pyc" => {
            "Code / Build"
        }
        _ => "Other",
    }
}

fn classify_heavy_folder(name_lower: &str) -> Option<&'static str> {
    if name_lower == "node_modules" {
        Some("node_modules")
    } else if name_lower == "target" {
        Some("Rust target")
    } else if name_lower == ".venv" || name_lower == "venv" {
        Some("Python venv")
    } else if name_lower == "__pycache__" {
        Some("__pycache__")
    } else if name_lower == ".gradle" {
        Some("Gradle cache")
    } else if name_lower.starts_with("release-") || name_lower == "dist" || name_lower == "build" {
        Some("Build / Release output")
    } else {
        None
    }
}

fn build_pruned_tree(
    dir_path: &Path,
    depth: usize,
    max_depth: usize,
    dir_stats: &HashMap<PathBuf, DirAccum>,
    direct_children_dirs: &HashMap<PathBuf, Vec<PathBuf>>,
    direct_children_files: &HashMap<PathBuf, Vec<(String, PathBuf, u64, u64, usize)>>,
) -> TreeNode {
    let stats = dir_stats.get(dir_path);
    let name = dir_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| dir_path.to_string_lossy().to_string());

    let disk_bytes = stats.map(|s| s.disk_bytes).unwrap_or(0);
    let logical_bytes = stats.map(|s| s.logical_bytes).unwrap_or(0);
    let file_count = stats.map(|s| s.file_count).unwrap_or(0);
    let cloud_count = stats.map(|s| s.cloud_count).unwrap_or(0);

    let mut children = Vec::new();
    if depth < max_depth {
        if let Some(sub_dirs) = direct_children_dirs.get(dir_path) {
            for sd in sub_dirs {
                let st = dir_stats.get(sd);
                if st.map(|x| x.disk_bytes).unwrap_or(0) > 0 || st.map(|x| x.file_count).unwrap_or(0) > 0 {
                    children.push(build_pruned_tree(
                        sd,
                        depth + 1,
                        max_depth,
                        dir_stats,
                        direct_children_dirs,
                        direct_children_files,
                    ));
                }
            }
        }
        if let Some(files) = direct_children_files.get(dir_path) {
            for (fname, fpath, d_b, l_b, c_cnt) in files {
                if *d_b > 0 {
                    children.push(TreeNode {
                        name: fname.clone(),
                        path: fpath.to_string_lossy().to_string(),
                        is_dir: false,
                        disk_bytes: *d_b,
                        logical_bytes: *l_b,
                        file_count: 1,
                        cloud_count: *c_cnt,
                        protected: is_protected_system_path(fpath),
                        children: Vec::new(),
                    });
                }
            }
        }
        children.sort_by(|a, b| b.disk_bytes.cmp(&a.disk_bytes));
        if children.len() > MAX_CHILDREN_PER_NODE {
            let tail = children.split_off(MAX_CHILDREN_PER_NODE);
            let other_disk: u64 = tail.iter().map(|c| c.disk_bytes).sum();
            let other_log: u64 = tail.iter().map(|c| c.logical_bytes).sum();
            let other_cnt: usize = tail.iter().map(|c| c.file_count).sum();
            let other_cloud: usize = tail.iter().map(|c| c.cloud_count).sum();
            if other_disk > 0 || other_cnt > 0 {
                children.push(TreeNode {
                    name: format!("Diğer ({})", tail.len()),
                    path: dir_path.to_string_lossy().to_string(),
                    is_dir: true,
                    disk_bytes: other_disk,
                    logical_bytes: other_log,
                    file_count: other_cnt,
                    cloud_count: other_cloud,
                    protected: is_protected_system_path(dir_path),
                    children: Vec::new(),
                });
            }
        }
    }

    TreeNode {
        name,
        path: dir_path.to_string_lossy().to_string(),
        is_dir: true,
        disk_bytes,
        logical_bytes,
        file_count,
        cloud_count,
        protected: is_protected_system_path(dir_path),
        children,
    }
}

pub fn run_disk_xray<F>(
    root_path_str: String,
    max_tree_depth: usize,
    cancel_flag: Arc<AtomicBool>,
    on_progress: F,
) -> Result<DiskXRayResult, String>
where
    F: Fn(usize, &str),
{
    let t0 = Instant::now();
    let root = PathBuf::from(root_path_str.trim());
    if !root.is_dir() {
        return Err(format!("Klasör bulunamadı: {}", root_path_str));
    }
    let abs_root = root
        .canonicalize()
        .map(|p| {
            let s = p.to_string_lossy().to_string();
            PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s))
        })
        .unwrap_or(root);

    let mut dir_stats: HashMap<PathBuf, DirAccum> = HashMap::new();
    let mut direct_children_dirs: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    let mut direct_children_files: HashMap<PathBuf, Vec<(String, PathBuf, u64, u64, usize)>> = HashMap::new();
    let mut top_files: Vec<LargeFileItem> = Vec::new();
    let mut ext_totals: HashMap<String, (u64, usize)> = HashMap::new();

    let mut total_disk_bytes = 0u64;
    let mut total_logical_bytes = 0u64;
    let mut total_files = 0usize;
    let mut total_dirs = 0usize;
    let mut cloud_file_count = 0usize;
    let mut cloud_logical_bytes = 0u64;
    let mut cancelled = false;
    let mut last_emit = Instant::now();

    let walker = WalkDirGeneric::<((), Option<fs::Metadata>)>::new(&abs_root)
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
            for res in children.iter_mut() {
                if let Ok(ent) = res {
                    ent.client_state = fs::symlink_metadata(ent.path()).ok();
                }
            }
        });

    for entry_res in walker {
        if cancel_flag.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }
        let mut entry = match entry_res {
            Ok(e) => e,
            Err(_) => continue,
        };
        let p = entry.path();
        let meta = match entry.client_state.take() {
            Some(m) => m,
            None => match fs::symlink_metadata(&p) {
                Ok(m) => m,
                Err(_) => continue,
            },
        };
        if meta.is_dir() {
            total_dirs += 1;
            dir_stats.entry(p.clone()).or_insert(DirAccum {
                disk_bytes: 0,
                logical_bytes: 0,
                file_count: 0,
                cloud_count: 0,
            });
            if entry.depth > 0 {
                if let Some(parent) = p.parent() {
                    direct_children_dirs.entry(parent.to_path_buf()).or_default().push(p);
                }
            }
            continue;
        }

        total_files += 1;
        let logical = meta.len();
        let cloud = is_cloud_placeholder_meta(&meta);
        let disk = if cloud { 0 } else { logical };

        total_logical_bytes = total_logical_bytes.saturating_add(logical);
        total_disk_bytes = total_disk_bytes.saturating_add(disk);
        if cloud {
            cloud_file_count += 1;
            cloud_logical_bytes = cloud_logical_bytes.saturating_add(logical);
        } else {
            let ext = p
                .extension()
                .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
                .unwrap_or_else(|| "(uzantısız)".to_string());
            let ent = ext_totals.entry(ext.clone()).or_insert((0, 0));
            ent.0 = ent.0.saturating_add(disk);
            ent.1 += 1;

            if top_files.len() < MAX_TOP_FILES || disk > top_files.last().map(|x| x.size).unwrap_or(0) {
                top_files.push(LargeFileItem {
                    name: entry.file_name.to_string_lossy().to_string(),
                    path: p.to_string_lossy().to_string(),
                    parent: p.parent().map(|pp| pp.to_string_lossy().to_string()).unwrap_or_default(),
                    ext,
                    size: disk,
                    modified_ms: modified_ms(&meta),
                    protected: crate::fs_utils::is_protected_system_path(&p),
                });
                top_files.sort_by(|a, b| b.size.cmp(&a.size));
                if top_files.len() > MAX_TOP_FILES {
                    top_files.truncate(MAX_TOP_FILES);
                }
            }
        }

        if let Some(parent) = p.parent() {
            let list = direct_children_files.entry(parent.to_path_buf()).or_default();
            if list.len() < 80 || disk > 1024 * 1024 {
                list.push((
                    entry.file_name.to_string_lossy().to_string(),
                    p.clone(),
                    disk,
                    logical,
                    if cloud { 1 } else { 0 },
                ));
            }
        }

        // Propagate size up to abs_root
        let mut cur_opt = p.parent();
        while let Some(cur) = cur_opt {
            let acc = dir_stats.entry(cur.to_path_buf()).or_insert(DirAccum {
                disk_bytes: 0,
                logical_bytes: 0,
                file_count: 0,
                cloud_count: 0,
            });
            acc.disk_bytes = acc.disk_bytes.saturating_add(disk);
            acc.logical_bytes = acc.logical_bytes.saturating_add(logical);
            acc.file_count += 1;
            if cloud {
                acc.cloud_count += 1;
            }
            if cur == abs_root {
                break;
            }
            cur_opt = cur.parent();
        }

        if total_files % 500 == 0 && last_emit.elapsed() >= Duration::from_millis(120) {
            on_progress(total_files, &entry.file_name.to_string_lossy());
            last_emit = Instant::now();
        }
    }

    let root_node = build_pruned_tree(
        &abs_root,
        0,
        max_tree_depth.clamp(1, 6),
        &dir_stats,
        &direct_children_dirs,
        &direct_children_files,
    );

    let mut by_extension: Vec<ExtBreakdownItem> = ext_totals
        .into_iter()
        .map(|(ext, (bytes, count))| ExtBreakdownItem {
            category: ext_category(&ext).to_string(),
            ext,
            total_bytes: bytes,
            file_count: count,
        })
        .collect();
    by_extension.sort_by(|a, b| b.total_bytes.cmp(&a.total_bytes));
    by_extension.truncate(30);

    let mut heavy_dev_folders: Vec<HeavyFolderHint> = dir_stats
        .iter()
        .filter_map(|(dir_p, st)| {
            if st.disk_bytes < 5 * 1024 * 1024 || dir_p == &abs_root {
                return None;
            }
            let name = dir_p.file_name()?.to_string_lossy().to_string();
            let kind = classify_heavy_folder(&name.to_lowercase())?;
            Some(HeavyFolderHint {
                name,
                path: dir_p.to_string_lossy().to_string(),
                kind: kind.to_string(),
                disk_bytes: st.disk_bytes,
                file_count: st.file_count,
            })
        })
        .collect();
    heavy_dev_folders.sort_by(|a, b| b.disk_bytes.cmp(&a.disk_bytes));
    heavy_dev_folders.truncate(40);

    Ok(DiskXRayResult {
        root: root_node,
        total_disk_bytes,
        total_logical_bytes,
        total_files,
        total_dirs,
        cloud_file_count,
        cloud_logical_bytes,
        top_files,
        by_extension,
        heavy_dev_folders,
        elapsed_ms: t0.elapsed().as_millis() as u64,
        cancelled,
    })
}

#[tauri::command]
pub async fn scan_disk_usage(
    app: AppHandle,
    cancel_state: State<'_, CancelState>,
    root_path: String,
    max_tree_depth: Option<usize>,
) -> Result<DiskXRayResult, String> {
    let flag = cancel_state.reset();
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        run_disk_xray(root_path, max_tree_depth.unwrap_or(4), flag, move |scanned, detail| {
            let _ = app_handle.emit(
                "task:progress",
                XRayProgress {
                    task: "disk_xray".to_string(),
                    scanned,
                    matched: 0,
                    detail: detail.to_string(),
                },
            );
        })
    })
    .await
    .map_err(|e| e.to_string())?
}
