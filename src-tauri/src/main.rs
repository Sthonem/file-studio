#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--mcp") {
        file_studio_lib::mcp_server::run_stdio_mcp_server();
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--build-index") {
        let roots: Vec<String> = args
            .iter()
            .skip(pos + 1)
            .filter(|a| !a.starts_with("--"))
            .cloned()
            .collect();
        match file_studio_lib::search::build_search_index_cli(roots) {
            Ok(info) => {
                println!(
                    "{}",
                    serde_json::to_string(&info).unwrap_or_else(|_| "{}".to_string())
                );
                return;
            }
            Err(err) => {
                eprintln!("Hata: {}", err);
                std::process::exit(1);
            }
        }
    }
    file_studio_lib::run()
}
