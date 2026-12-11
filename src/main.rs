#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod builder;
mod detect;
mod dml;
mod ffmpeg;
mod gui;
mod imgconv;
mod overlay;

use builder::{build_tdp_kpf, verify_kpf, BuildConfig, BuildOptions};
use clap::Parser;
use detect::{detect_remaster_install, detect_tdp_install, inspect_remaster_dir, inspect_tdp_dir};
use ffmpeg::{download_ffmpeg, find_ffmpeg};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(
    name = "tdp-1998-converter",
    version,
    about = "Convert original 1998 Thief: The Dark Project into The Dark Project 1998 (tdp_1998.kpf) for Thief Remastered"
)]
struct Cli {
    /// Run headless CLI mode instead of opening the GUI
    #[arg(long)]
    cli: bool,

    /// Path to original 1998 Thief: The Dark Project installation directory
    #[arg(long)]
    tdp: Option<PathBuf>,

    /// Path to Thief: The Dark Project Remastered directory
    #[arg(long)]
    remaster: Option<PathBuf>,

    /// Explicit output .kpf path (defaults to <remaster>/fms/tdp_1998.kpf)
    #[arg(long)]
    output: Option<PathBuf>,

    /// Path to ffmpeg binary
    #[arg(long)]
    ffmpeg: Option<PathBuf>,

    /// Automatically download static ffmpeg if missing
    #[arg(long)]
    download_ffmpeg: bool,

    /// Convert all 20 original AVI cutscenes instead of only the 5 OG-distinct videos
    #[arg(long)]
    all_movies: bool,

    /// Skip .avi -> .webm movie conversion
    #[arg(long)]
    skip_movies: bool,

    /// Disable GOG/TFix patch layer inclusion
    #[arg(long)]
    no_tfix: bool,

    /// Keep old 1998 fonts, menus, strings, and book layouts instead of Tier 1 Remaster unshadowing
    #[arg(long)]
    no_tier1: bool,

    /// Keep old 1998 shared meshes/models instead of Tier 2 Remaster unshadowing
    #[arg(long)]
    no_tier2: bool,

    /// Disable Tier 3 authoring junk and exact duplicate stripping
    #[arg(long)]
    no_tier3: bool,

    /// Verify an existing .kpf archive and exit
    #[arg(long, value_name = "KPF_PATH")]
    verify_only: Option<PathBuf>,
}

fn attach_parent_console_if_windows() {
    #[cfg(windows)]
    {
        extern "system" {
            fn AttachConsole(dwProcessId: u32) -> i32;
        }
        unsafe {
            let _ = AttachConsole(0xFFFF_FFFF);
        }
    }
}

fn run_cli(args: Cli) -> Result<(), String> {
    if let Some(kpf) = args.verify_only {
        let rep = verify_kpf(&kpf)?;
        println!(
            "Verify {}: entries={}, size={} B, missions={}, gold_missions={}, non_stored={}, dupes={}, avi={}, dds={}, osm={}, init.nut={}, bad_receptron={}, ++Receptron={}, nuts={}",
            kpf.display(),
            rep.total_entries,
            rep.total_bytes,
            rep.mission_count,
            rep.gold_mission_count,
            rep.non_stored_count,
            rep.duplicate_count,
            rep.avi_count,
            rep.dds_count,
            rep.osm_count,
            rep.has_init_nut,
            rep.bad_receptron_count,
            rep.plus_plus_receptron_count,
            rep.nut_count
        );
        if !rep.is_ok() {
            return Err("Archive failed invariant checks".into());
        }
        println!("Archive verification PASSED.");
        return Ok(());
    }

    let tdp_dir = args
        .tdp
        .or_else(detect_tdp_install)
        .ok_or_else(|| {
            "Could not auto-detect original Thief: The Dark Project directory; pass --tdp <DIR>"
                .to_string()
        })?;
    let tdp_info = inspect_tdp_dir(&tdp_dir);
    println!("Original TDP ({}): {}", tdp_dir.display(), tdp_info.status_text);
    if !tdp_info.valid {
        return Err(format!("Invalid original TDP folder: {}", tdp_dir.display()));
    }

    let rem_dir = args
        .remaster
        .or_else(detect_remaster_install)
        .ok_or_else(|| {
            "Could not auto-detect Thief Remastered directory; pass --remaster <DIR>".to_string()
        })?;
    let rem_info = inspect_remaster_dir(&rem_dir);
    println!("Remastered ({}): {}", rem_dir.display(), rem_info.status_text);
    if !rem_info.valid {
        return Err(format!("Invalid Remastered folder: {}", rem_dir.display()));
    }

    let mut ff = find_ffmpeg(args.ffmpeg.as_deref());
    if !args.skip_movies && ff.is_none() && args.download_ffmpeg {
        ff = Some(download_ffmpeg(|m| println!("{}", m))?);
    }
    if !args.skip_movies && ff.is_none() {
        return Err("ffmpeg not found; install ffmpeg, pass --ffmpeg <PATH>, pass --download-ffmpeg, or pass --skip-movies".into());
    }

    let output_kpf = args
        .output
        .unwrap_or_else(|| rem_dir.join("fms").join("tdp_1998.kpf"));

    let cfg = BuildConfig {
        tdp_dir,
        remaster_dir: rem_dir,
        output_kpf,
        ffmpeg_path: ff,
        options: BuildOptions {
            skip_movies: args.skip_movies,
            all_movies: args.all_movies,
            include_tfix: !args.no_tfix,
            unshadow_tier1: !args.no_tier1,
            unshadow_tier2: !args.no_tier2,
            clean_tier3: !args.no_tier3,
        },
    };

    let rep = build_tdp_kpf(&cfg, |frac, msg| {
        println!("[{:3}%] {}", (frac * 100.0) as u32, msg);
    })?;
    println!(
        "Conversion complete: {} entries, {} bytes, 0 errors.",
        rep.total_entries, rep.total_bytes
    );
    Ok(())
}

fn main() {
    let raw_args: Vec<String> = std::env::args().collect();
    if raw_args.len() <= 1 {
        if let Err(e) = gui::run_gui() {
            attach_parent_console_if_windows();
            eprintln!("{}", e);
            std::process::exit(1);
        }
    } else {
        attach_parent_console_if_windows();
        let args = Cli::parse();
        if let Err(e) = run_cli(args) {
            eprintln!("Error: {}", e);
            std::process::exit(1);
        }
    }
}
