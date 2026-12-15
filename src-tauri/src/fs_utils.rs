use crate::CancelState;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use sysinfo::{Disks, System};
use tauri::State;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveInfo {
    pub mount_point: String,
    pub name: String,
    pub file_system: String,
    pub kind: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub used_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickAccessItem {
    pub id: String,
    pub label: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemInfo {
    pub os_name: String,
    pub os_version: String,
    pub host_name: String,
    pub cpu_brand: String,
    pub cpu_cores: usize,
    pub total_memory_bytes: u64,
    pub used_memory_bytes: u64,
    pub app_version: String,
    pub arch: String,
    pub toolchain_target: String,
}

#[cfg(windows)]
pub fn is_cloud_placeholder_meta(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    let attrs = meta.file_attributes();
    const FILE_ATTRIBUTE_OFFLINE: u32 = 0x0000_1000;
    const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x0004_0000;
    const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
    (attrs & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)) != 0
}

#[cfg(not(windows))]
pub fn is_cloud_placeholder_meta(_meta: &fs::Metadata) -> bool {
    false
}

pub fn is_cloud_placeholder(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(meta) => is_cloud_placeholder_meta(&meta),
        Err(_) => false,
    }
}

#[cfg(windows)]
pub fn is_hidden_entry(name: &str, meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x0000_0002;
    const FILE_ATTRIBUTE_SYSTEM: u32 = 0x0000_0004;
    name.starts_with('.') || (meta.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM)) != 0
}

#[cfg(not(windows))]
pub fn is_hidden_entry(name: &str, _meta: &fs::Metadata) -> bool {
    name.starts_with('.')
}

pub fn normalize_for_compare(p: &Path) -> String {
    #[cfg(windows)]
    {
        let s = p.to_string_lossy().replace('/', "\\");
        let trimmed = s.trim_end_matches('\\');
        if trimmed.len() == 2 && trimmed.ends_with(':') {
            format!("{}\\", trimmed).to_lowercase()
        } else if trimmed.is_empty() {
            "\\".to_string()
        } else {
            trimmed.to_lowercase()
        }
    }
    #[cfg(not(windows))]
    {
        let s = p.to_string_lossy().replace('\\', "/");
        let trimmed = s.trim_end_matches('/');
        if trimmed.is_empty() {
            "/".to_string()
        } else {
            trimmed.to_lowercase()
        }
    }
}

pub fn is_protected_system_path(path: &Path) -> bool {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map(|c| c.join(path)).unwrap_or_else(|_| path.to_path_buf())
    };
    if abs.parent().is_none() {
        return true;
    }

    let norm = normalize_for_compare(&abs);
    if norm.len() <= 3 && norm.ends_with(":\\") {
        return true;
    }

    #[cfg(windows)]
    {
        let without_drive = if norm.len() >= 3 && &norm[1..3] == ":\\" {
            &norm[2..]
        } else {
            norm.as_str()
        };
        let protected_prefixes = [
            "\\windows",
            "\\program files",
            "\\program files (x86)",
            "\\programdata",
            "\\$recycle.bin",
            "\\system volume information",
            "\\recovery",
        ];
        if without_drive == "\\users" {
            return true;
        }
        for pref in protected_prefixes {
            if without_drive == pref || without_drive.starts_with(&format!("{}\\", pref)) {
                return true;
            }
        }
        let protected_root_files = [
            "\\hiberfil.sys",
            "\\pagefile.sys",
            "\\swapfile.sys",
            "\\bootmgr",
            "\\bootnxt",
            "\\dumpstack.log.tmp",
            "\\ntldr",
            "\\bootsect.bak",
            "\\config.sys",
            "\\io.sys",
            "\\msdos.sys",
        ];
        if protected_root_files.contains(&without_drive)
            || (without_drive.matches('\\').count() == 1 && without_drive.ends_with(".sys"))
        {
            return true;
        }
    }

    #[cfg(not(windows))]
    {
        if matches!(
            norm.as_str(),
            "/" | "/var" | "/private" | "/private/var" | "/tmp" | "/users" | "/home"
        ) {
            return true;
        }
        let protected_prefixes = [
            "/bin",
            "/sbin",
            "/usr",
            "/etc",
            "/private/etc",
            "/lib",
            "/lib64",
            "/boot",
            "/dev",
            "/proc",
            "/sys",
            "/system",
            "/library",
            "/var/db",
            "/var/root",
            "/var/log",
            "/private/var/db",
            "/private/var/root",
        ];
        for pref in protected_prefixes {
            if norm == pref || norm.starts_with(&format!("{}/", pref)) {
                return true;
            }
        }
    }

    let critical_user_roots = [
        dirs::home_dir(),
        dirs::desktop_dir(),
        dirs::document_dir(),
        dirs::download_dir(),
    ];
    for root_opt in critical_user_roots.into_iter().flatten() {
        if normalize_for_compare(&root_opt) == norm {
            return true;
        }
    }

    false
}

pub fn modified_ms(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn classify_kind(ext: &str, is_dir: bool) -> &'static str {
    if is_dir {
        return "dir";
    }
    match ext.trim_start_matches('.').to_lowercase().as_str() {
        "pdf" => "pdf",
        "doc" | "docx" | "rtf" | "odt" => "word",
        "xls" | "xlsx" | "xlsm" | "xlsb" | "ods" | "csv" => "excel",
        "ppt" | "pptx" | "odp" => "ppt",
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg" | "ico" | "tif" | "tiff" => "image",
        "txt" | "md" | "json" | "xml" | "html" | "htm" | "log" | "eml" | "msg" | "yml" | "yaml"
        | "toml" | "ini" | "py" | "ts" | "tsx" | "js" | "jsx" | "rs" | "css" | "sql" | "sh" | "ps1" => {
            "text"
        }
        "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "bz2" | "tbz2" | "xz" | "txz" | "zst"
        | "tzst" | "iso" | "cab" | "001" => "archive",
        "mp4" | "mkv" | "mov" | "avi" | "webm" => "video",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => "audio",
        "exe" | "msi" | "dll" | "bat" | "cmd" => "exec",
        _ => "other",
    }
}

pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();

    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ac), Some(bc)) => {
                if ac.is_ascii_digit() && bc.is_ascii_digit() {
                    let mut an = String::new();
                    while let Some(c) = ai.peek().copied() {
                        if c.is_ascii_digit() {
                            an.push(c);
                            ai.next();
                        } else {
                            break;
                        }
                    }
                    let mut bn = String::new();
                    while let Some(c) = bi.peek().copied() {
                        if c.is_ascii_digit() {
                            bn.push(c);
                            bi.next();
                        } else {
                            break;
                        }
                    }
                    let av: u128 = an.parse().unwrap_or(0);
                    let bv: u128 = bn.parse().unwrap_or(0);
                    match av.cmp(&bv) {
                        Ordering::Equal => match an.len().cmp(&bn.len()) {
                            Ordering::Equal => continue,
                            other => return other,
                        },
                        other => return other,
                    }
                } else {
                    ai.next();
                    bi.next();
                    let al = ac.to_lowercase().next().unwrap_or(ac);
                    let bl = bc.to_lowercase().next().unwrap_or(bc);
                    match al.cmp(&bl) {
                        Ordering::Equal => continue,
                        other => return other,
                    }
                }
            }
        }
    }
}

pub fn is_ignored_system_dir(name: &str) -> bool {
    let low = name.to_lowercase();
    matches!(low.as_str(), "$recycle.bin" | "system volume information" | "recovery")
}

#[tauri::command]
pub fn get_drives() -> Vec<DriveInfo> {
    let disks = Disks::new_with_refreshed_list();
    disks
        .list()
        .iter()
        .map(|d| {
            let total = d.total_space();
            let avail = d.available_space();
            DriveInfo {
                mount_point: d.mount_point().to_string_lossy().to_string(),
                name: d.name().to_string_lossy().to_string(),
                file_system: d.file_system().to_string_lossy().to_string(),
                kind: format!("{:?}", d.kind()),
                total_bytes: total,
                available_bytes: avail,
                used_bytes: total.saturating_sub(avail),
            }
        })
        .collect()
}

#[tauri::command]
pub fn get_quick_access() -> Vec<QuickAccessItem> {
    let mut items = Vec::new();
    let mut push_if_exists = |id: &str, label: &str, p: Option<PathBuf>| {
        if let Some(dir) = p {
            if dir.is_dir() {
                items.push(QuickAccessItem {
                    id: id.to_string(),
                    label: label.to_string(),
                    path: dir.to_string_lossy().to_string(),
                });
            }
        }
    };

    push_if_exists("home", "Home", dirs::home_dir());
    push_if_exists("desktop", "Desktop", dirs::desktop_dir());
    push_if_exists("documents", "Documents", dirs::document_dir());
    push_if_exists("downloads", "Downloads", dirs::download_dir());

    for var in ["OneDriveCommercial", "OneDrive", "OneDriveConsumer"] {
        if let Ok(val) = std::env::var(var) {
            let p = PathBuf::from(&val);
            if p.is_dir()
                && !items.iter().any(|x| {
                    normalize_for_compare(Path::new(&x.path)) == normalize_for_compare(&p)
                })
            {
                let label = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "OneDrive".to_string());
                items.push(QuickAccessItem {
                    id: format!("onedrive_{}", var.to_lowercase()),
                    label,
                    path: p.to_string_lossy().to_string(),
                });
            }
        }
    }

    items
}

#[tauri::command]
pub fn get_system_info() -> SystemInfo {
    let mut sys = System::new_all();
    sys.refresh_memory();
    sys.refresh_cpu_all();
    let cpu_brand = sys
        .cpus()
        .first()
        .map(|c| c.brand().trim().to_string())
        .unwrap_or_default();

    SystemInfo {
        os_name: System::name().unwrap_or_else(|| std::env::consts::OS.to_string()),
        os_version: System::long_os_version().unwrap_or_default(),
        host_name: System::host_name().unwrap_or_default(),
        cpu_brand,
        cpu_cores: sys.cpus().len(),
        total_memory_bytes: sys.total_memory(),
        used_memory_bytes: sys.used_memory(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        arch: std::env::consts::ARCH.to_string(),
        toolchain_target: if cfg!(target_env = "gnu") {
            "windows-gnu".to_string()
        } else {
            std::env::consts::OS.to_string()
        },
    }
}

#[tauri::command]
pub fn cancel_active_task(cancel_state: State<'_, CancelState>) {
    cancel_state.cancel();
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupTarget {
    pub kind: String, // "dir" | "archive"
    pub path: String,
}

fn canonical_clean_path(p: &Path) -> String {
    p.canonicalize()
        .map(|cp| {
            let s = cp.to_string_lossy().to_string();
            s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
        })
        .unwrap_or_else(|_| p.to_string_lossy().to_string())
}

#[tauri::command]
pub fn get_startup_target() -> Option<StartupTarget> {
    let arg = std::env::args().nth(1)?;
    let trimmed = arg.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let p = PathBuf::from(trimmed);
    if !p.exists() {
        return None;
    }
    if p.is_file() && crate::archive_ops::is_supported_archive_path(&p) {
        return Some(StartupTarget {
            kind: "archive".to_string(),
            path: canonical_clean_path(&p),
        });
    }
    let target = if p.is_dir() {
        p
    } else {
        p.parent()?.to_path_buf()
    };
    Some(StartupTarget {
        kind: "dir".to_string(),
        path: canonical_clean_path(&target),
    })
}

#[tauri::command]
pub fn get_startup_path() -> Option<String> {
    get_startup_target().and_then(|t| if t.kind == "dir" { Some(t.path) } else { None })
}
