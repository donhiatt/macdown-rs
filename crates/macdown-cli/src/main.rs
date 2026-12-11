//! `macdown-rs [FILE|URL]...` — opens files in the MacDown-rs app.
//!
//! The app itself reuses a running window (single instance), so this only
//! has to find and start it, then return immediately.

use clap::Parser;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

#[derive(Parser)]
#[command(name = "macdown-rs", version, about = "Open Markdown files in MacDown-rs")]
struct Cli {
    /// Files to open (created on save if they don't exist), or
    /// x-macdown://open?url=file:///path&line=N&column=N URLs.
    files: Vec<String>,
}

/// Where the app binary is expected: next to this executable.
fn app_beside(exe: &Path) -> PathBuf {
    let name = if cfg!(windows) { "macdown-rs-app.exe" } else { "macdown-rs-app" };
    exe.with_file_name(name)
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    // Resolve symlinks (e.g. /usr/local/bin/macdown-rs -> the .app) so the app is
    // found next to the real executable.
    let exe = std::env::current_exe().and_then(|p| p.canonicalize()).unwrap_or_default();
    let beside = app_beside(&exe);
    // Fall back to PATH so a packaged install with both on PATH works.
    let program = if beside.exists() { beside } else { PathBuf::from("macdown-rs-app") };

    match Command::new(&program).args(&cli.files).spawn() {
        Ok(_) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("macdown-rs: couldn't start {}: {e}", program.display());
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_is_found_beside_the_cli() {
        let p = app_beside(Path::new("/opt/macdown/bin/macdown"));
        assert_eq!(p.parent(), Some(Path::new("/opt/macdown/bin")));
        assert!(p.file_name().unwrap().to_string_lossy().starts_with("macdown-rs-app"));
    }
}
