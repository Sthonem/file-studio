use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn utc_yyyymmdd() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    // Howard Hinnant civil-from-days algorithm (pure stdlib UTC YYYYMMDD)
    let z = secs.div_euclid(86_400) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    format!("{:04}{:02}{:02}", year, m, d)
}

fn git_short_sha() -> String {
    let ok = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output();
    if let Ok(out) = ok {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return s;
            }
        }
    }
    "local".to_string()
}

fn main() {
    let pkg_ver = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "1.4.1".to_string());
    let yyyymmdd = utc_yyyymmdd();
    let sha = git_short_sha();
    let build_id = format!("{}+{}.{}", pkg_ver, yyyymmdd, sha);
    println!("cargo:rustc-env=FS_BUILD_ID={}", build_id);
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=../.git/HEAD");
    tauri_build::build();
}
