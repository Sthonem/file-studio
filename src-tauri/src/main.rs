#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args().any(|a| a == "--mcp") {
        file_studio_lib::mcp_server::run_stdio_mcp_server();
        return;
    }
    file_studio_lib::run()
}
