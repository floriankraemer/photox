//! Embeds build info and (on Windows) the exe icon.

use std::env;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Civil date (UTC) from Unix seconds (Howard Hinnant's algorithm).
fn iso_date(secs: i64) -> String {
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Build identity: CI passes `PX_GIT_HASH` / `PX_BUILD_DATE`; local builds fall back to git and the clock.
fn build_info() {
    for var in ["PX_GIT_HASH", "PX_BUILD_DATE", "SOURCE_DATE_EPOCH"] {
        println!("cargo:rerun-if-env-changed={var}");
    }
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    println!("cargo:rerun-if-changed=../../.git/index");
    let set = |k: &str| env::var(k).ok().filter(|v| !v.is_empty());

    let hash = set("PX_GIT_HASH").unwrap_or_else(|| {
        let Some(hash) = git(&["rev-parse", "--short=12", "HEAD"]) else {
            return "unknown".into();
        };
        let dirty = git(&["status", "--porcelain"]).is_some_and(|s| !s.is_empty());
        if dirty { format!("{hash}-dirty") } else { hash }
    });
    let date = set("PX_BUILD_DATE").unwrap_or_else(|| {
        let secs = set("SOURCE_DATE_EPOCH")
            .and_then(|s| s.parse().ok())
            .unwrap_or_else(|| {
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs() as i64)
            });
        iso_date(secs)
    });
    println!("cargo:rustc-env=PX_GIT_HASH={hash}");
    println!("cargo:rustc-env=PX_BUILD_DATE={date}");
}

/// Gives the Windows executable the app icon shown by Explorer and the taskbar.
fn windows_icon() {
    let ico = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/icon.ico");
    println!("cargo:rerun-if-changed={ico}");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon(ico)
            .compile()
            .expect("compile Windows icon resource");
    }
}

fn main() {
    build_info();
    windows_icon();
}
