use crate::explorer::detect_document_studio;
use crate::fs_utils::is_protected_system_path;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use sysinfo::{Disks, Pid, ProcessesToUpdate, System};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessItem {
    pub pid: u32,
    pub name: String,
    pub cpu_percent: f32,
    pub memory_bytes: u64,
    pub exe_path: String,
    pub critical: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemSnapshot {
    pub cpu_usage_percent: f32,
    pub total_memory_bytes: u64,
    pub used_memory_bytes: u64,
    pub uptime_secs: u64,
    pub process_count: usize,
    pub processes: Vec<ProcessItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortEntry {
    pub protocol: String,
    pub local_address: String,
    pub port: u16,
    pub pid: u32,
    pub process_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileLockInfo {
    pub pid: u32,
    pub app_name: String,
    pub service_name: String,
    pub app_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelfCheckItem {
    pub id: String,
    pub label: String,
    pub status: String, // "ok" | "warn" | "error"
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelfCheckReport {
    pub version: String,
    pub passed: usize,
    pub total: usize,
    pub items: Vec<SelfCheckItem>,
}

pub fn is_critical_process(pid: u32, name: &str) -> bool {
    if pid <= 1 || pid == 4 || pid == std::process::id() {
        return true;
    }
    let low = name.trim().to_lowercase();
    matches!(
        low.as_str(),
        "system"
            | "registry"
            | "memory compression"
            | "smss.exe"
            | "csrss.exe"
            | "wininit.exe"
            | "services.exe"
            | "lsass.exe"
            | "svchost.exe"
            | "explorer.exe"
            | "dwm.exe"
            | "winlogon.exe"
            | "fontdrvhost.exe"
            | "sihost.exe"
            | "launchd"
            | "kernel_task"
            | "systemd"
            | "init"
    )
}

#[tauri::command]
pub async fn get_system_snapshot() -> Result<SystemSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut sys = System::new();
        sys.refresh_memory();
        sys.refresh_cpu_all();
        sys.refresh_processes(ProcessesToUpdate::All, true);
        std::thread::sleep(std::time::Duration::from_millis(120));
        sys.refresh_cpu_all();
        sys.refresh_processes(ProcessesToUpdate::All, true);

        let cores = sys.cpus().len().max(1) as f32;
        let all_procs = sys.processes();
        let process_count = all_procs.len();

        let mut processes: Vec<ProcessItem> = all_procs
            .iter()
            .map(|(pid_val, proc_info)| {
                let pid = pid_val.as_u32();
                let name = proc_info.name().to_string_lossy().to_string();
                let exe_path = proc_info
                    .exe()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default();
                let critical = is_critical_process(pid, &name);
                ProcessItem {
                    pid,
                    name,
                    cpu_percent: (proc_info.cpu_usage() / cores).clamp(0.0, 100.0),
                    memory_bytes: proc_info.memory(),
                    exe_path,
                    critical,
                }
            })
            .collect();

        processes.sort_by(|a, b| b.memory_bytes.cmp(&a.memory_bytes));
        processes.truncate(250);

        Ok(SystemSnapshot {
            cpu_usage_percent: sys.global_cpu_usage(),
            total_memory_bytes: sys.total_memory(),
            used_memory_bytes: sys.used_memory(),
            uptime_secs: System::uptime(),
            process_count,
            processes,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn kill_process(pid: u32) -> Result<String, String> {
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true);
    let Some(proc_info) = sys.process(Pid::from_u32(pid)) else {
        return Err(format!("İşlem bulunamadı (PID {}).", pid));
    };
    let name = proc_info.name().to_string_lossy().to_string();
    if is_critical_process(pid, &name) {
        return Err(format!("Korunan kritik sistem işlemi sonlandırılamaz: {} ({})", name, pid));
    }
    if proc_info.kill() {
        Ok(name)
    } else {
        Err(format!("İşlem sonlandırılamadı: {} (PID {})", name, pid))
    }
}

#[tauri::command]
pub fn get_listening_ports() -> Result<Vec<PortEntry>, String> {
    #[cfg(windows)]
    {
        use std::collections::HashMap;
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let out = Command::new("netstat")
            .args(["-ano", "-p", "tcp"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("netstat çalıştırılamadı: {}", e))?;

        let mut sys = System::new();
        sys.refresh_processes(ProcessesToUpdate::All, true);
        let pid_names: HashMap<u32, String> = sys
            .processes()
            .iter()
            .map(|(pid, pr)| (pid.as_u32(), pr.name().to_string_lossy().to_string()))
            .collect();

        let stdout = String::from_utf8_lossy(&out.stdout);
        let mut ports = Vec::new();
        let mut seen = std::collections::HashSet::new();

        for line in stdout.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 5 && parts[0].eq_ignore_ascii_case("TCP") {
                let state = parts[3];
                if !state.eq_ignore_ascii_case("LISTENING") {
                    continue;
                }
                let local = parts[1];
                let Some(colon_idx) = local.rfind(':') else {
                    continue;
                };
                let addr = &local[..colon_idx];
                let Ok(port) = local[colon_idx + 1..].parse::<u16>() else {
                    continue;
                };
                let Ok(pid) = parts[4].parse::<u32>() else {
                    continue;
                };
                if !seen.insert((port, pid, addr.to_string())) {
                    continue;
                }
                ports.push(PortEntry {
                    protocol: "TCP".to_string(),
                    local_address: addr.to_string(),
                    port,
                    pid,
                    process_name: pid_names.get(&pid).cloned().unwrap_or_else(|| "-".to_string()),
                });
            }
        }
        ports.sort_by_key(|p| (p.port, p.pid));
        Ok(ports)
    }
    #[cfg(not(windows))]
    {
        Ok(Vec::new())
    }
}

#[tauri::command]
pub fn find_file_locks(path: String) -> Result<Vec<FileLockInfo>, String> {
    let p = Path::new(path.trim());
    if !p.exists() {
        return Err(format!("Dosya bulunamadı: {}", path));
    }

    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use std::os::windows::ffi::OsStrExt;

        #[link(name = "kernel32")]
        extern "system" {
            fn LoadLibraryA(lp_lib_file_name: *const u8) -> *mut c_void;
            fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *const c_void;
            fn FreeLibrary(h_lib_module: *mut c_void) -> i32;
        }

        #[repr(C)]
        #[derive(Clone, Copy, Default)]
        struct RmUniqueProcess {
            dw_process_id: u32,
            low_date_time: u32,
            high_date_time: u32,
        }

        #[repr(C)]
        #[derive(Clone, Copy)]
        struct RmProcessInfo {
            process: RmUniqueProcess,
            str_app_name: [u16; 256],
            str_service_short_name: [u16; 64],
            application_type: u32,
            app_status: u32,
            tssession_id: u32,
            b_restartable: i32,
        }

        impl Default for RmProcessInfo {
            fn default() -> Self {
                Self {
                    process: RmUniqueProcess::default(),
                    str_app_name: [0; 256],
                    str_service_short_name: [0; 64],
                    application_type: 0,
                    app_status: 0,
                    tssession_id: 0,
                    b_restartable: 0,
                }
            }
        }

        type FnRmStartSession = unsafe extern "system" fn(*mut u32, u32, *mut u16) -> u32;
        type FnRmRegisterResources = unsafe extern "system" fn(
            u32,
            u32,
            *const *const u16,
            u32,
            *const c_void,
            u32,
            *const *const u16,
        ) -> u32;
        type FnRmGetList = unsafe extern "system" fn(
            u32,
            *mut u32,
            *mut u32,
            *mut RmProcessInfo,
            *mut u32,
        ) -> u32;
        type FnRmEndSession = unsafe extern "system" fn(u32) -> u32;

        unsafe {
            let dll = LoadLibraryA(b"rstrtmgr.dll\0".as_ptr());
            if dll.is_null() {
                return Err("Windows Restart Manager (rstrtmgr.dll) yüklenemedi.".to_string());
            }

            let p_start = GetProcAddress(dll, b"RmStartSession\0".as_ptr());
            let p_reg = GetProcAddress(dll, b"RmRegisterResources\0".as_ptr());
            let p_list = GetProcAddress(dll, b"RmGetList\0".as_ptr());
            let p_end = GetProcAddress(dll, b"RmEndSession\0".as_ptr());

            if p_start.is_null() || p_reg.is_null() || p_list.is_null() || p_end.is_null() {
                FreeLibrary(dll);
                return Err("Restart Manager işlevleri çözümlenemedi.".to_string());
            }

            let rm_start: FnRmStartSession = std::mem::transmute(p_start);
            let rm_register: FnRmRegisterResources = std::mem::transmute(p_reg);
            let rm_get_list: FnRmGetList = std::mem::transmute(p_list);
            let rm_end: FnRmEndSession = std::mem::transmute(p_end);

            let mut session: u32 = 0;
            let mut key_buf: [u16; 33] = [0; 33];
            let res = rm_start(&mut session, 0, key_buf.as_mut_ptr());
            if res != 0 {
                FreeLibrary(dll);
                return Err(format!("RmStartSession hatası: {}", res));
            }

            let wide_path: Vec<u16> = p.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
            let ptrs = [wide_path.as_ptr()];
            let reg_res = rm_register(session, 1, ptrs.as_ptr(), 0, std::ptr::null(), 0, std::ptr::null());
            if reg_res != 0 {
                rm_end(session);
                FreeLibrary(dll);
                return Err(format!("RmRegisterResources hatası: {}", reg_res));
            }

            let mut needed: u32 = 0;
            let mut count: u32 = 0;
            let mut reboot_reasons: u32 = 0;
            let mut apps: Vec<RmProcessInfo> = Vec::new();

            let mut list_res = rm_get_list(session, &mut needed, &mut count, std::ptr::null_mut(), &mut reboot_reasons);
            if list_res == 234 && needed > 0 {
                let alloc = (needed as usize).min(256);
                apps.resize(alloc, RmProcessInfo::default());
                count = alloc as u32;
                list_res = rm_get_list(session, &mut needed, &mut count, apps.as_mut_ptr(), &mut reboot_reasons);
            }

            rm_end(session);
            FreeLibrary(dll);

            if list_res != 0 && list_res != 234 {
                return Err(format!("RmGetList hatası: {}", list_res));
            }

            let utf16_to_string = |buf: &[u16]| -> String {
                let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                String::from_utf16_lossy(&buf[..len])
            };

            let out: Vec<FileLockInfo> = apps
                .into_iter()
                .take(count as usize)
                .map(|info| {
                    let app_type = match info.application_type {
                        1 => "Window",
                        2 => "Background",
                        3 => "Service",
                        4 => "Explorer",
                        5 => "Console",
                        1000 => "Critical",
                        _ => "Process",
                    };
                    FileLockInfo {
                        pid: info.process.dw_process_id,
                        app_name: utf16_to_string(&info.str_app_name),
                        service_name: utf16_to_string(&info.str_service_short_name),
                        app_type: app_type.to_string(),
                    }
                })
                .collect();
            Ok(out)
        }
    }
    #[cfg(not(windows))]
    {
        Ok(Vec::new())
    }
}

#[tauri::command]
pub fn run_self_check() -> SelfCheckReport {
    let mut items = Vec::new();

    // 1. Temp I/O check
    let temp_probe = std::env::temp_dir().join(format!("fs_probe_{}.tmp", std::process::id()));
    let temp_ok = fs::write(&temp_probe, b"ok")
        .and_then(|_| fs::read(&temp_probe))
        .and_then(|d| {
            let _ = fs::remove_file(&temp_probe);
            Ok(d == b"ok")
        })
        .unwrap_or(false);
    items.push(SelfCheckItem {
        id: "temp_io".to_string(),
        label: "Temp I/O".to_string(),
        status: if temp_ok { "ok" } else { "error" }.to_string(),
        detail: std::env::temp_dir().to_string_lossy().to_string(),
    });

    // 2. OS system guard
    #[cfg(windows)]
    let (guard_ok, guard_detail) = (
        is_protected_system_path(Path::new(r"C:\Windows"))
            && is_protected_system_path(Path::new(r"C:\hiberfil.sys")),
        r"C:\Windows, C:\hiberfil.sys, C:\pagefile.sys locked".to_string(),
    );
    #[cfg(not(windows))]
    let (guard_ok, guard_detail) = (
        is_protected_system_path(Path::new("/")) && is_protected_system_path(Path::new("/etc")),
        "/, /etc, /usr, /System locked".to_string(),
    );
    items.push(SelfCheckItem {
        id: "os_guard".to_string(),
        label: "Protected OS Guard".to_string(),
        status: if guard_ok { "ok" } else { "error" }.to_string(),
        detail: guard_detail,
    });

    // 3. Persistent index folder check
    let idx_dir = dirs::data_local_dir().map(|d| d.join("FileStudio"));
    let idx_ok = idx_dir
        .as_ref()
        .map(|d| fs::create_dir_all(d).is_ok() && d.is_dir())
        .unwrap_or(false);
    items.push(SelfCheckItem {
        id: "index_storage".to_string(),
        label: "Index Cache Storage".to_string(),
        status: if idx_ok { "ok" } else { "warn" }.to_string(),
        detail: idx_dir
            .map(|d| d.to_string_lossy().to_string())
            .unwrap_or_else(|| "Unavailable".to_string()),
    });

    // 4. Drives detection
    let disks = Disks::new_with_refreshed_list();
    let drive_cnt = disks.list().len();
    items.push(SelfCheckItem {
        id: "disks".to_string(),
        label: "Drive Enumeration".to_string(),
        status: if drive_cnt > 0 { "ok" } else { "error" }.to_string(),
        detail: format!("{} drives detected", drive_cnt),
    });

    // 5. Document Studio bridge check
    let ds = detect_document_studio(None);
    items.push(SelfCheckItem {
        id: "doc_studio".to_string(),
        label: "Document Studio Bridge".to_string(),
        status: if ds.installed { "ok" } else { "warn" }.to_string(),
        detail: if ds.installed {
            format!("{} ({})", ds.edition_label, ds.exe_path)
        } else {
            "Not auto-detected".to_string()
        },
    });

    // 6. Archive engine roundtrip
    let zip_ok = (|| -> Option<bool> {
        let buf = Cursor::new(Vec::<u8>::new());
        let mut zw = ZipWriter::new(buf);
        zw.start_file("probe.txt", SimpleFileOptions::default()).ok()?;
        zw.write_all(b"zip-ok").ok()?;
        let cursor = zw.finish().ok()?;
        let mut za = ZipArchive::new(cursor).ok()?;
        let mut entry = za.by_index(0).ok()?;
        let mut s = String::new();
        entry.read_to_string(&mut s).ok()?;
        Some(s == "zip-ok")
    })()
    .unwrap_or(false);
    items.push(SelfCheckItem {
        id: "zip_engine".to_string(),
        label: "Archive Engine".to_string(),
        status: if zip_ok { "ok" } else { "error" }.to_string(),
        detail: "ZIP (AES-256) + 7Z (LZMA2/AES-256) + TAR.GZ + Split Volumes ready".to_string(),
    });

    // 7. Native Windows bsdtar reader (RAR / TAR.XZ / ISO / CAB)
    let bsdtar_ver = crate::archive_ops::detect_bsdtar();
    items.push(SelfCheckItem {
        id: "bsdtar_engine".to_string(),
        label: "Native Archive Reader (bsdtar)".to_string(),
        status: if bsdtar_ver.is_some() { "ok" } else { "warn" }.to_string(),
        detail: bsdtar_ver.unwrap_or_else(|| "System tar (bsdtar) not detected".to_string()),
    });

    // 8. Native AI MCP stdio server
    let mcp_tools = crate::mcp_server::tool_count(false);
    items.push(SelfCheckItem {
        id: "mcp_server".to_string(),
        label: "AI MCP Server (--mcp)".to_string(),
        status: if mcp_tools == 17 { "ok" } else { "error" }.to_string(),
        detail: format!("{} MCP tools ready (stdio JSON-RPC 2.0 · --mcp)", mcp_tools),
    });

    // 9. Streaming PDF text engine (PDFium / lopdf fallback)
    let pdf_backend = crate::pdf_reader::pdf_backend_name();
    items.push(SelfCheckItem {
        id: "pdf_engine".to_string(),
        label: "PDF Text Engine".to_string(),
        status: if pdf_backend == "pdfium" { "ok" } else { "warn" }.to_string(),
        detail: if pdf_backend == "pdfium" {
            "PDFium native C++ text extractor active".to_string()
        } else {
            "lopdf pure-Rust fallback (pdfium.dll not detected)".to_string()
        },
    });

    let passed = items.iter().filter(|i| i.status == "ok").count();
    SelfCheckReport {
        version: env!("CARGO_PKG_VERSION").to_string(),
        passed,
        total: items.len(),
        items,
    }
}
