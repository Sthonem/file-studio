pub mod archive_ops;
pub mod cleaner;
pub mod disk_xray;
pub mod explorer;
pub mod fs_utils;
pub mod mcp_server;
pub mod preview;
pub mod search;
pub mod system_ops;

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
        assert_eq!(list_full["result"]["tools"].as_array().unwrap().len(), 12);

        let list_ro = mcp_server::handle_mcp_request(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/list","params":{}}"#,
            &cfg_ro,
        )
        .unwrap();
        assert_eq!(list_ro["result"]["tools"].as_array().unwrap().len(), 10);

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
        assert_eq!(ro.tool_count, 10);
        assert!(ro.args.contains(&"--mcp".to_string()));
        assert!(ro.args.contains(&"--read-only".to_string()));
        assert!(ro.args.contains(&"--allowed-roots".to_string()));
        let parsed: serde_json::Value = serde_json::from_str(&ro.json_snippet).unwrap();
        assert!(parsed["mcpServers"]["file-studio"]["command"].is_string());

        let rw = mcp_server::get_mcp_config_snippet(false, Vec::new()).unwrap();
        assert!(!rw.read_only);
        assert_eq!(rw.tool_count, 12);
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
            use_regex: false,
            case_sensitive: false,
            extensions: Vec::new(),
            min_size: None,
            max_size: None,
            modified_days: None,
            include_hidden: false,
            max_results: Some(50),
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
}
