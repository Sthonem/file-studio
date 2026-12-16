use std::ffi::{c_int, c_ulong, c_void};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone)]
pub struct PdfWalkSummary {
    pub total_pages: usize,
    pub pages_visited: usize,
    pub pages_beyond_limit: usize,
    pub backend: &'static str,
}

#[repr(C)]
struct FpdfFileAccess {
    m_file_len: c_ulong,
    m_get_block: extern "system" fn(*mut c_void, c_ulong, *mut u8, c_ulong) -> c_int,
    m_param: *mut c_void,
}

type FnInitLibrary = unsafe extern "system" fn();
type FnLoadCustomDoc = unsafe extern "system" fn(*const FpdfFileAccess, *const u8) -> *mut c_void;
type FnCloseDoc = unsafe extern "system" fn(*mut c_void);
type FnGetPageCount = unsafe extern "system" fn(*mut c_void) -> c_int;
type FnLoadPage = unsafe extern "system" fn(*mut c_void, c_int) -> *mut c_void;
type FnClosePage = unsafe extern "system" fn(*mut c_void);
type FnTextLoadPage = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
type FnTextClosePage = unsafe extern "system" fn(*mut c_void);
type FnTextCountChars = unsafe extern "system" fn(*mut c_void) -> c_int;
type FnTextGetText = unsafe extern "system" fn(*mut c_void, c_int, c_int, *mut u16) -> c_int;
type FnGetLastError = unsafe extern "system" fn() -> c_ulong;

struct PdfiumApi {
    load_custom_doc: FnLoadCustomDoc,
    close_doc: FnCloseDoc,
    get_page_count: FnGetPageCount,
    load_page: FnLoadPage,
    close_page: FnClosePage,
    text_load_page: FnTextLoadPage,
    text_close_page: FnTextClosePage,
    text_count_chars: FnTextCountChars,
    text_get_text: FnTextGetText,
    get_last_error: Option<FnGetLastError>,
}

// Function pointers loaded once from an immutable process-lifetime shared library handle.
unsafe impl Send for PdfiumApi {}
unsafe impl Sync for PdfiumApi {}

static PDFIUM_API: OnceLock<Option<PdfiumApi>> = OnceLock::new();
static PDFIUM_LOCK: Mutex<()> = Mutex::new(());

extern "system" fn file_access_get_block(
    param: *mut c_void,
    position: c_ulong,
    p_buf: *mut u8,
    size: c_ulong,
) -> c_int {
    if param.is_null() || p_buf.is_null() {
        return 0;
    }
    if size == 0 {
        return 1;
    }
    let file = unsafe { &mut *(param as *mut File) };
    if file.seek(SeekFrom::Start(position as u64)).is_err() {
        return 0;
    }
    let slice = unsafe { std::slice::from_raw_parts_mut(p_buf, size as usize) };
    if file.read_exact(slice).is_err() {
        return 0;
    }
    1
}

fn candidate_pdfium_paths() -> Vec<PathBuf> {
    #[cfg(windows)]
    let lib_name = "pdfium.dll";
    #[cfg(target_os = "macos")]
    let lib_name = "libpdfium.dylib";
    #[cfg(all(unix, not(target_os = "macos")))]
    let lib_name = "libpdfium.so";

    // In release binaries, NEVER consult cwd, env vars, parent traversal, or third-party folders.
    #[cfg(all(not(debug_assertions), not(test)))]
    {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                return vec![dir.join(lib_name)];
            }
        }
        return Vec::new();
    }

    #[cfg(any(debug_assertions, test))]
    {
        let mut out = Vec::new();
        if let Ok(env_p) = std::env::var("FILE_STUDIO_PDFIUM_PATH") {
            let t = env_p.trim();
            if !t.is_empty() {
                out.push(PathBuf::from(t));
            }
        }

        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                out.push(dir.join(lib_name));
                out.push(dir.join("resources").join(lib_name));
                // Dev / cargo test fallback walking up target/{debug,release}
                let mut cur: Option<&Path> = Some(dir);
                for _ in 0..5 {
                    if let Some(p) = cur {
                        out.push(p.join("resources").join(lib_name));
                        out.push(
                            p.join("DocumentStudio-Commercial")
                                .join(".venv")
                                .join("Lib")
                                .join("site-packages")
                                .join("pypdfium2_raw")
                                .join(lib_name),
                        );
                        out.push(
                            p.join("DocumentStudio-Commercial")
                                .join("resources")
                                .join("engine")
                                .join("pdf-engine")
                                .join("_internal")
                                .join("pypdfium2_raw")
                                .join(lib_name),
                        );
                        cur = p.parent();
                    }
                }
            }
        }

        if let Ok(cwd) = std::env::current_dir() {
            out.push(cwd.join("resources").join(lib_name));
            out.push(cwd.join("src-tauri").join("resources").join(lib_name));
            if let Some(parent) = cwd.parent() {
                out.push(
                    parent
                        .join("DocumentStudio-Commercial")
                        .join(".venv")
                        .join("Lib")
                        .join("site-packages")
                        .join("pypdfium2_raw")
                        .join(lib_name),
                );
            }
        }

        let ds = crate::explorer::detect_document_studio(None);
        if ds.installed && !ds.exe_path.is_empty() {
            if let Some(ds_dir) = Path::new(&ds.exe_path).parent() {
                out.push(
                    ds_dir
                        .join("resources")
                        .join("engine")
                        .join("pdf-engine")
                        .join("_internal")
                        .join("pypdfium2_raw")
                        .join(lib_name),
                );
            }
        }

        out
    }
}

pub fn sha256_file_hex(path: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};

    let mut f = File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(out, "{:02x}", b);
    }
    Some(out)
}

fn verify_pdfium_hash(path: &Path) -> bool {
    let Some(actual) = sha256_file_hex(path) else {
        return false;
    };
    #[cfg(all(not(debug_assertions), not(test)))]
    {
        if let Some(expected) = option_env!("FS_PDFIUM_SHA256") {
            let exp = expected.trim().to_ascii_lowercase();
            if !exp.is_empty() {
                return actual.eq_ignore_ascii_case(&exp);
            }
        }
    }
    let _ = actual;
    true
}

#[cfg(windows)]
fn try_load_pdfium_from_path(path: &Path) -> Option<PdfiumApi> {
    use std::os::windows::ffi::OsStrExt;

    if !path.is_absolute() || !path.is_file() || !verify_pdfium_hash(path) {
        return None;
    }

    const LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR: u32 = 0x0000_0100;
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(lp_lib_file_name: *const u16, h_file: *mut c_void, dw_flags: u32) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *const c_void;
    }

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let hmod = LoadLibraryExW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        );
        if hmod.is_null() {
            return None;
        }
        macro_rules! sym {
            ($name:expr, $ty:ty) => {{
                let ptr = GetProcAddress(hmod, concat!($name, "\0").as_ptr());
                if ptr.is_null() {
                    return None;
                }
                std::mem::transmute::<*const c_void, $ty>(ptr)
            }};
        }
        let init = sym!("FPDF_InitLibrary", FnInitLibrary);
        let load_custom_doc = sym!("FPDF_LoadCustomDocument", FnLoadCustomDoc);
        let close_doc = sym!("FPDF_CloseDocument", FnCloseDoc);
        let get_page_count = sym!("FPDF_GetPageCount", FnGetPageCount);
        let load_page = sym!("FPDF_LoadPage", FnLoadPage);
        let close_page = sym!("FPDF_ClosePage", FnClosePage);
        let text_load_page = sym!("FPDFText_LoadPage", FnTextLoadPage);
        let text_close_page = sym!("FPDFText_ClosePage", FnTextClosePage);
        let text_count_chars = sym!("FPDFText_CountChars", FnTextCountChars);
        let text_get_text = sym!("FPDFText_GetText", FnTextGetText);
        let last_err_ptr = GetProcAddress(hmod, b"FPDF_GetLastError\0".as_ptr());
        let get_last_error = if last_err_ptr.is_null() {
            None
        } else {
            Some(std::mem::transmute::<*const c_void, FnGetLastError>(
                last_err_ptr,
            ))
        };

        init();
        Some(PdfiumApi {
            load_custom_doc,
            close_doc,
            get_page_count,
            load_page,
            close_page,
            text_load_page,
            text_close_page,
            text_count_chars,
            text_get_text,
            get_last_error,
        })
    }
}

#[cfg(not(windows))]
fn try_load_pdfium_from_path(path: &Path) -> Option<PdfiumApi> {
    use std::ffi::CString;

    if !path.is_absolute() || !path.is_file() || !verify_pdfium_hash(path) {
        return None;
    }

    extern "C" {
        fn dlopen(filename: *const i8, flag: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const i8) -> *mut c_void;
    }

    const RTLD_NOW: c_int = 2;
    let cpath = CString::new(path.to_string_lossy().as_bytes()).ok()?;
    unsafe {
        let hmod = dlopen(cpath.as_ptr(), RTLD_NOW);
        if hmod.is_null() {
            return None;
        }
        macro_rules! sym {
            ($name:expr, $ty:ty) => {{
                let cname = CString::new($name).ok()?;
                let ptr = dlsym(hmod, cname.as_ptr());
                if ptr.is_null() {
                    return None;
                }
                std::mem::transmute::<*mut c_void, $ty>(ptr)
            }};
        }
        let init = sym!("FPDF_InitLibrary", FnInitLibrary);
        let load_custom_doc = sym!("FPDF_LoadCustomDocument", FnLoadCustomDoc);
        let close_doc = sym!("FPDF_CloseDocument", FnCloseDoc);
        let get_page_count = sym!("FPDF_GetPageCount", FnGetPageCount);
        let load_page = sym!("FPDF_LoadPage", FnLoadPage);
        let close_page = sym!("FPDF_ClosePage", FnClosePage);
        let text_load_page = sym!("FPDFText_LoadPage", FnTextLoadPage);
        let text_close_page = sym!("FPDFText_ClosePage", FnTextClosePage);
        let text_count_chars = sym!("FPDFText_CountChars", FnTextCountChars);
        let text_get_text = sym!("FPDFText_GetText", FnTextGetText);
        let last_err_ptr = CString::new("FPDF_GetLastError")
            .ok()
            .map(|cn| dlsym(hmod, cn.as_ptr()))
            .unwrap_or(std::ptr::null_mut());
        let get_last_error = if last_err_ptr.is_null() {
            None
        } else {
            Some(std::mem::transmute::<*mut c_void, FnGetLastError>(
                last_err_ptr,
            ))
        };

        init();
        Some(PdfiumApi {
            load_custom_doc,
            close_doc,
            get_page_count,
            load_page,
            close_page,
            text_load_page,
            text_close_page,
            text_count_chars,
            text_get_text,
            get_last_error,
        })
    }
}

fn get_pdfium_api() -> Option<&'static PdfiumApi> {
    PDFIUM_API
        .get_or_init(|| {
            for cand in candidate_pdfium_paths() {
                if cand.is_file() {
                    if let Some(api) = try_load_pdfium_from_path(&cand) {
                        return Some(api);
                    }
                }
            }
            None
        })
        .as_ref()
}

pub fn pdf_backend_name() -> &'static str {
    if get_pdfium_api().is_some() {
        "pdfium"
    } else {
        "lopdf"
    }
}

fn normalize_pdfium_text(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

/// Extract PDF pages cleanly using PDFium (streaming custom I/O, embedded fonts supported) or lopdf fallback.
/// Callback returns `true` to continue or `false` to stop early cleanly.
pub fn extract_pdf_pages<F>(
    path: &Path,
    page_indices_1based: Option<&[usize]>,
    max_pages: Option<usize>,
    mut on_page: F,
) -> Result<PdfWalkSummary, String>
where
    F: FnMut(u32, String) -> bool,
{
    if let Some(api) = get_pdfium_api() {
        let mut file = File::open(path).map_err(|e| format!("PDF açılamadı: {}", e))?;
        let file_len = file.metadata().map_err(|e| e.to_string())?.len();
        if file_len == 0 {
            return Err("Boş PDF dosyası.".to_string());
        }
        if file_len > c_ulong::MAX as u64 {
            return Err("PDF boyutu platform sınırını aşıyor.".to_string());
        }

        let _guard = PDFIUM_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let access = FpdfFileAccess {
            m_file_len: file_len as c_ulong,
            m_get_block: file_access_get_block,
            m_param: (&mut file as *mut File) as *mut c_void,
        };
        let doc = unsafe { (api.load_custom_doc)(&access, std::ptr::null()) };
        if doc.is_null() {
            let err_code = api
                .get_last_error
                .map(|f| unsafe { f() })
                .unwrap_or(0);
            return Err(format!("PDF açılamadı (bozuk veya şifreli, kod: {}).", err_code));
        }

        struct DocDrop<'a> {
            doc: *mut c_void,
            close_fn: FnCloseDoc,
            _m: std::marker::PhantomData<&'a ()>,
        }
        impl<'a> Drop for DocDrop<'a> {
            fn drop(&mut self) {
                unsafe { (self.close_fn)(self.doc) };
            }
        }
        let _doc_guard = DocDrop {
            doc,
            close_fn: api.close_doc,
            _m: std::marker::PhantomData,
        };

        let raw_count = unsafe { (api.get_page_count)(doc) };
        if raw_count < 0 {
            return Err("PDF sayfa sayısı okunamadı.".to_string());
        }
        let total_pages = raw_count as usize;
        let targets: Vec<usize> = match page_indices_1based {
            Some(list) => list
                .iter()
                .copied()
                .filter(|&p| p >= 1 && p <= total_pages)
                .collect(),
            None => (1..=total_pages).collect(),
        };
        let cap = max_pages.unwrap_or(targets.len());
        let beyond = targets.len().saturating_sub(cap);
        let mut visited = 0usize;

        for pno1 in targets.into_iter().take(cap) {
            visited += 1;
            let page = unsafe { (api.load_page)(doc, (pno1 - 1) as c_int) };
            let mut page_text = String::new();
            if !page.is_null() {
                let tp = unsafe { (api.text_load_page)(page) };
                if !tp.is_null() {
                    let nchars = unsafe { (api.text_count_chars)(tp) };
                    if nchars > 0 {
                        let mut buf = vec![0u16; nchars as usize + 2];
                        let written = unsafe { (api.text_get_text)(tp, 0, nchars, buf.as_mut_ptr()) };
                        if written > 0 {
                            let max_len = (written as usize).min(buf.len());
                            let end = buf[..max_len]
                                .iter()
                                .position(|&u| u == 0)
                                .unwrap_or(max_len);
                            page_text = normalize_pdfium_text(&String::from_utf16_lossy(&buf[..end]));
                        }
                    }
                    unsafe { (api.text_close_page)(tp) };
                }
                unsafe { (api.close_page)(page) };
            }
            if !on_page(pno1 as u32, page_text) {
                break;
            }
        }

        return Ok(PdfWalkSummary {
            total_pages,
            pages_visited: visited,
            pages_beyond_limit: beyond,
            backend: "pdfium",
        });
    }

    // Fallback to lopdf when PDFium shared library is unavailable
    let doc = lopdf::Document::load(path).map_err(|e| format!("PDF açılamadı: {}", e))?;
    let pages_map = doc.get_pages();
    let total_pages = pages_map.len();
    let targets: Vec<usize> = match page_indices_1based {
        Some(list) => list
            .iter()
            .copied()
            .filter(|&p| p >= 1 && p <= total_pages)
            .collect(),
        None => pages_map.keys().map(|&k| k as usize).collect(),
    };
    let cap = max_pages.unwrap_or(targets.len());
    let beyond = targets.len().saturating_sub(cap);
    let mut visited = 0usize;
    for pno1 in targets.into_iter().take(cap) {
        visited += 1;
        let txt = doc.extract_text(&[pno1 as u32]).unwrap_or_default();
        if !on_page(pno1 as u32, txt) {
            break;
        }
    }
    Ok(PdfWalkSummary {
        total_pages,
        pages_visited: visited,
        pages_beyond_limit: beyond,
        backend: "lopdf",
    })
}
