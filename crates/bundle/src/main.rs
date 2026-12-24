//! Builds the app to install: the window, the `muxboard` program it needs beside it, and the licences
//! of what is in them. The result is in `target/bundle`.
//!
//!     cargo run -p bundle                 an installer on Windows, muxboard.app on a Mac
//!     cargo run -p bundle -- --programs   just the two programs, in target/release
//!     cargo run -p bundle -- --dmg        a disk image for every Mac

mod notices;

use std::env::consts::EXE_SUFFIX;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const PROGRAMS: [&str; 2] = ["muxboard-app", "muxboard"];
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What makes the Windows installer, from the people behind Tauri, who keep a copy of each version.
const NSIS: &str = "https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.13/nsis-3.13.zip";
const NSIS_SHA1: &str = "db14f8af2ea346b786c6ae19343f61aaf5e09b8e";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|arg| arg == name);
    std::env::set_current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))?;
    let about: serde_json::Value = serde_json::from_str(&said(cargo().args(["metadata", "--format-version", "1", "--no-deps"]))?)?;
    let target = PathBuf::from(about["target_directory"].as_str().ok_or("cargo does not name its target folder")?);

    let mac = cfg!(target_os = "macos");
    let halves: &[&str] = if mac && has("--dmg") { &["aarch64-apple-darwin", "x86_64-apple-darwin"] } else { &[] };
    let build = |more: &[&str]| run(cargo().args(["build", "--release", "-p", "muxboard", "-p", "muxboard-window"]).args(more));
    if halves.is_empty() {
        build(&[])?;
    }
    for half in halves {
        build(&["--target", half])?;
    }
    if has("--programs") {
        return Ok(());
    }

    let out = target.join("bundle");
    let files = out.join("files");
    let _ = fs::remove_dir_all(&files);
    fs::create_dir_all(&files)?;
    for name in PROGRAMS.map(|name| format!("{name}{EXE_SUFFIX}")) {
        if halves.is_empty() {
            fs::copy(target.join("release").join(&name), files.join(&name))?;
        } else {
            let built = halves.iter().map(|half| target.join(half).join("release").join(&name));
            run(Command::new("lipo").arg("-create").arg("-output").arg(files.join(&name)).args(built))?;
        }
    }
    fs::write(files.join("THIRD-PARTY-NOTICES.txt"), notices::collect(halves)?)?;

    let made = if cfg!(windows) {
        installer(&target, &out, &files)?
    } else if mac {
        let app = app(&out, &files)?;
        if has("--dmg") { disk_image(&out, &app)? } else { app }
    } else {
        files
    };
    println!("Made {}", made.display());
    Ok(())
}

pub fn cargo() -> Command {
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

fn run(command: &mut Command) -> Result<()> {
    let ended = command.status().map_err(|why| format!("{command:?}: {why}"))?;
    if ended.success() { Ok(()) } else { Err(format!("{command:?} failed").into()) }
}

/// Runs a program and returns what it prints.
pub fn said(command: &mut Command) -> Result<String> {
    let done = command.output().map_err(|why| format!("{command:?}: {why}"))?;
    if !done.status.success() {
        return Err(format!("{command:?} failed: {}", String::from_utf8_lossy(&done.stderr)).into());
    }
    Ok(String::from_utf8(done.stdout)?)
}

// ---------- Windows ----------

fn installer(target: &Path, out: &Path, files: &Path) -> Result<PathBuf> {
    let made = out.join(format!("muxboard_{VERSION}_x64-setup.exe"));
    // MB_NAME makes one that keeps apart from an installed muxboard, for trying it out.
    let name = std::env::var("MB_NAME").unwrap_or_else(|_| "muxboard".into());
    let own = Path::new(env!("CARGO_MANIFEST_DIR"));
    run(Command::new(makensis(target)?)
        .args(["/V2", "/INPUTCHARSET", "UTF8", &format!("/DNAME={name}"), &format!("/DVERSION={VERSION}")])
        .arg(format!("/DFILES={}", files.display()))
        .arg(format!("/DICON={}", own.join("icon.ico").display()))
        .arg(format!("/DOUT={}", made.display()))
        .arg(own.join("windows.nsi")))?;
    Ok(made)
}

/// The tool that makes installers. It comes with the source download, and else it is fetched once.
fn makensis(target: &Path) -> Result<PathBuf> {
    if let Some(own) = std::env::var_os("MAKENSIS") {
        return Ok(own.into());
    }
    let tools = target.join("tools");
    let tool = tools.join("nsis-3.13").join("makensis.exe");
    if tool.is_file() {
        return Ok(tool);
    }
    fs::create_dir_all(&tools)?;
    let zip = tools.join("nsis.zip");
    println!("Getting NSIS, which makes the installer, from {NSIS}");
    run(Command::new("curl.exe").args(["--proto", "=https", "-fsSL", "-o"]).arg(&zip).arg(NSIS))?;
    let sum = said(Command::new("certutil.exe").arg("-hashfile").arg(&zip).arg("SHA1"))?;
    if !sum.lines().any(|line| line.trim().replace(' ', "").eq_ignore_ascii_case(NSIS_SHA1)) {
        fs::remove_file(&zip)?;
        return Err("the download of NSIS is not what it should be".into());
    }
    run(Command::new("tar.exe").arg("-xf").arg(&zip).arg("-C").arg(&tools))?;
    fs::remove_file(&zip)?;
    Ok(tool)
}

// ---------- Mac ----------

fn app(out: &Path, files: &Path) -> Result<PathBuf> {
    let app = out.join("muxboard.app");
    let _ = fs::remove_dir_all(&app);
    let (programs, resources) = (app.join("Contents/MacOS"), app.join("Contents/Resources"));
    fs::create_dir_all(&programs)?;
    fs::create_dir_all(&resources)?;
    for name in PROGRAMS {
        fs::copy(files.join(name), programs.join(name))?;
    }
    fs::copy(files.join("THIRD-PARTY-NOTICES.txt"), resources.join("THIRD-PARTY-NOTICES.txt"))?;
    fs::write(resources.join("icon.icns"), include_bytes!("../icon.icns"))?;
    fs::write(app.join("Contents/Info.plist"), include_str!("../Info.plist").replace("VERSION", VERSION))?;
    // Signed by nobody in particular, which an app needs to run at all on Apple silicon. From the
    // inside to the outside.
    for part in [programs.join("muxboard"), app.clone()] {
        run(Command::new("codesign").args(["--force", "--sign", "-"]).arg(part))?;
    }
    Ok(app)
}

fn disk_image(out: &Path, app: &Path) -> Result<PathBuf> {
    let inside = out.join("disk");
    let _ = fs::remove_dir_all(&inside);
    fs::create_dir_all(&inside)?;
    run(Command::new("ditto").arg(app).arg(inside.join("muxboard.app")))?;
    run(Command::new("ln").args(["-s", "/Applications"]).arg(inside.join("Applications")))?;
    let made = out.join(format!("muxboard_{VERSION}_universal.dmg"));
    run(Command::new("hdiutil").args(["create", "-quiet", "-ov", "-format", "UDZO", "-volname", "muxboard", "-srcfolder"]).arg(&inside).arg(&made))?;
    Ok(made)
}
