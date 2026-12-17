pub mod archive_ops;
pub mod cleaner;
pub mod disk_xray;
pub mod doc_ops;
pub mod explorer;
pub mod fs_utils;
pub mod mcp_server;
pub mod pdf_reader;
pub mod preview;
pub mod search;
pub mod system_ops;
pub mod xlsx_stream;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub struct CancelState {
    current: Mutex<Arc<AtomicBool>>,
}

impl Default for CancelState {
    fn default() -> Self {
        Self {
            current: Mutex::new(Arc::new(AtomicBool::new(false))),
        }
    }
}

impl CancelState {
    pub fn reset(&self) -> Arc<AtomicBool> {
        let mut guard = self.current.lock().unwrap();
        guard.store(true, Ordering::Relaxed);
        let next = Arc::new(AtomicBool::new(false));
        *guard = Arc::clone(&next);
        next
    }

    pub fn cancel(&self) {
        let guard = self.current.lock().unwrap();
        guard.store(true, Ordering::Relaxed);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(CancelState::default())
        .manage(search::SearchIndexState::load_or_default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            fs_utils::get_drives,
            fs_utils::get_quick_access,
            fs_utils::get_system_info,
            fs_utils::get_startup_path,
            fs_utils::get_startup_target,
            archive_ops::inspect_archive_details,
            archive_ops::create_advanced_archive,
            archive_ops::extract_archive_advanced,
            archive_ops::extract_archive_entry_for_preview,
            archive_ops::test_archive_integrity,
            archive_ops::convert_archive_format,
            explorer::list_directory,
            explorer::create_folder,
            explorer::rename_item,
            explorer::copy_items,
            explorer::move_items,
            explorer::trash_items,
            explorer::permanent_delete_items,
            explorer::preview_batch_rename,
            explorer::apply_batch_rename,
            explorer::open_item,
            explorer::reveal_in_explorer,
            explorer::detect_document_studio,
            explorer::send_to_document_studio,
            explorer::create_zip_archive,
            explorer::extract_zip_archive,
            explorer::extract_archive,
            explorer::compare_folders,
            explorer::get_shell_context_menu_status,
            explorer::set_shell_context_menu,
            preview::inspect_file_preview,
            preview::compute_file_hash,
            search::search_files,
            search::build_search_index,
            search::get_search_index_status,
            search::clear_search_index,
            disk_xray::scan_disk_usage,
            cleaner::scan_cleaner_categories,
            cleaner::scan_empty_folders,
            cleaner::scan_zero_byte_files,
            cleaner::scan_duplicates,
            cleaner::execute_cleanup,
            cleaner::get_recycle_bin_info,
            cleaner::empty_recycle_bin,
            system_ops::get_system_snapshot,
            system_ops::kill_process,
            system_ops::get_listening_ports,
            system_ops::find_file_locks,
            system_ops::run_self_check,
            mcp_server::get_mcp_config_snippet,
            fs_utils::cancel_active_task,
        ])
        .run(tauri::generate_context!())
        .expect("error while running File Studio");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, File};
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};
    use zip::write::SimpleFileOptions;

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(prefix: &str) -> Self {
            let uniq = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let p = std::env::temp_dir().join(format!("{}_{}_{}", prefix, std::process::id(), uniq));
            fs::create_dir_all(&p).unwrap();
            Self { path: p }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn test_protected_system_paths_and_natural_sort() {
        #[cfg(windows)]
        {
            assert!(fs_utils::is_protected_system_path(Path::new(r"C:\")));
            assert!(fs_utils::is_protected_system_path(Path::new(r"C:\Windows\System32")));
            assert!(fs_utils::is_protected_system_path(Path::new(r"C:\Program Files")));
            assert!(fs_utils::is_protected_system_path(Path::new(r"C:\hiberfil.sys")));
            assert!(fs_utils::is_protected_system_path(Path::new(r"C:\pagefile.sys")));
            assert!(fs_utils::is_protected_system_path(Path::new(r"C:\swapfile.sys")));
            assert!(fs_utils::is_protected_system_path(Path::new(r"C:\DumpStack.log.tmp")));
        }
        #[cfg(not(windows))]
        {
            assert!(fs_utils::is_protected_system_path(Path::new("/")));
            assert!(fs_utils::is_protected_system_path(Path::new("/etc")));
            assert!(fs_utils::is_protected_system_path(Path::new("/usr/bin")));
            assert!(fs_utils::is_protected_system_path(Path::new("/System")));
        }
        if let Some(home) = dirs::home_dir() {
            assert!(fs_utils::is_protected_system_path(&home));
            assert!(!fs_utils::is_protected_system_path(&home.join("SafeTestTempFolder_12345")));
        }

        let mut names = vec!["inv10.pdf", "inv2.pdf", "inv1.pdf"];
        names.sort_by(|a, b| fs_utils::natural_cmp(a, b));
        assert_eq!(names, vec!["inv1.pdf", "inv2.pdf", "inv10.pdf"]);
    }

    #[test]
    fn test_zip_create_and_extract_roundtrip() {
        let tmp = TempDir::new("fs_zip");
        let src_dir = tmp.path.join("bundle");
        fs::create_dir_all(src_dir.join("nested")).unwrap();
        fs::write(src_dir.join("alpha.txt"), b"alpha-123").unwrap();
        fs::write(src_dir.join("nested").join("beta.txt"), b"beta-456").unwrap();

        let zip_out = explorer::create_zip_archive(
            vec![src_dir.to_string_lossy().to_string()],
            None,
        )
        .unwrap();
        assert!(Path::new(&zip_out).is_file());

        let extract_dir = tmp.path.join("unpacked");
        let res_dir = explorer::extract_zip_archive(
            zip_out,
            Some(extract_dir.to_string_lossy().to_string()),
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(Path::new(&res_dir).join("bundle").join("alpha.txt")).unwrap(),
            "alpha-123"
        );
        assert_eq!(
            fs::read_to_string(Path::new(&res_dir).join("bundle").join("nested").join("beta.txt")).unwrap(),
            "beta-456"
        );
    }

    #[test]
    fn test_explorer_listing_and_batch_rename_collision_detection() {
        let tmp = TempDir::new("fs_explorer");
        fs::create_dir_all(tmp.path.join("subdir")).unwrap();
        fs::write(tmp.path.join("doc_b.txt"), b"hello").unwrap();
        fs::write(tmp.path.join("doc_a.txt"), b"world").unwrap();

        let listing = explorer::list_directory(tmp.path.to_string_lossy().to_string(), false).unwrap();
        assert_eq!(listing.total_dirs, 1);
        assert_eq!(listing.total_files, 2);
        assert_eq!(listing.entries[0].name, "subdir");
        assert!(listing.entries[0].is_dir);

        let paths = vec![
            tmp.path.join("doc_a.txt").to_string_lossy().to_string(),
            tmp.path.join("doc_b.txt").to_string_lossy().to_string(),
        ];
        let ok_preview = explorer::preview_batch_rename(
            paths.clone(),
            explorer::BatchRenameRule {
                find: "doc_".to_string(),
                replace: "invoice_".to_string(),
                use_regex: false,
                case_sensitive: false,
                prefix: String::new(),
                suffix: String::new(),
                add_counter: true,
                counter_start: 1,
                counter_pad: 2,
                counter_position: "suffix".to_string(),
                case_mode: "keep".to_string(),
            },
        )
        .unwrap();
        assert_eq!(ok_preview[0].new_name, "invoice_a_01.txt");
        assert_eq!(ok_preview[1].new_name, "invoice_b_02.txt");
        assert!(ok_preview.iter().all(|x| x.conflict.is_none()));

        let collision_preview = explorer::preview_batch_rename(
            paths,
            explorer::BatchRenameRule {
                find: ".*".to_string(),
                replace: "same".to_string(),
                use_regex: true,
                case_sensitive: false,
                prefix: String::new(),
                suffix: String::new(),
                add_counter: false,
                counter_start: 1,
                counter_pad: 2,
                counter_position: "suffix".to_string(),
                case_mode: "keep".to_string(),
            },
        )
        .unwrap();
        assert!(collision_preview[1].conflict.is_some());
    }

    #[test]
    fn test_preview_docx_and_zip_and_search_content() {
        let tmp = TempDir::new("fs_search");
        let docx_path = tmp.path.join("sample.docx");
        {
            let f = File::create(&docx_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            zw.start_file("word/document.xml", SimpleFileOptions::default()).unwrap();
            zw.write_all(br#"<w:document><w:body><w:p><w:r><w:t>INVOICE-98765 Total USD 1250</w:t></w:r></w:p></w:body></w:document>"#).unwrap();
            zw.finish().unwrap();
        }
        let txt_path = tmp.path.join("notes.txt");
        fs::write(&txt_path, b"Shipping memo\nInvoice-98765 approved\nDone").unwrap();

        let docx_prev = preview::inspect_file_preview(docx_path.to_string_lossy().to_string(), false, None).unwrap();
        assert_eq!(docx_prev.preview_kind, "text");
        assert!(docx_prev.text.unwrap_or_default().contains("INVOICE-98765"));

        let res = search::run_search(
            search::SearchParams {
                roots: vec![tmp.path.to_string_lossy().to_string()],
                query: "98765".to_string(),
                mode: "content".to_string(),
                use_regex: false,
                case_sensitive: false,
                extensions: Vec::new(),
                min_size: None,
                max_size: None,
                modified_days: None,
                include_hidden: false,
                max_results: Some(50),
                ..Default::default()
            },
            Arc::new(AtomicBool::new(false)),
            |_, _, _| {},
        )
        .unwrap();
        assert_eq!(res.matched_count, 2);
        assert!(res.items.iter().all(|i| i.match_kind == "content"));
    }

    #[test]
    fn test_disk_xray_duplicates_and_empty_folders() {
        let tmp = TempDir::new("fs_xray");
        let nm = tmp.path.join("node_modules");
        let empty_dir = tmp.path.join("empty_outer").join("empty_inner");
        fs::create_dir_all(&nm).unwrap();
        fs::create_dir_all(&empty_dir).unwrap();

        let payload = vec![b'A'; 4096];
        fs::write(tmp.path.join("copy_1.bin"), &payload).unwrap();
        fs::write(tmp.path.join("copy_2.bin"), &payload).unwrap();
        fs::write(tmp.path.join("unique.txt"), b"unique_content").unwrap();

        let xray = disk_xray::run_disk_xray(
            tmp.path.to_string_lossy().to_string(),
            4,
            Arc::new(AtomicBool::new(false)),
            |_, _| {},
        )
        .unwrap();
        assert_eq!(xray.total_files, 3);
        assert_eq!(xray.total_disk_bytes, 4096 * 2 + 14);
        assert_eq!(xray.top_files[0].size, 4096);

        let dups = cleaner::find_duplicates_sync(
            vec![tmp.path.to_string_lossy().to_string()],
            1024,
            false,
            Arc::new(AtomicBool::new(false)),
            |_, _| {},
        )
        .unwrap();
        assert_eq!(dups.total_groups, 1);
        assert_eq!(dups.total_duplicate_files, 1);
        assert_eq!(dups.total_reclaimable_bytes, 4096);

        let empties = cleaner::find_empty_folders_sync(&tmp.path, &AtomicBool::new(false)).unwrap();
        assert_eq!(empties.len(), 3); // empty_inner, empty_outer, node_modules

        // Protected cleanup refusal
        #[cfg(windows)]
        let prot_target = r"C:\Windows".to_string();
        #[cfg(not(windows))]
        let prot_target = "/etc".to_string();
        let prot_res = cleaner::execute_cleanup(vec![prot_target], Some(true));
        assert_eq!(prot_res.deleted_count, 0);
        assert_eq!(prot_res.failed.len(), 1);
    }

    #[test]
    fn test_folder_diff_and_zero_byte_files() {
        let tmp = TempDir::new("fs_diff");
        let left = tmp.path.join("left");
        let right = tmp.path.join("right");
        fs::create_dir_all(&left).unwrap();
        fs::create_dir_all(&right).unwrap();

        fs::write(left.join("only_left.txt"), b"L").unwrap();
        fs::write(right.join("only_right.txt"), b"R").unwrap();
        fs::write(left.join("changed.txt"), b"old").unwrap();
        fs::write(right.join("changed.txt"), b"new_longer").unwrap();
        fs::write(left.join("empty_zero.tmp"), b"").unwrap();

        let diff = explorer::compare_folders_sync(&left, &right, true).unwrap();
        assert_eq!(diff.left_only_count, 2); // only_left.txt + empty_zero.tmp
        assert_eq!(diff.right_only_count, 1);
        assert_eq!(diff.modified_count, 1);

        let zeros = cleaner::find_zero_byte_files_sync(&left, &AtomicBool::new(false)).unwrap();
        assert_eq!(zeros.len(), 1);
        assert_eq!(zeros[0].name, "empty_zero.tmp");
    }

    #[test]
    fn test_tar_gz_extract_and_preview() {
        let tmp = TempDir::new("fs_targz");
        let tgz_path = tmp.path.join("sample.tar.gz");
        {
            let f = File::create(&tgz_path).unwrap();
            let enc = flate2::write::GzEncoder::new(f, flate2::Compression::default());
            let mut tar_b = tar::Builder::new(enc);
            let data = b"hello tar gz";
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar_b.append_data(&mut header, "docs/hello.txt", &data[..]).unwrap();
            let enc_back = tar_b.into_inner().unwrap();
            enc_back.finish().unwrap();
        }

        let prev = preview::inspect_file_preview(tgz_path.to_string_lossy().to_string(), false, None).unwrap();
        assert_eq!(prev.preview_kind, "archive");
        assert_eq!(prev.archive_entries.len(), 1);
        assert_eq!(prev.archive_entries[0].name, "docs/hello.txt");

        let out_dir = tmp.path.join("out");
        let res = explorer::extract_archive(
            tgz_path.to_string_lossy().to_string(),
            Some(out_dir.to_string_lossy().to_string()),
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(Path::new(&res).join("docs").join("hello.txt")).unwrap(),
            "hello tar gz"
        );
    }

    #[test]
    fn test_system_self_check_and_critical_pid_guard() {
        let report = system_ops::run_self_check();
        assert!(report.total >= 6);
        assert!(report.items.iter().any(|i| i.id == "os_guard" && i.status == "ok"));
        assert!(report.items.iter().any(|i| i.id == "zip_engine" && i.status == "ok"));

        assert!(system_ops::is_critical_process(4, "System"));
        assert!(system_ops::is_critical_process(std::process::id(), "file_studio"));
        assert!(system_ops::kill_process(4).is_err());
        assert!(system_ops::kill_process(std::process::id()).is_err());
    }

    #[test]
    fn test_archive_studio_aes_zip_and_integrity() {
        let tmp = TempDir::new("fs_arch_zip");
        let src_dir = tmp.path.join("docs");
        fs::create_dir_all(&src_dir).unwrap();
        fs::write(src_dir.join("secret.txt"), b"top-secret-aes256-payload").unwrap();
        fs::write(src_dir.join("public.txt"), b"public-readme-payload").unwrap();

        let dest_zip = tmp.path.join("encrypted_pack.zip");
        let created = archive_ops::create_advanced_archive_sync(archive_ops::ArchiveCreateParams {
            sources: vec![src_dir.to_string_lossy().to_string()],
            dest_path: dest_zip.to_string_lossy().to_string(),
            format: "zip".to_string(),
            level: 6,
            password: Some("Sifre!2026".to_string()),
            split_size_mb: None,
        })
        .unwrap();
        assert_eq!(created.output_paths.len(), 1);
        assert_eq!(created.file_count, 2);

        let info = archive_ops::inspect_archive_sync(&created.output_paths[0], None).unwrap();
        assert_eq!(info.format, "zip");
        assert!(info.encrypted);
        assert_eq!(info.total_files, 2);

        let bad_test =
            archive_ops::test_archive_integrity_sync(&created.output_paths[0], Some("wrong"))
                .unwrap();
        assert!(!bad_test.ok);
        assert!(!bad_test.failed_entries.is_empty());

        let good_test = archive_ops::test_archive_integrity_sync(
            &created.output_paths[0],
            Some("Sifre!2026"),
        )
        .unwrap();
        assert!(good_test.ok);
        assert_eq!(good_test.checked_files, 2);

        let out_dir = tmp.path.join("sel_out");
        let ext_res = archive_ops::extract_archive_sync(archive_ops::ArchiveExtractParams {
            archive_path: created.output_paths[0].clone(),
            dest_dir: Some(out_dir.to_string_lossy().to_string()),
            selected_entries: Some(vec!["docs/secret.txt".to_string()]),
            password: Some("Sifre!2026".to_string()),
        })
        .unwrap();
        assert_eq!(ext_res.extracted_files, 1);
        assert_eq!(
            fs::read_to_string(out_dir.join("docs").join("secret.txt")).unwrap(),
            "top-secret-aes256-payload"
        );
        assert!(!out_dir.join("docs").join("public.txt").exists());
    }

    #[test]
    fn test_archive_studio_7z_encrypted_roundtrip() {
        let tmp = TempDir::new("fs_arch_7z");
        let src_file = tmp.path.join("ledger.csv");
        fs::write(&src_file, b"id,amount\n1,5000\n2,9500\n").unwrap();

        let dest_7z = tmp.path.join("vault.7z");
        let created = archive_ops::create_advanced_archive_sync(archive_ops::ArchiveCreateParams {
            sources: vec![src_file.to_string_lossy().to_string()],
            dest_path: dest_7z.to_string_lossy().to_string(),
            format: "7z".to_string(),
            level: 6,
            password: Some("VaultKey#9".to_string()),
            split_size_mb: None,
        })
        .unwrap();
        assert_eq!(created.file_count, 1);

        let locked_info =
            archive_ops::inspect_archive_sync(&created.output_paths[0], None).unwrap();
        assert!(locked_info.encrypted);

        // Integrity check without password must fail to decrypt the AES-256 stream
        let no_pw_test = archive_ops::test_archive_integrity_sync(&created.output_paths[0], None);
        assert!(no_pw_test.is_err() || !no_pw_test.unwrap().ok);

        let right_pw_test = archive_ops::test_archive_integrity_sync(
            &created.output_paths[0],
            Some("VaultKey#9"),
        )
        .unwrap();
        assert!(right_pw_test.ok);
        assert_eq!(right_pw_test.checked_files, 1);

        let unlocked_info =
            archive_ops::inspect_archive_sync(&created.output_paths[0], Some("VaultKey#9"))
                .unwrap();
        assert!(!unlocked_info.needs_password);
        assert_eq!(unlocked_info.total_files, 1);
        assert_eq!(unlocked_info.entries[0].name, "ledger.csv");

        let out_dir = tmp.path.join("out_7z");
        archive_ops::extract_archive_sync(archive_ops::ArchiveExtractParams {
            archive_path: created.output_paths[0].clone(),
            dest_dir: Some(out_dir.to_string_lossy().to_string()),
            selected_entries: None,
            password: Some("VaultKey#9".to_string()),
        })
        .unwrap();
        assert_eq!(
            fs::read_to_string(out_dir.join("ledger.csv")).unwrap(),
            "id,amount\n1,5000\n2,9500\n"
        );
    }

    #[test]
    fn test_archive_studio_split_volumes_and_convert() {
        let tmp = TempDir::new("fs_arch_split");
        let big_file = tmp.path.join("random_blob.bin");
        // Incompressible pseudo-random payload (~28 KB) so 8 KB chunks guarantee 3+ split volumes
        let mut seed: u32 = 0x1234_5678;
        let mut data = Vec::with_capacity(28 * 1024);
        for _ in 0..(28 * 1024) {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            data.push((seed >> 24) as u8);
        }
        fs::write(&big_file, &data).unwrap();

        let split_base = tmp.path.join("multi.zip");
        let created = archive_ops::create_advanced_archive_with_chunk_bytes(
            archive_ops::ArchiveCreateParams {
                sources: vec![big_file.to_string_lossy().to_string()],
                dest_path: split_base.to_string_lossy().to_string(),
                format: "zip".to_string(),
                level: 3,
                password: None,
                split_size_mb: None,
            },
            Some(8192),
        )
        .unwrap();
        assert!(created.output_paths.len() >= 2);
        assert!(created.output_paths[0].ends_with(".001"));

        let info = archive_ops::inspect_archive_sync(&created.output_paths[0], None).unwrap();
        assert!(info.is_split);
        assert_eq!(info.split_part_count, created.output_paths.len());
        assert_eq!(info.total_files, 1);

        let out_dir = tmp.path.join("split_out");
        archive_ops::extract_archive_sync(archive_ops::ArchiveExtractParams {
            archive_path: created.output_paths[0].clone(),
            dest_dir: Some(out_dir.to_string_lossy().to_string()),
            selected_entries: None,
            password: None,
        })
        .unwrap();
        assert_eq!(fs::read(out_dir.join("random_blob.bin")).unwrap(), data);

        let converted = archive_ops::convert_archive_format_sync(
            &created.output_paths[0],
            "tar.gz",
            6,
            None,
            None,
        )
        .unwrap();
        assert_eq!(converted.output_paths.len(), 1);
        assert!(converted.output_paths[0].ends_with(".tar.gz"));
        let conv_info =
            archive_ops::inspect_archive_sync(&converted.output_paths[0], None).unwrap();
        assert_eq!(conv_info.format, "tar.gz");
        assert_eq!(conv_info.total_files, 1);
    }

    #[test]
    fn test_mcp_protocol_initialize_list_and_read_tools() {
        let tmp = TempDir::new("fs_mcp_read");
        fs::write(tmp.path.join("notes.txt"), b"Payment reference INV-778899 OK").unwrap();

        let cfg_full = mcp_server::McpConfig::from_roots(
            false,
            vec![tmp.path.to_string_lossy().to_string()],
        );
        let cfg_ro = mcp_server::McpConfig::from_roots(
            true,
            vec![tmp.path.to_string_lossy().to_string()],
        );

        let init = mcp_server::handle_mcp_request(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}"#,
            &cfg_ro,
        )
        .unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "file-studio");
        assert_eq!(init["result"]["protocolVersion"], "2024-11-05");

        assert!(mcp_server::handle_mcp_request(
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            &cfg_ro,
        )
        .is_none());

        let list_full = mcp_server::handle_mcp_request(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
            &cfg_full,
        )
        .unwrap();
        assert_eq!(list_full["result"]["tools"].as_array().unwrap().len(), 17);

        let list_ro = mcp_server::handle_mcp_request(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/list","params":{}}"#,
            &cfg_ro,
        )
        .unwrap();
        assert_eq!(list_ro["result"]["tools"].as_array().unwrap().len(), 14);

        let search_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "search_files",
                "arguments": {
                    "roots": [tmp.path.to_string_lossy()],
                    "query": "INV-778899",
                    "mode": "content"
                }
            }
        })
        .to_string();
        let search_resp = mcp_server::handle_mcp_request(&search_req, &cfg_ro).unwrap();
        assert_eq!(search_resp["result"]["isError"], false);
        let payload_txt = search_resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(payload_txt.contains("notes.txt"));

        let read_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "read_document_text",
                "arguments": {
                    "path": tmp.path.join("notes.txt").to_string_lossy()
                }
            }
        })
        .to_string();
        let read_resp = mcp_server::handle_mcp_request(&read_req, &cfg_ro).unwrap();
        assert_eq!(read_resp["result"]["isError"], false);
        assert!(read_resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("INV-778899"));
    }

    #[test]
    fn test_mcp_security_sandbox_readonly_and_no_overwrite() {
        let tmp = TempDir::new("fs_mcp_sec");
        let outside = TempDir::new("fs_mcp_out");
        fs::write(tmp.path.join("a.txt"), b"inside-data").unwrap();
        fs::write(outside.path.join("b.txt"), b"outside-secret").unwrap();

        let cfg_ro = mcp_server::McpConfig::from_roots(
            true,
            vec![tmp.path.to_string_lossy().to_string()],
        );
        let cfg_rw = mcp_server::McpConfig::from_roots(
            false,
            vec![tmp.path.to_string_lossy().to_string()],
        );

        // Outside root blocked
        let out_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "list_directory",
                "arguments": { "path": outside.path.to_string_lossy() }
            }
        })
        .to_string();
        let out_resp = mcp_server::handle_mcp_request(&out_req, &cfg_ro).unwrap();
        assert_eq!(out_resp["result"]["isError"], true);

        // Parent traversal blocked
        let trav_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": {
                "name": "read_document_text",
                "arguments": { "path": tmp.path.join("..").join("evil.txt").to_string_lossy() }
            }
        })
        .to_string();
        let trav_resp = mcp_server::handle_mcp_request(&trav_req, &cfg_ro).unwrap();
        assert_eq!(trav_resp["result"]["isError"], true);

        // Read-only blocks create_archive
        let dest_zip = tmp.path.join("pack.zip");
        let create_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 12,
            "method": "tools/call",
            "params": {
                "name": "create_archive",
                "arguments": {
                    "sources": [tmp.path.join("a.txt").to_string_lossy()],
                    "destPath": dest_zip.to_string_lossy(),
                    "format": "zip"
                }
            }
        })
        .to_string();
        let ro_create = mcp_server::handle_mcp_request(&create_req, &cfg_ro).unwrap();
        assert_eq!(ro_create["result"]["isError"], true);

        // RW mode creates fresh archive, then refuses overwrite on second call
        let rw_create1 = mcp_server::handle_mcp_request(&create_req, &cfg_rw).unwrap();
        assert_eq!(rw_create1["result"]["isError"], false);
        assert!(dest_zip.is_file());

        let rw_create2 = mcp_server::handle_mcp_request(&create_req, &cfg_rw).unwrap();
        assert_eq!(rw_create2["result"]["isError"], true);

        // extract_archive refuses non-empty target folder
        let non_empty = tmp.path.join("non_empty");
        fs::create_dir_all(&non_empty).unwrap();
        fs::write(non_empty.join("existing.txt"), b"keep").unwrap();
        let ext_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 13,
            "method": "tools/call",
            "params": {
                "name": "extract_archive",
                "arguments": {
                    "archivePath": dest_zip.to_string_lossy(),
                    "destDir": non_empty.to_string_lossy()
                }
            }
        })
        .to_string();
        let ext_resp = mcp_server::handle_mcp_request(&ext_req, &cfg_rw).unwrap();
        assert_eq!(ext_resp["result"]["isError"], true);
    }

    #[test]
    fn test_mcp_config_snippet_generation() {
        let ro = mcp_server::get_mcp_config_snippet(true, vec![r"C:\Docs".to_string()]).unwrap();
        assert!(ro.read_only);
        assert_eq!(ro.tool_count, 14);
        assert!(ro.args.contains(&"--mcp".to_string()));
        assert!(ro.args.contains(&"--read-only".to_string()));
        assert!(ro.args.contains(&"--allowed-roots".to_string()));
        let parsed: serde_json::Value = serde_json::from_str(&ro.json_snippet).unwrap();
        assert!(parsed["mcpServers"]["file-studio"]["command"].is_string());

        let rw = mcp_server::get_mcp_config_snippet(false, Vec::new()).unwrap();
        assert!(!rw.read_only);
        assert_eq!(rw.tool_count, 17);
    }

    #[test]
    fn test_turkish_case_folding_and_scanned_pdf_warning() {
        let tmp = TempDir::new("fs_tr_scanned_test");
        let txt_path = tmp.path.join("İSTANBUL_FATURASI.txt");
        fs::write(&txt_path, "İRSALİYE ÖDEME IĞDIR ÇEKİ ŞİRKETİ").unwrap();

        let mut pdf_doc = lopdf::Document::with_version("1.5");
        let pages_id = pdf_doc.new_object_id();
        let content_id = pdf_doc.add_object(lopdf::Stream::new(lopdf::Dictionary::new(), Vec::new()));
        let mut page_dict = lopdf::Dictionary::new();
        page_dict.set("Type", lopdf::Object::Name(b"Page".to_vec()));
        page_dict.set("Parent", lopdf::Object::Reference(pages_id));
        page_dict.set("Contents", lopdf::Object::Reference(content_id));
        let page_id = pdf_doc.add_object(page_dict);

        let mut pages_dict = lopdf::Dictionary::new();
        pages_dict.set("Type", lopdf::Object::Name(b"Pages".to_vec()));
        pages_dict.set("Kids", lopdf::Object::Array(vec![page_id.into()]));
        pages_dict.set("Count", lopdf::Object::Integer(1));
        pdf_doc.objects.insert(pages_id, lopdf::Object::Dictionary(pages_dict));

        let mut catalog_dict = lopdf::Dictionary::new();
        catalog_dict.set("Type", lopdf::Object::Name(b"Catalog".to_vec()));
        catalog_dict.set("Pages", lopdf::Object::Reference(pages_id));
        let catalog_id = pdf_doc.add_object(catalog_dict);
        pdf_doc.trailer.set("Root", catalog_id);
        let pdf_path = tmp.path.join("taranmis_fatura.pdf");
        pdf_doc.save(&pdf_path).unwrap();

        let make_params = |query: &str, mode: &str| search::SearchParams {
            roots: vec![tmp.path.to_string_lossy().to_string()],
            query: query.to_string(),
            mode: mode.to_string(),
            max_results: Some(50),
            ..Default::default()
        };

        let name_res = search::run_search(
            make_params("istanbul", "name"),
            Arc::new(AtomicBool::new(false)),
            |_, _, _| {},
        )
        .unwrap();
        assert_eq!(name_res.matched_count, 1);

        for q in ["İRSALİYE", "irsaliye", "ığdır", "IĞDIR", "ödeme"] {
            let content_res = search::run_search(
                make_params(q, "content"),
                Arc::new(AtomicBool::new(false)),
                |_, _, _| {},
            )
            .unwrap();
            assert_eq!(content_res.matched_count, 1, "Failed query: {}", q);
            assert!(!content_res.items[0].snippet.is_empty());
        }

        let scan_res = search::run_search(
            make_params("fatura", "content"),
            Arc::new(AtomicBool::new(false)),
            |_, _, _| {},
        )
        .unwrap();
        assert_eq!(scan_res.skipped_scanned_pdf_count, 1);
        assert!(scan_res
            .scanned_pdf_samples
            .iter()
            .any(|p| p.ends_with("taranmis_fatura.pdf")));
        assert!(!scan_res.warnings.is_empty());

        let cfg_ro = mcp_server::McpConfig::from_roots(true, vec![tmp.path.to_string_lossy().to_string()]);
        let read_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 99,
            "method": "tools/call",
            "params": {
                "name": "read_document_text",
                "arguments": { "path": pdf_path.to_string_lossy() }
            }
        })
        .to_string();
        let read_resp = mcp_server::handle_mcp_request(&read_req, &cfg_ro).unwrap();
        let inner: serde_json::Value =
            serde_json::from_str(read_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(inner["isScannedPdf"], true);
        assert!(inner["warning"].is_string());
    }

    fn write_synthetic_text_pdf(path: &Path, page_texts: &[&str]) {
        let mut doc = lopdf::Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let mut font_dict = lopdf::Dictionary::new();
        font_dict.set("Type", lopdf::Object::Name(b"Font".to_vec()));
        font_dict.set("Subtype", lopdf::Object::Name(b"Type1".to_vec()));
        font_dict.set("BaseFont", lopdf::Object::Name(b"Helvetica".to_vec()));
        let font_id = doc.add_object(font_dict);

        let mut font_res = lopdf::Dictionary::new();
        font_res.set("F1", lopdf::Object::Reference(font_id));
        let mut resources = lopdf::Dictionary::new();
        resources.set("Font", lopdf::Object::Dictionary(font_res));
        let res_id = doc.add_object(resources);

        let mut kids = Vec::with_capacity(page_texts.len());
        for txt in page_texts {
            let escaped = txt.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");
            let stream_bytes = if txt.trim().is_empty() {
                Vec::new()
            } else {
                format!("BT /F1 12 Tf 50 720 Td ({}) Tj ET", escaped).into_bytes()
            };
            let content_id = doc.add_object(lopdf::Stream::new(lopdf::Dictionary::new(), stream_bytes));
            let mut page_dict = lopdf::Dictionary::new();
            page_dict.set("Type", lopdf::Object::Name(b"Page".to_vec()));
            page_dict.set("Parent", lopdf::Object::Reference(pages_id));
            page_dict.set("Resources", lopdf::Object::Reference(res_id));
            page_dict.set("MediaBox", lopdf::Object::Array(vec![0.into(), 0.into(), 595.into(), 842.into()]));
            page_dict.set("Contents", lopdf::Object::Reference(content_id));
            let pid = doc.add_object(page_dict);
            kids.push(pid.into());
        }

        let mut pages_dict = lopdf::Dictionary::new();
        pages_dict.set("Type", lopdf::Object::Name(b"Pages".to_vec()));
        pages_dict.set("Kids", lopdf::Object::Array(kids));
        pages_dict.set("Count", lopdf::Object::Integer(page_texts.len() as i64));
        doc.objects.insert(pages_id, lopdf::Object::Dictionary(pages_dict));

        let mut catalog_dict = lopdf::Dictionary::new();
        catalog_dict.set("Type", lopdf::Object::Name(b"Catalog".to_vec()));
        catalog_dict.set("Pages", lopdf::Object::Reference(pages_id));
        let catalog_id = doc.add_object(catalog_dict);
        doc.trailer.set("Root", catalog_id);
        doc.save(path).unwrap();
    }

    fn write_synthetic_xlsx_20_sheets(path: &Path) {
        let f = File::create(path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = SimpleFileOptions::default();

        zw.start_file("[Content_Types].xml", opts).unwrap();
        let mut ct = String::from(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>"#,
        );
        for i in 1..=20 {
            ct.push_str(&format!(
                r#"<Override PartName="/xl/worksheets/sheet{}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#,
                i
            ));
        }
        ct.push_str("</Types>");
        zw.write_all(ct.as_bytes()).unwrap();

        zw.start_file("_rels/.rels", opts).unwrap();
        zw.write_all(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#,
        )
        .unwrap();

        zw.start_file("xl/_rels/workbook.xml.rels", opts).unwrap();
        let mut wrels = String::from(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rIdStyle" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#,
        );
        for i in 1..=20 {
            wrels.push_str(&format!(
                r#"<Relationship Id="rId{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{}.xml"/>"#,
                i, i
            ));
        }
        wrels.push_str("</Relationships>");
        zw.write_all(wrels.as_bytes()).unwrap();

        zw.start_file("xl/styles.xml", opts).unwrap();
        zw.write_all(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts>
<fills count="1"><fill><patternFill patternType="none"/></fill></fills>
<borders count="1"><border/></borders>
<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
<cellXfs count="2">
<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>
<xf numFmtId="14" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/>
</cellXfs>
</styleSheet>"#,
        )
        .unwrap();

        zw.start_file("xl/workbook.xml", opts).unwrap();
        let mut wb = String::from(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>"#,
        );
        for i in 1..=20 {
            let state = if i == 19 { r#" state="hidden""# } else { "" };
            wb.push_str(&format!(
                r#"<sheet name="Sayfa{}" sheetId="{}"{} r:id="rId{}"/>"#,
                i, i, state, i
            ));
        }
        wb.push_str("</sheets></workbook>");
        zw.write_all(wb.as_bytes()).unwrap();

        for i in 1..=20 {
            zw.start_file(format!("xl/worksheets/sheet{}.xml", i), opts)
                .unwrap();
            let mut ws = String::from(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>"#,
            );
            if i == 1 {
                ws.push_str(r#"<row r="1"><c r="A1" t="inlineStr"><is><t>Code</t></is></c><c r="B1" t="inlineStr"><is><t>Amount</t></is></c><c r="C1" t="inlineStr"><is><t>Date</t></is></c></row>"#);
                for r in 2..=3500 {
                    if r == 3400 {
                        ws.push_str(r#"<row r="3400"><c r="A3400" t="inlineStr"><is><t>DEEP_ROW_3400_NEEDLE</t></is></c><c r="B3400"><v>9875.5</v></c><c r="C3400" s="1"><v>46372</v></c></row>"#);
                    } else {
                        ws.push_str(&format!(
                            r#"<row r="{}"><c r="A{}" t="inlineStr"><is><t>ROW-{}</t></is></c><c r="B{}"><v>{}</v></c><c r="C{}" s="1"><v>46350</v></c></row>"#,
                            r, r, r, r, r, r
                        ));
                    }
                }
            } else if i == 18 {
                ws.push_str(r#"<row r="1"><c r="A1" t="inlineStr"><is><t>Key</t></is></c><c r="B1" t="inlineStr"><is><t>Note</t></is></c></row>"#);
                ws.push_str(r#"<row r="2"><c r="A2" t="inlineStr"><is><t>SHEET18_CELL_A2_NEEDLE</t></is></c><c r="B2" t="inlineStr"><is><t>İstanbul Onay</t></is></c></row>"#);
            } else {
                ws.push_str(&format!(
                    r#"<row r="1"><c r="A1" t="inlineStr"><is><t>S{}</t></is></c></row>"#,
                    i
                ));
            }
            ws.push_str("</sheetData></worksheet>");
            zw.write_all(ws.as_bytes()).unwrap();
        }
        zw.finish().unwrap();
    }

    #[test]
    fn test_e1_e2_unlimited_search_coverage_and_ranged_read() {
        let tmp = TempDir::new("fs_e1_e2");

        // 100-page PDF where target word is on page 90
        let mut page_texts: Vec<String> = (1..=100).map(|i| format!("Filler page {}", i)).collect();
        page_texts[89] = "Confidential PAGE_90_NEEDLE detected".to_string();
        let refs: Vec<&str> = page_texts.iter().map(|s| s.as_str()).collect();
        let big_pdf = tmp.path.join("big100.pdf");
        write_synthetic_text_pdf(&big_pdf, &refs);

        // 20-sheet, 3500-row Excel workbook
        let big_xlsx = tmp.path.join("multi20.xlsx");
        write_synthetic_xlsx_20_sheets(&big_xlsx);

        // 2.5 MiB plain text file with needle after 2.5 MiB
        let big_txt = tmp.path.join("huge.log");
        let mut txt_payload = vec![b'x'; 2_600_000];
        txt_payload.extend_from_slice(b"\nTAIL_2_5MB_NEEDLE_OK\n");
        fs::write(&big_txt, &txt_payload).unwrap();

        let cfg = mcp_server::McpConfig::from_roots(true, vec![tmp.path.to_string_lossy().to_string()]);
        let call_tool = |id: u64, name: &str, arguments: serde_json::Value| -> serde_json::Value {
            let req = serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": { "name": name, "arguments": arguments }
            })
            .to_string();
            let resp = mcp_server::handle_mcp_request(&req, &cfg).unwrap();
            assert_eq!(resp["result"]["isError"], false, "Tool {} failed: {}", name, resp);
            serde_json::from_str(resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
        };

        // Default unlimited search finds page 90, sheet 18, row 3400, and 2.5MB tail
        for (idx, q) in ["PAGE_90_NEEDLE", "SHEET18_CELL_A2_NEEDLE", "DEEP_ROW_3400_NEEDLE", "TAIL_2_5MB_NEEDLE_OK"].iter().enumerate() {
            let out = call_tool(idx as u64 + 1, "search_files", serde_json::json!({
                "roots": [tmp.path.to_string_lossy()],
                "query": q,
                "mode": "content"
            }));
            assert_eq!(out["matchedCount"], 1, "Expected match for {} in {:?}", q, out);
            assert!(out["coverage"]["filesContentSearched"].as_u64().unwrap() >= 1);
        }

        // Explicit limits populate coverage breakdown & warnings cleanly
        let capped = call_tool(10, "search_files", serde_json::json!({
            "roots": [tmp.path.to_string_lossy()],
            "query": "PAGE_90_NEEDLE",
            "mode": "content",
            "maxPagesPerPdf": 10,
            "maxSheets": 5,
            "maxRowsPerSheet": 100,
            "maxPlainReadBytes": 1000
        }));
        assert_eq!(capped["matchedCount"], 0);
        assert!(capped["coverage"]["pdfPagesBeyondLimit"].as_u64().unwrap() >= 90);
        assert!(capped["coverage"]["sheetsBeyondLimit"].as_u64().unwrap() >= 15);
        assert!(capped["coverage"]["sheetsRowTruncated"].as_u64().unwrap() >= 1);
        assert!(capped["coverage"]["plainBytesTruncated"].as_u64().unwrap() >= 1);
        assert!(!capped["warnings"].as_array().unwrap().is_empty());

        // Ranged PDF read: page 90 out of 100
        let r_pdf = call_tool(11, "read_document_text", serde_json::json!({
            "path": big_pdf.to_string_lossy(),
            "pageRange": "90"
        }));
        assert_eq!(r_pdf["pageCount"], 100);
        assert_eq!(r_pdf["pagesReturned"], "90");
        assert!(r_pdf["text"].as_str().unwrap().contains("PAGE_90_NEEDLE"));

        // Ranged Excel read: rows 3390..3410 -> 21 rows + ISO date formatting
        let r_xlsx = call_tool(12, "read_document_text", serde_json::json!({
            "path": big_xlsx.to_string_lossy(),
            "sheetName": "Sayfa1",
            "rowRange": "3390-3410"
        }));
        assert_eq!(r_xlsx["rowsReturned"], 21);
        let xtxt = r_xlsx["text"].as_str().unwrap();
        assert!(xtxt.contains("DEEP_ROW_3400_NEEDLE"));
        assert!(xtxt.contains("2026-12-16"), "Expected ISO date from serial 46372 in:\n{}", xtxt);
    }

    #[test]
    fn test_e4_e6_find_in_documents_and_workbook_query() {
        let tmp = TempDir::new("fs_e4_e6");
        let lines_txt = tmp.path.join("multi_hit.txt");
        fs::write(&lines_txt, "alpha\nTARGET line 1\nTARGET line 2\nTARGET line 3\nTARGET line 4\nTARGET line 5\n").unwrap();
        let xlsx_path = tmp.path.join("wb20.xlsx");
        write_synthetic_xlsx_20_sheets(&xlsx_path);

        let cfg = mcp_server::McpConfig::from_roots(true, vec![tmp.path.to_string_lossy().to_string()]);
        let call_tool = |id: u64, name: &str, arguments: serde_json::Value| -> serde_json::Value {
            let req = serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": { "name": name, "arguments": arguments }
            })
            .to_string();
            let resp = mcp_server::handle_mcp_request(&req, &cfg).unwrap();
            assert_eq!(resp["result"]["isError"], false, "Tool {} failed: {}", name, resp);
            serde_json::from_str(resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
        };

        // 5 hits in one file all returned
        let f_res = call_tool(1, "find_in_documents", serde_json::json!({
            "root": tmp.path.to_string_lossy(),
            "queries": ["TARGET", "SHEET18_CELL_A2_NEEDLE"],
            "maxHitsPerFile": 10
        }));
        assert_eq!(f_res["matchedCount"], 6);
        let hits_tsv = f_res["hitsTsv"].as_str().unwrap();
        assert!(hits_tsv.contains("Sayfa18!A2"), "Missing Excel coord in {}", hits_tsv);

        // describe_workbook inspects all 20 sheets including hidden flag
        let desc = call_tool(2, "describe_workbook", serde_json::json!({
            "path": xlsx_path.to_string_lossy()
        }));
        assert_eq!(desc["sheetCount"], 20);
        let sheets = desc["sheets"].as_array().unwrap();
        assert_eq!(sheets[17]["name"], "Sayfa18");
        assert_eq!(sheets[18]["hidden"], true);

        // query_table findAnywhere locates Sayfa18!A2 (also Turkish folding)
        let fa = call_tool(3, "query_table", serde_json::json!({
            "path": xlsx_path.to_string_lossy(),
            "findAnywhere": "istanbul onay"
        }));
        assert_eq!(fa["matchedCount"], 1);
        assert_eq!(fa["matches"][0]["cell"], "Sayfa18!B2");

        // query_table where filters row 3400 across 3500 rows
        let qt = call_tool(4, "query_table", serde_json::json!({
            "path": xlsx_path.to_string_lossy(),
            "sheet": "Sayfa1",
            "where": [{ "column": "Amount", "op": ">", "value": 9000 }],
            "columns": ["Code", "Date"]
        }));
        assert_eq!(qt["matchedCount"], 1);
        assert!(qt["tsv"].as_str().unwrap().contains("DEEP_ROW_3400_NEEDLE"));
        assert!(qt["tsv"].as_str().unwrap().contains("2026-12-16"));
    }

    #[test]
    fn test_e3_e7_e8_e10_hash_compact_mail_and_build_id() {
        let tmp = TempDir::new("fs_e7_e8_e10");
        let f1 = tmp.path.join("sample.txt");
        fs::write(&f1, b"hash-me-2026").unwrap();

        // Synthetic .eml with attachment
        let eml_path = tmp.path.join("memo.eml");
        let eml_raw = "From: Sender <sender@example.com>\r\nTo: receiver@example.com\r\nSubject: =?UTF-8?B?VGVzdCDDlg==?=\r\nDate: Wed, 16 Dec 2026 09:00:00 +0300\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"BND123\"\r\n\r\n--BND123\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nEML_BODY_NEEDLE\r\n--BND123\r\nContent-Type: text/plain\r\nContent-Disposition: attachment; filename=\"att.txt\"\r\n\r\nhello-att\r\n--BND123--\r\n";
        fs::write(&eml_path, eml_raw.as_bytes()).unwrap();

        // Synthetic CFBF .msg
        let msg_path = tmp.path.join("outlook_sample.msg");
        {
            let mut comp = cfb::create(&msg_path).unwrap();
            let encode_utf16 = |s: &str| -> Vec<u8> {
                s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect()
            };
            comp.create_stream("/__substg1.0_0037001F").unwrap().write_all(&encode_utf16("MSG_SUBJECT_NEEDLE")).unwrap();
            comp.create_stream("/__substg1.0_0c1a001F").unwrap().write_all(&encode_utf16("Alice Demo")).unwrap();
            comp.create_stream("/__substg1.0_0c1f001F").unwrap().write_all(&encode_utf16("alice@example.com")).unwrap();
            comp.create_stream("/__substg1.0_0e04001F").unwrap().write_all(&encode_utf16("bob@example.com")).unwrap();
            comp.create_stream("/__substg1.0_1000001F").unwrap().write_all(&encode_utf16("MSG_BODY_NEEDLE_OK")).unwrap();
            comp.create_storage("/__attach_version1.0_#00000000").unwrap();
            comp.create_stream("/__attach_version1.0_#00000000/__substg1.0_3707001F").unwrap().write_all(&encode_utf16("inv.txt")).unwrap();
            comp.create_stream("/__attach_version1.0_#00000000/__substg1.0_37010102").unwrap().write_all(b"msg-att-bytes").unwrap();
            comp.flush().unwrap();
        }

        let cfg_ro = mcp_server::McpConfig::from_roots(true, vec![tmp.path.to_string_lossy().to_string()]);
        let cfg_rw = mcp_server::McpConfig::from_roots(false, vec![tmp.path.to_string_lossy().to_string()]);

        // E3: protocol version echo + FS_BUILD_ID
        let init_resp = mcp_server::handle_mcp_request(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
            &cfg_ro,
        )
        .unwrap();
        assert_eq!(init_resp["result"]["protocolVersion"], "2025-06-18");
        let ver = init_resp["result"]["serverInfo"]["version"].as_str().unwrap();
        assert!(ver.starts_with("1.4.6+"), "Unexpected version: {}", ver);

        // E7: batch sha256 + blake3
        let hash_req = serde_json::json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": { "name": "compute_file_hash", "arguments": { "root": tmp.path.to_string_lossy(), "algorithm": "sha256" } }
        }).to_string();
        let hash_resp = mcp_server::handle_mcp_request(&hash_req, &cfg_ro).unwrap();
        assert_eq!(hash_resp["result"]["isError"], false);
        let hash_payload: serde_json::Value = serde_json::from_str(hash_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(hash_payload["count"], 3);
        assert!(hash_payload["hashesTsv"].as_str().unwrap().contains("sample.txt"));

        // E8: compact list_directory
        let ls_req = serde_json::json!({
            "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": { "name": "list_directory", "arguments": { "path": tmp.path.to_string_lossy() } }
        }).to_string();
        let ls_resp = mcp_server::handle_mcp_request(&ls_req, &cfg_ro).unwrap();
        let ls_val: serde_json::Value = serde_json::from_str(ls_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert!(ls_val["entriesTsv"].as_str().unwrap().contains("outlook_sample.msg"));

        // E10: read_mail .msg & .eml + search .msg content + extract_mail_attachments RO guard + overwrite guard
        let msg_req = serde_json::json!({
            "jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": { "name": "read_mail", "arguments": { "path": msg_path.to_string_lossy() } }
        }).to_string();
        let msg_resp = mcp_server::handle_mcp_request(&msg_req, &cfg_ro).unwrap();
        let msg_val: serde_json::Value = serde_json::from_str(msg_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(msg_val["subject"], "MSG_SUBJECT_NEEDLE");
        assert!(msg_val["body"].as_str().unwrap().contains("MSG_BODY_NEEDLE_OK"));
        assert_eq!(msg_val["attachments"][0]["name"], "inv.txt");

        let eml_req = serde_json::json!({
            "jsonrpc": "2.0", "id": 5, "method": "tools/call",
            "params": { "name": "read_mail", "arguments": { "path": eml_path.to_string_lossy() } }
        }).to_string();
        let eml_resp = mcp_server::handle_mcp_request(&eml_req, &cfg_ro).unwrap();
        let eml_val: serde_json::Value = serde_json::from_str(eml_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(eml_val["attachments"][0]["name"], "att.txt");
        assert!(eml_val["body"].as_str().unwrap().contains("EML_BODY_NEEDLE"));

        let srch_msg = serde_json::json!({
            "jsonrpc": "2.0", "id": 6, "method": "tools/call",
            "params": { "name": "search_files", "arguments": { "roots": [tmp.path.to_string_lossy()], "query": "MSG_BODY_NEEDLE_OK", "mode": "content" } }
        }).to_string();
        let srch_msg_resp = mcp_server::handle_mcp_request(&srch_msg, &cfg_ro).unwrap();
        let srch_msg_val: serde_json::Value = serde_json::from_str(srch_msg_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(srch_msg_val["matchedCount"], 1);

        let att_dir = tmp.path.join("atts");
        let ext_att_req = serde_json::json!({
            "jsonrpc": "2.0", "id": 7, "method": "tools/call",
            "params": { "name": "extract_mail_attachments", "arguments": { "path": msg_path.to_string_lossy(), "destDir": att_dir.to_string_lossy() } }
        }).to_string();
        // Blocked in read-only
        let ro_att = mcp_server::handle_mcp_request(&ext_att_req, &cfg_ro).unwrap();
        assert_eq!(ro_att["result"]["isError"], true);
        // Succeeds once in rw, then blocks overwrite
        let rw_att1 = mcp_server::handle_mcp_request(&ext_att_req, &cfg_rw).unwrap();
        assert_eq!(rw_att1["result"]["isError"], false);
        assert_eq!(fs::read_to_string(att_dir.join("inv.txt")).unwrap(), "msg-att-bytes");
        let rw_att2 = mcp_server::handle_mcp_request(&ext_att_req, &cfg_rw).unwrap();
        assert_eq!(rw_att2["result"]["isError"], true);
    }

    #[test]
    fn test_k1_k2_k4_k5_pdfium_unreadable_cli_index_and_compact_coverage() {
        #[cfg(target_os = "windows")]
        assert_eq!(
            pdf_reader::pdf_backend_name(),
            "pdfium",
            "Expected PDFium native backend on Windows"
        );
        #[cfg(not(target_os = "windows"))]
        assert!(
            matches!(pdf_reader::pdf_backend_name(), "pdfium" | "lopdf"),
            "Unexpected PDF backend: {}",
            pdf_reader::pdf_backend_name()
        );

        let tmp = TempDir::new("fs_k1_k2_k4_k5");
        let good_pdf = tmp.path.join("good.pdf");
        write_synthetic_text_pdf(&good_pdf, &["Page 1 VALID_K1_NEEDLE", "Page 2 clean"]);

        // 4 corrupt documents across PDF, XLSX, DOCX, MSG
        fs::write(tmp.path.join("bozuk1.pdf"), b"%PDF-1.4\ncorrupt-payload-without-xref").unwrap();
        fs::write(tmp.path.join("bozuk2.xlsx"), b"not-a-valid-zip-xlsx").unwrap();
        fs::write(tmp.path.join("bozuk3.docx"), b"not-a-valid-zip-docx").unwrap();
        fs::write(tmp.path.join("bozuk4.msg"), b"not-a-valid-cfbf-msg").unwrap();

        let cfg = mcp_server::McpConfig::from_roots(true, vec![tmp.path.to_string_lossy().to_string()]);
        let call_tool = |id: u64, name: &str, arguments: serde_json::Value| -> serde_json::Value {
            let req = serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": { "name": name, "arguments": arguments }
            })
            .to_string();
            let resp = mcp_server::handle_mcp_request(&req, &cfg).unwrap();
            assert_eq!(resp["result"]["isError"], false, "Tool {} failed: {}", name, resp);
            serde_json::from_str(resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
        };

        // K1/K2/K5: search_files counts valid PDF in filesContentSearched, excludes 4 corrupt files into filesUnreadable,
        // caps samples at 3 root-relative entries, and omits zero-value keys.
        let srch = call_tool(1, "search_files", serde_json::json!({
            "roots": [tmp.path.to_string_lossy()],
            "query": "VALID_K1_NEEDLE",
            "mode": "content"
        }));
        assert_eq!(srch["matchedCount"], 1);
        let cov = srch["coverage"].as_object().unwrap();
        assert_eq!(cov["filesContentSearched"], 1);
        assert_eq!(cov["filesUnreadable"], 4);
        #[cfg(target_os = "windows")]
        assert_eq!(cov["pdfEngine"], "pdfium");
        #[cfg(not(target_os = "windows"))]
        assert!(matches!(cov["pdfEngine"].as_str(), Some("pdfium" | "lopdf")));
        assert!(!cov.contains_key("pdfPagesBeyondLimit"));
        assert!(!cov.contains_key("skippedCloudCount"));
        let samples = cov["filesUnreadableSamples"].as_array().unwrap();
        assert_eq!(samples.len(), 3);
        for s in samples {
            let st = s.as_str().unwrap();
            assert!(!st.contains(":\\"), "Expected root-relative sample, got {}", st);
        }

        // K5: read_document_text returns root-relative path and string pagesReturned ("1")
        let r_good = call_tool(2, "read_document_text", serde_json::json!({
            "path": good_pdf.to_string_lossy(),
            "pageRange": "1"
        }));
        assert_eq!(r_good["path"], "good.pdf");
        assert_eq!(r_good["pagesReturned"], "1");
        assert_eq!(r_good["pdfEngine"], "pdfium");
        assert!(r_good.get("pagesNoText").is_none());

        // K2/K5: find_in_documents also tracks unreadable files cleanly
        let fid = call_tool(3, "find_in_documents", serde_json::json!({
            "root": tmp.path.to_string_lossy(),
            "queries": ["VALID_K1_NEEDLE"]
        }));
        assert_eq!(fid["matchedCount"], 1);
        assert_eq!(fid["coverage"]["filesUnreadable"], 4);
        assert!(fid["coverage"]["filesUnreadableSamples"].as_array().unwrap().len() <= 3);

        // K4: index build populates name index and search_files uses it
        search::build_search_index_into_state(
            vec![tmp.path.to_string_lossy().to_string()],
            &cfg.index_state,
        )
        .unwrap();
        let name_idx = call_tool(4, "search_files", serde_json::json!({
            "roots": [tmp.path.to_string_lossy()],
            "query": "good",
            "mode": "name",
            "useIndex": true
        }));
        assert_eq!(name_idx["matchedCount"], 1);
        assert_eq!(name_idx["coverage"]["usedNameIndex"], true);
    }

    #[test]
    fn test_y1_y2_y5_xlsx_stream_sparse_hash_and_data_dir_isolation() {
        let tmp = TempDir::new("fs_y1_y2_y5");

        // Y1: SHA-256 helper deterministic check
        let hash_sample = tmp.path.join("sample_hash.bin");
        fs::write(&hash_sample, b"abc").unwrap();
        assert_eq!(
            pdf_reader::sha256_file_hex(&hash_sample).as_deref(),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );

        // Y5: FILE_STUDIO_DATA_DIR isolates index_cache_path cleanly
        let custom_cache = search::resolve_index_cache_path(Some(&tmp.path.to_string_lossy())).unwrap();
        assert_eq!(custom_cache, tmp.path.join("search_index_v1.zip"));

        // Y2: Sparse Excel (.xlsx) with phantom A1:XFD50000 dimension, sharedStrings + rich-text + <rPh> ruby ignore + <f> ignore
        let sparse_xlsx = tmp.path.join("sparse_phantom.xlsx");
        {
            let f = File::create(&sparse_xlsx).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = SimpleFileOptions::default();

            zw.start_file("[Content_Types].xml", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-officedocument.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
<Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>
<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
</Types>"#).unwrap();

            zw.start_file("_rels/.rels", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#).unwrap();

            zw.start_file("xl/workbook.xml", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#).unwrap();

            zw.start_file("xl/_rels/workbook.xml.rels", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#).unwrap();

            zw.start_file("xl/sharedStrings.xml", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="2" uniqueCount="2">
<si><r><t>SPARSE_EXCEL_</t></r><r><t>NEEDLE_2026</t></r><rPh sb="0" eb="1"><t>SHOULD_BE_IGNORED_RPH</t></rPh></si>
<si><t>Header Key &amp; Notes</t></si>
</sst>"#).unwrap();

            zw.start_file("xl/worksheets/sheet1.xml", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<dimension ref="A1:XFD50000"/>
<sheetData>
<row r="1"><c r="A1" t="s"><v>1</v></c></row>
<row r="50000"><c r="Z50000" t="s"><v>0</v></c><c r="AA50000" t="str"><f>SKIP_FORMULA_EXPR</f><v>FORMULA_CACHE_VALUE</v></c></row>
</sheetData>
</worksheet>"#).unwrap();
            zw.finish().unwrap();
        }

        let cfg = mcp_server::McpConfig::from_roots(true, vec![tmp.path.to_string_lossy().to_string()]);
        let call_tool = |id: u64, name: &str, arguments: serde_json::Value| -> serde_json::Value {
            let req = serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": { "name": name, "arguments": arguments }
            })
            .to_string();
            let resp = mcp_server::handle_mcp_request(&req, &cfg).unwrap();
            assert_eq!(resp["result"]["isError"], false, "Tool {} failed: {}", name, resp);
            serde_json::from_str(resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
        };

        let s_hit = call_tool(1, "search_files", serde_json::json!({
            "roots": [tmp.path.to_string_lossy()],
            "query": "SPARSE_EXCEL_NEEDLE_2026",
            "mode": "content"
        }));
        assert_eq!(s_hit["matchedCount"], 1);

        let fid = call_tool(2, "find_in_documents", serde_json::json!({
            "root": tmp.path.to_string_lossy(),
            "queries": ["SPARSE_EXCEL_NEEDLE_2026", "FORMULA_CACHE_VALUE", "SHOULD_BE_IGNORED_RPH", "SKIP_FORMULA_EXPR"]
        }));
        assert_eq!(fid["matchedCount"], 2);
        let tsv = fid["hitsTsv"].as_str().unwrap();
        assert!(tsv.contains("Sheet1!Z50000"), "Expected Z50000 coord in {}", tsv);
        assert!(tsv.contains("Sheet1!AA50000"), "Expected AA50000 coord in {}", tsv);
        assert!(!tsv.contains("SHOULD_BE_IGNORED_RPH"));
        assert!(!tsv.contains("SKIP_FORMULA_EXPR"));
    }

    #[test]
    fn test_multi_query_per_file_cap_fairness_and_truncation() {
        let tmp = TempDir::new("fs_multi_query_cap");

        // 1. TXT with 12 occurrences of COMMON_TOKEN followed by 1 RARE_TARGET_42
        let mut txt_lines = Vec::new();
        for i in 1..=12 {
            txt_lines.push(format!("Line {} has COMMON_TOKEN here", i));
        }
        txt_lines.push("Line 13 contains RARE_TARGET_42 at the end".to_string());
        fs::write(tmp.path.join("sample.txt"), txt_lines.join("\n")).unwrap();

        // 2. PDF with 12 pages/lines of COMMON_TOKEN followed by RARE_TARGET_42 on page 2
        let mut p1_lines = Vec::new();
        for i in 1..=12 {
            p1_lines.push(format!("Row {} COMMON_TOKEN", i));
        }
        write_synthetic_text_pdf(
            &tmp.path.join("sample.pdf"),
            &[&p1_lines.join(" "), "Tail page has RARE_TARGET_42 needle"],
        );

        // 3. XLSX with 12 rows of COMMON_TOKEN followed by row 13 RARE_TARGET_42
        let xlsx_path = tmp.path.join("sample.xlsx");
        {
            let f = File::create(&xlsx_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = SimpleFileOptions::default();

            zw.start_file("[Content_Types].xml", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-officedocument.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
</Types>"#).unwrap();
            zw.start_file("_rels/.rels", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#).unwrap();
            zw.start_file("xl/workbook.xml", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#).unwrap();
            zw.start_file("xl/_rels/workbook.xml.rels", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#).unwrap();
            zw.start_file("xl/worksheets/sheet1.xml", opts).unwrap();
            let mut sheet_xml = String::from(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>"#,
            );
            for r in 1..=12 {
                sheet_xml.push_str(&format!(
                    r#"<row r="{r}"><c r="A{r}" t="inlineStr"><is><t>COMMON_TOKEN row {r}</t></is></c></row>"#,
                    r = r
                ));
            }
            sheet_xml.push_str(
                r#"<row r="13"><c r="A13" t="inlineStr"><is><t>RARE_TARGET_42 row 13</t></is></c></row>"#,
            );
            sheet_xml.push_str("</sheetData></worksheet>");
            zw.write_all(sheet_xml.as_bytes()).unwrap();
            zw.finish().unwrap();
        }

        let cfg = mcp_server::McpConfig::from_roots(true, vec![tmp.path.to_string_lossy().to_string()]);
        let call_tool = |id: u64, arguments: serde_json::Value| -> serde_json::Value {
            let req = serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": { "name": "find_in_documents", "arguments": arguments }
            })
            .to_string();
            let resp = mcp_server::handle_mcp_request(&req, &cfg).unwrap();
            assert_eq!(resp["result"]["isError"], false, "Tool failed: {}", resp);
            serde_json::from_str(resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
        };

        // Multi-query with tight per-file cap (2): COMMON_TOKEN must be capped at 2/file (6 total),
        // RARE_TARGET_42 must NOT be starved and must match in all 3 files (3 total), and truncated=true.
        let multi = call_tool(
            1,
            serde_json::json!({
                "root": tmp.path.to_string_lossy(),
                "queries": ["COMMON_TOKEN", "RARE_TARGET_42"],
                "maxHitsPerFile": 2,
                "maxHits": 12
            }),
        );
        let tsv = multi["hitsTsv"].as_str().unwrap();
        let common_hits: Vec<&str> = tsv.lines().filter(|l| l.starts_with("COMMON_TOKEN\t")).collect();
        let rare_hits: Vec<&str> = tsv.lines().filter(|l| l.starts_with("RARE_TARGET_42\t")).collect();
        assert_eq!(common_hits.len(), 6, "Expected 2 COMMON_TOKEN hits per file in:\n{}", tsv);
        assert_eq!(rare_hits.len(), 3, "Expected all 3 RARE_TARGET_42 hits (xlsx, pdf, txt) in:\n{}", tsv);
        assert_eq!(multi["truncated"], true);
        assert!(!multi["warnings"].as_array().unwrap().is_empty());

        // Single uncapped rare query must return 3 hits with truncated=false
        let single_rare = call_tool(
            2,
            serde_json::json!({
                "root": tmp.path.to_string_lossy(),
                "queries": ["RARE_TARGET_42"],
                "maxHitsPerFile": 5,
                "maxHits": 20
            }),
        );
        assert_eq!(single_rare["matchedCount"], 3);
        assert_eq!(single_rare["truncated"], false);

        // W1: 36 files with frequent token + 1 trailing file with rare token under default maxHits=40 & maxChars=4000
        let w1_dir = tmp.path.join("w1_chars_budget");
        fs::create_dir_all(&w1_dir).unwrap();
        let pad_before = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi";
        let pad_after = "omicron pi rho sigma tau upsilon phi chi psi omega alpha beta gamma delta";
        for i in 1..=36 {
            fs::write(
                w1_dir.join(format!("f{:02}.txt", i)),
                format!("{} FREQ_TOKEN_2026 {}", pad_before, pad_after),
            )
            .unwrap();
        }
        fs::write(
            w1_dir.join("z_last.txt"),
            format!("{} RARE_TOKEN_7731 {}", pad_before, pad_after),
        )
        .unwrap();

        let w1_res = call_tool(
            3,
            serde_json::json!({
                "root": w1_dir.to_string_lossy(),
                "queries": ["FREQ_TOKEN_2026", "RARE_TOKEN_7731"],
                "maxHitsPerFile": 5,
                "maxHits": 40,
                "maxChars": 4000
            }),
        );
        let w1_tsv = w1_res["hitsTsv"].as_str().unwrap();
        assert!(w1_tsv.contains("RARE_TOKEN_7731\t"), "Rare query dropped by maxChars in:\n{}", w1_tsv);
        assert_eq!(w1_res["truncated"], true);
        let warns: Vec<String> = w1_res["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect();
        assert!(warns.iter().any(|w| w.contains("maxChars")), "Expected maxChars warning in {:?}", warns);
        let qstats = w1_res["queryStats"].as_array().unwrap();
        let st_common = qstats.iter().find(|s| s["query"] == "FREQ_TOKEN_2026").unwrap();
        let st_rare = qstats.iter().find(|s| s["query"] == "RARE_TOKEN_7731").unwrap();
        assert_eq!(st_common["matched"], 36);
        assert!(st_common["returned"].as_u64().unwrap() < 36);
        assert_eq!(st_rare["matched"], 1);
        assert_eq!(st_rare["returned"], 1);
    }
}
