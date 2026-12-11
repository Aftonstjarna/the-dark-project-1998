use crate::detect::{find_ci_path, GOLD_ONLY_MISSION_NUMS, TDP_MISSION_NUMS};
use crate::dml::{patch_dml_content, patch_missflag_str};
use crate::ffmpeg::{convert_movies_parallel, MovieJob};
use crate::imgconv::{dds_to_png, make_campaign_image_png};
use crate::overlay::{OVERLAY_META, OVERLAY_SCRIPTS};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub const OG_DISTINCT_MOVIES: &[&str] = &["b09", "b10", "credits", "death", "success"];

#[derive(Clone, Debug)]
pub struct BuildOptions {
    pub skip_movies: bool,
    pub all_movies: bool,
    pub include_tfix: bool,
    pub unshadow_tier1: bool,
    pub unshadow_tier2: bool,
    pub clean_tier3: bool,
}

impl Default for BuildOptions {
    fn default() -> Self {
        Self {
            skip_movies: false,
            all_movies: false,
            include_tfix: true,
            unshadow_tier1: true,
            unshadow_tier2: true,
            clean_tier3: true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct BuildConfig {
    pub tdp_dir: PathBuf,
    pub remaster_dir: PathBuf,
    pub output_kpf: PathBuf,
    pub ffmpeg_path: Option<PathBuf>,
    pub options: BuildOptions,
}

#[derive(Clone, Debug, Default)]
pub struct VerificationReport {
    pub total_entries: usize,
    pub total_bytes: u64,
    pub non_stored_count: usize,
    pub duplicate_count: usize,
    pub avi_count: usize,
    pub dds_count: usize,
    pub osm_count: usize,
    pub has_init_nut: bool,
    pub bad_receptron_count: usize,
    pub plus_plus_receptron_count: usize,
    pub nut_count: usize,
    pub mission_count: usize,
    pub gold_mission_count: usize,
    pub has_dark_gam: bool,
    pub has_campaigninfo: bool,
    pub has_fm_cfg: bool,
    pub has_missflag: bool,
}

impl VerificationReport {
    pub fn is_ok(&self) -> bool {
        self.total_entries > 0
            && self.non_stored_count == 0
            && self.duplicate_count == 0
            && self.avi_count == 0
            && self.dds_count == 0
            && self.osm_count == 0
            && !self.has_init_nut
            && self.bad_receptron_count == 0
            && self.mission_count == TDP_MISSION_NUMS.len()
            && self.gold_mission_count == 0
            && self.has_dark_gam
            && self.has_campaigninfo
            && self.has_fm_cfg
            && self.has_missflag
            && self.nut_count >= OVERLAY_SCRIPTS.len()
    }
}

enum SourceEntry {
    Disk(PathBuf),
    ZipIdx {
        zip_path: PathBuf,
        idx: usize,
        size: u64,
        crc: u32,
    },
    Memory(Vec<u8>),
}

impl SourceEntry {
    fn read_bytes(&self, opened_zips: &mut HashMap<PathBuf, ZipArchive<File>>) -> Result<Vec<u8>, String> {
        match self {
            SourceEntry::Disk(p) => fs::read(p).map_err(|e| format!("Read {}: {}", p.display(), e)),
            SourceEntry::ZipIdx { zip_path, idx, .. } => {
                if !opened_zips.contains_key(zip_path) {
                    let f = File::open(zip_path).map_err(|e| format!("Open {}: {}", zip_path.display(), e))?;
                    let za = ZipArchive::new(f).map_err(|e| format!("Zip {}: {}", zip_path.display(), e))?;
                    opened_zips.insert(zip_path.clone(), za);
                }
                let za = opened_zips.get_mut(zip_path).unwrap();
                let mut entry = za.by_index(*idx).map_err(|e| e.to_string())?;
                let mut buf = Vec::with_capacity(entry.size() as usize);
                entry.read_to_end(&mut buf).map_err(|e| e.to_string())?;
                Ok(buf)
            }
            SourceEntry::Memory(b) => Ok(b.clone()),
        }
    }

    fn size_and_crc(&self) -> Result<(u64, u32), String> {
        match self {
            SourceEntry::ZipIdx { size, crc, .. } => Ok((*size, *crc)),
            SourceEntry::Disk(p) => {
                let f = File::open(p).map_err(|e| e.to_string())?;
                let meta = f.metadata().map_err(|e| e.to_string())?;
                let mut reader = std::io::BufReader::new(f);
                let mut h = crc32fast::Hasher::new();
                let mut buf = [0u8; 65536];
                loop {
                    let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
                    if n == 0 {
                        break;
                    }
                    h.update(&buf[..n]);
                }
                Ok((meta.len(), h.finalize()))
            }
            SourceEntry::Memory(b) => {
                let mut h = crc32fast::Hasher::new();
                h.update(b);
                Ok((b.len() as u64, h.finalize()))
            }
        }
    }
}

struct StagedEntry {
    canon_path: String,
    src: SourceEntry,
}

/// Maps a Thief .crf filename stem to its archive VFS subdirectory prefix.
pub fn crf_prefix(crf_stem_lower: &str) -> Option<&'static str> {
    match crf_stem_lower {
        "bitmap" => Some("bitmap/"),
        "books" => Some("books/"),
        "camera" => Some("camera/"),
        "default" => Some("default/"),
        "editor" => Some("editor/"),
        "fam" => Some("fam/"),
        "intrface" => Some("intrface/"),
        "mesh" => Some("mesh/"),
        "motions" => Some("motions/"),
        "obj" => Some("obj/"),
        "pal" => Some("pal/"),
        "snd" | "snd2" => Some("snd/"),
        "song" => Some("song/"),
        "strings" => Some("strings/"),
        _ => None,
    }
}

fn load_kpf_catalog(path: Option<PathBuf>) -> HashMap<String, (u64, u32)> {
    let mut map = HashMap::new();
    let Some(p) = path else {
        return map;
    };
    let Ok(f) = File::open(&p) else {
        return map;
    };
    let Ok(mut za) = ZipArchive::new(f) else {
        return map;
    };
    for i in 0..za.len() {
        if let Ok(e) = za.by_index_raw(i) {
            if !e.is_dir() {
                let norm = e.name().replace('\\', "/").to_ascii_lowercase();
                map.insert(norm, (e.size(), e.crc32()));
            }
        }
    }
    map
}

fn add_zip_or_crf(
    archive_path: &Path,
    forced_prefix: Option<&str>,
    entries: &mut BTreeMap<String, StagedEntry>,
) -> Result<(), String> {
    let f = File::open(archive_path).map_err(|e| format!("Open {}: {}", archive_path.display(), e))?;
    let mut za = ZipArchive::new(f).map_err(|e| format!("Open zip {}: {}", archive_path.display(), e))?;
    for i in 0..za.len() {
        let e = za.by_index_raw(i).map_err(|e| e.to_string())?;
        if e.is_dir() {
            continue;
        }
        let raw_name = e.name().replace('\\', "/");
        let rel = raw_name.trim_start_matches('/');
        if rel.is_empty() {
            continue;
        }
        let rel_low = rel.to_ascii_lowercase();
        let canon = match forced_prefix {
            Some(pfx) if !rel_low.starts_with(pfx) => format!("{}{}", pfx, rel),
            _ => rel.to_string(),
        };
        let key = canon.to_ascii_lowercase();
        entries.insert(
            key,
            StagedEntry {
                canon_path: canon,
                src: SourceEntry::ZipIdx {
                    zip_path: archive_path.to_path_buf(),
                    idx: i,
                    size: e.size(),
                    crc: e.crc32(),
                },
            },
        );
    }
    Ok(())
}

fn add_loose_dir(
    dir_path: &Path,
    vfs_prefix: &str,
    entries: &mut BTreeMap<String, StagedEntry>,
) {
    for dent in WalkDir::new(dir_path).into_iter().flatten() {
        if !dent.file_type().is_file() {
            continue;
        }
        let Ok(rel) = dent.path().strip_prefix(dir_path) else {
            continue;
        };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        let canon = if vfs_prefix.is_empty() {
            rel_str
        } else {
            format!("{}/{}", vfs_prefix.trim_end_matches('/'), rel_str)
        };
        let key = canon.to_ascii_lowercase();
        entries.insert(
            key,
            StagedEntry {
                canon_path: canon,
                src: SourceEntry::Disk(dent.path().to_path_buf()),
            },
        );
    }
}

fn is_authoring_junk(low: &str) -> bool {
    let junk_exts = [
        ".jbf", ".psd", ".bat", ".1", ".foparchn", ".rc", ".lst", ".ind", ".map", ".mjo",
    ];
    if junk_exts.iter().any(|ext| low.ends_with(ext)) {
        return true;
    }
    let junk_paths = [
        "mesh/monolog.txt",
        "mesh/meshbld.log",
        "fam/core/readme",
        "motions/pkzip25",
    ];
    if junk_paths.contains(&low) {
        return true;
    }
    low.starts_with("editor/") || low.starts_with("default/") || low.starts_with("snd/testvoic/")
}

fn is_rtg_source_mesh(
    low: &str,
    src: &SourceEntry,
    opened_zips: &mut HashMap<PathBuf, ZipArchive<File>>,
) -> bool {
    if !low.starts_with("mesh/") {
        return false;
    }
    let fname = low.rsplit('/').next().unwrap_or("");
    if fname.contains('.') {
        return false;
    }
    if let Ok(bytes) = src.read_bytes(opened_zips) {
        return bytes.starts_with(b"HEADER_TITLE Alias|Wavefront");
    }
    false
}

/// Returns true only for official OG TDP campaign DML patches (missions 1..7, 9..14 and gamesys/dbmods),
/// excluding Thief Gold missions (15..18) and unrelated FM DMLs.
pub fn is_official_tdp_dml(low: &str) -> bool {
    if low == "dark.gam.dml" || low == "miss_all.dml" {
        return true;
    }
    if let Some(rest) = low.strip_prefix("miss").and_then(|s| s.strip_suffix(".mis.dml")) {
        if let Ok(n) = rest.parse::<u32>() {
            return TDP_MISSION_NUMS.contains(&n);
        }
    }
    if let Some(sub) = low.strip_prefix("dbmods/") {
        if !sub.contains('/') && sub.ends_with(".dml") {
            return !sub.contains("t2") && !sub.contains("gold");
        }
        if sub.starts_with("dark.gam/") && sub.ends_with(".dml") {
            return true;
        }
        if let Some((dir, _file)) = sub.split_once('/') {
            if let Some(rest) = dir.strip_prefix("miss").and_then(|s| s.strip_suffix(".mis")) {
                if let Ok(n) = rest.parse::<u32>() {
                    return TDP_MISSION_NUMS.contains(&n);
                }
            }
        }
    }
    false
}

struct RemasterCatalogs {
    thief: HashMap<String, (u64, u32)>,
    thiefee: HashMap<String, (u64, u32)>,
    mods_thiefee: HashMap<String, (u64, u32)>,
}

impl RemasterCatalogs {
    fn load(remaster_dir: &Path) -> Self {
        Self {
            thief: load_kpf_catalog(find_ci_path(remaster_dir, &["thief.kpf"])),
            thiefee: load_kpf_catalog(find_ci_path(remaster_dir, &["thiefee.kpf"])),
            mods_thiefee: load_kpf_catalog(find_ci_path(remaster_dir, &["mods", "thiefee.kpf"])),
        }
    }
}

fn stage_memory(entries: &mut BTreeMap<String, StagedEntry>, canon_path: impl Into<String>, bytes: Vec<u8>) {
    let canon_path = canon_path.into();
    entries.insert(
        canon_path.to_ascii_lowercase(),
        StagedEntry {
            canon_path,
            src: SourceEntry::Memory(bytes),
        },
    );
}

fn stage_disk(entries: &mut BTreeMap<String, StagedEntry>, canon_path: impl Into<String>, path: PathBuf) {
    let canon_path = canon_path.into();
    entries.insert(
        canon_path.to_ascii_lowercase(),
        StagedEntry {
            canon_path,
            src: SourceEntry::Disk(path),
        },
    );
}

fn is_ext_ci(path: &Path, ext: &str) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn is_protected_campaign_file(low: &str) -> bool {
    low.ends_with(".dml")
        || low.ends_with(".mis")
        || low.ends_with(".gam")
        || low == "motiondb.bin"
        || low == "strings/missflag.str"
        || low == "strings/english/titles.str"
}

fn is_tier1_menu_art(low: &str) -> bool {
    low == "intrface/main.pcx"
        || low.starts_with("intrface/maina_")
        || low.starts_with("intrface/mainb_")
        || low.starts_with("intrface/mainc_")
        || low.starts_with("intrface/english/main_")
}

fn is_tier1_superseded_string(low: &str) -> bool {
    matches!(
        low,
        "strings/playcmd.str"
            | "strings/english/misctext.str"
            | "strings/english/playhint.str"
            | "strings/english/objnames.str"
    )
}

#[derive(Copy, Clone)]
enum DropTier {
    Always,
    Tier1,
    Tier2,
    Tier3,
}

impl DropTier {
    fn is_enabled(self, opts: &BuildOptions) -> bool {
        match self {
            DropTier::Always => true,
            DropTier::Tier1 => opts.unshadow_tier1,
            DropTier::Tier2 => opts.unshadow_tier2,
            DropTier::Tier3 => opts.clean_tier3,
        }
    }
}

type DropPredicate =
    fn(&str, &SourceEntry, &RemasterCatalogs, &mut HashMap<PathBuf, ZipArchive<File>>) -> bool;

struct DropRule {
    tier: DropTier,
    matches: DropPredicate,
}

fn drop_always_unsupported(
    low: &str,
    _src: &SourceEntry,
    _cats: &RemasterCatalogs,
    _opened_zips: &mut HashMap<PathBuf, ZipArchive<File>>,
) -> bool {
    low.ends_with(".osm")
        || low.ends_with(".dll")
        || low.ends_with(".exe")
        || low == "sq_scripts/init.nut"
        || low.ends_with(".avi")
}

fn drop_tier3_junk_or_rtg(
    low: &str,
    src: &SourceEntry,
    _cats: &RemasterCatalogs,
    opened_zips: &mut HashMap<PathBuf, ZipArchive<File>>,
) -> bool {
    is_authoring_junk(low) || is_rtg_source_mesh(low, src, opened_zips)
}

fn drop_tier3_remaster_duplicate(
    low: &str,
    src: &SourceEntry,
    cats: &RemasterCatalogs,
    _opened_zips: &mut HashMap<PathBuf, ZipArchive<File>>,
) -> bool {
    if is_protected_campaign_file(low) {
        return false;
    }
    let Ok((sz, crc)) = src.size_and_crc() else {
        return false;
    };
    cats.thief.get(low) == Some(&(sz, crc)) || cats.mods_thiefee.get(low) == Some(&(sz, crc))
}

fn drop_tier1_font(
    low: &str,
    _src: &SourceEntry,
    cats: &RemasterCatalogs,
    _opened_zips: &mut HashMap<PathBuf, ZipArchive<File>>,
) -> bool {
    low.ends_with(".fon") && cats.thiefee.contains_key(low)
}

fn drop_tier1_ui_str(
    low: &str,
    _src: &SourceEntry,
    cats: &RemasterCatalogs,
    _opened_zips: &mut HashMap<PathBuf, ZipArchive<File>>,
) -> bool {
    low.starts_with("intrface/")
        && low.ends_with(".str")
        && !low.contains("/miss")
        && cats.thiefee.contains_key(low)
}

fn drop_tier1_book_layout(
    low: &str,
    _src: &SourceEntry,
    cats: &RemasterCatalogs,
    _opened_zips: &mut HashMap<PathBuf, ZipArchive<File>>,
) -> bool {
    low.starts_with("books/") && low.ends_with("/bookr.bin") && cats.mods_thiefee.contains_key(low)
}

fn drop_tier1_menu_and_strings(
    low: &str,
    _src: &SourceEntry,
    _cats: &RemasterCatalogs,
    _opened_zips: &mut HashMap<PathBuf, ZipArchive<File>>,
) -> bool {
    is_tier1_menu_art(low) || is_tier1_superseded_string(low)
}

fn drop_tier2_hd_model(
    low: &str,
    _src: &SourceEntry,
    cats: &RemasterCatalogs,
    _opened_zips: &mut HashMap<PathBuf, ZipArchive<File>>,
) -> bool {
    (low.starts_with("mesh/") || (low.starts_with("obj/") && low.ends_with(".bin")))
        && cats.mods_thiefee.contains_key(low)
}

static DROP_RULES: &[DropRule] = &[
    DropRule { tier: DropTier::Always, matches: drop_always_unsupported },
    DropRule { tier: DropTier::Tier3, matches: drop_tier3_junk_or_rtg },
    DropRule { tier: DropTier::Tier3, matches: drop_tier3_remaster_duplicate },
    DropRule { tier: DropTier::Tier1, matches: drop_tier1_font },
    DropRule { tier: DropTier::Tier1, matches: drop_tier1_ui_str },
    DropRule { tier: DropTier::Tier1, matches: drop_tier1_book_layout },
    DropRule { tier: DropTier::Tier1, matches: drop_tier1_menu_and_strings },
    DropRule { tier: DropTier::Tier2, matches: drop_tier2_hd_model },
];

fn should_drop_entry(
    low: &str,
    src: &SourceEntry,
    opts: &BuildOptions,
    cats: &RemasterCatalogs,
    opened_zips: &mut HashMap<PathBuf, ZipArchive<File>>,
) -> bool {
    DROP_RULES
        .iter()
        .any(|rule| rule.tier.is_enabled(opts) && (rule.matches)(low, src, cats, opened_zips))
}

fn stage_base_assets(
    tdp_dir: &Path,
    entries: &mut BTreeMap<String, StagedEntry>,
) -> Result<(), String> {
    if let Some(res_dir) = find_ci_path(tdp_dir, &["res"]) {
        let mut crfs: Vec<PathBuf> = fs::read_dir(&res_dir)
            .map_err(|e| e.to_string())?
            .flatten()
            .map(|d| d.path())
            .filter(|p| is_ext_ci(p, "crf"))
            .collect();
        crfs.sort_by_key(|p| {
            p.file_stem()
                .and_then(|x| x.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
        });
        for crf in crfs {
            let stem = crf
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            add_zip_or_crf(&crf, crf_prefix(&stem), entries)?;
        }
    }

    for dir_name in [
        "bitmap", "books", "camera", "fam", "intrface", "mesh", "motions", "obj", "pal", "snd",
        "song", "strings",
    ] {
        if let Some(d) = find_ci_path(tdp_dir, &[dir_name]).filter(|p| p.is_dir()) {
            add_loose_dir(&d, dir_name, entries);
        }
    }

    for root_file in ["dark.gam", "motiondb.bin"] {
        if let Some(p) = find_ci_path(tdp_dir, &[root_file]) {
            stage_disk(entries, root_file, p);
        }
    }
    for &m in TDP_MISSION_NUMS {
        let mname = format!("miss{}.mis", m);
        if let Some(p) = find_ci_path(tdp_dir, &[&mname]) {
            stage_disk(entries, mname, p);
        }
    }
    Ok(())
}

fn stage_tfix_layers(tdp_dir: &Path, entries: &mut BTreeMap<String, StagedEntry>) -> Result<(), String> {
    if let Some(patches_dir) = find_ci_path(tdp_dir, &["patches"]).filter(|p| p.is_dir()) {
        let mut crfs: Vec<PathBuf> = fs::read_dir(&patches_dir)
            .map_err(|e| e.to_string())?
            .flatten()
            .map(|d| d.path())
            .filter(|p| is_ext_ci(p, "crf"))
            .collect();
        crfs.sort();
        for crf in crfs {
            let stem = crf
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if stem == "intrface" {
                continue;
            }
            add_zip_or_crf(&crf, crf_prefix(&stem), entries)?;
        }
    }

    for dir_name in ["dbmods", "subtitles"] {
        if let Some(d) = find_ci_path(tdp_dir, &[dir_name]).filter(|p| p.is_dir()) {
            add_loose_dir(&d, dir_name, entries);
        }
    }

    if let Some(gamesys_dml) = find_ci_path(tdp_dir, &["osm", "gamesys.dml"]).filter(|p| p.is_file()) {
        stage_disk(entries, "dbmods/50_tfix_gamesys.dml", gamesys_dml);
    }

    if let Ok(rd) = fs::read_dir(tdp_dir) {
        for p in rd.flatten().map(|e| e.path()).filter(|p| p.is_file()) {
            let fname_opt = p
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| s.to_ascii_lowercase().ends_with(".dml"))
                .map(str::to_string);
            if let Some(fname) = fname_opt {
                stage_disk(entries, fname, p);
            }
        }
    }
    Ok(())
}

fn extract_logo_pcx(
    entries: &BTreeMap<String, StagedEntry>,
    opened_zips: &mut HashMap<PathBuf, ZipArchive<File>>,
) -> Option<Vec<u8>> {
    entries
        .get("intrface/english/main_1.pcx")
        .or_else(|| {
            entries
                .iter()
                .find(|(k, _)| k.starts_with("intrface/") && k.ends_with("/main_1.pcx"))
                .map(|(_, v)| v)
        })
        .and_then(|e| e.src.read_bytes(opened_zips).ok())
}

fn filter_and_transform_entries(
    entries: BTreeMap<String, StagedEntry>,
    opts: &BuildOptions,
    cats: &RemasterCatalogs,
    opened_zips: &mut HashMap<PathBuf, ZipArchive<File>>,
) -> Result<BTreeMap<String, StagedEntry>, String> {
    let mut filtered: BTreeMap<String, StagedEntry> = BTreeMap::new();

    for (low, item) in entries {
        if should_drop_entry(&low, &item.src, opts, cats, opened_zips) {
            continue;
        }
        if low.ends_with(".dds") {
            let raw = item.src.read_bytes(opened_zips)?;
            let png = dds_to_png(&raw)?;
            let new_canon = format!("{}.png", &item.canon_path[..item.canon_path.len() - 4]);
            stage_memory(&mut filtered, new_canon, png);
            continue;
        }
        if low.ends_with(".dml") {
            if is_official_tdp_dml(&low) {
                let raw = item.src.read_bytes(opened_zips)?;
                let patched = patch_dml_content(&low, &raw);
                stage_memory(&mut filtered, item.canon_path, patched);
            }
            continue;
        }
        if low == "strings/missflag.str" {
            let raw = item.src.read_bytes(opened_zips)?;
            let patched = patch_missflag_str(&raw);
            stage_memory(&mut filtered, item.canon_path, patched);
            continue;
        }
        filtered.insert(low, item);
    }

    Ok(filtered)
}

fn collect_movie_jobs(
    mov_dir: &Path,
    all_movies: bool,
    filtered: &mut BTreeMap<String, StagedEntry>,
) -> Result<Vec<MovieJob>, String> {
    let mut jobs = Vec::new();
    for p in fs::read_dir(mov_dir).map_err(|e| e.to_string())?.flatten().map(|d| d.path()) {
        if is_ext_ci(&p, "avi") {
            let stem = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if all_movies || OG_DISTINCT_MOVIES.contains(&stem.as_str()) {
                jobs.push(MovieJob {
                    stem_low: stem,
                    avi_path: p,
                });
            }
        } else if is_ext_ci(&p, "srt") {
            if let Some(fname) = p.file_name().and_then(|n| n.to_str()) {
                stage_disk(filtered, format!("movies/{}", fname.to_ascii_lowercase()), p);
            }
        }
    }
    Ok(jobs)
}

fn stage_movies<F: FnMut(f32, &str) + Send>(
    cfg: &BuildConfig,
    work_tmp_dir: &Path,
    filtered: &mut BTreeMap<String, StagedEntry>,
    on_progress: &mut F,
) -> Result<(), String> {
    let Some(mov_dir) = find_ci_path(&cfg.tdp_dir, &["movies"]) else {
        return Ok(());
    };
    if cfg.options.skip_movies {
        return Ok(());
    }

    let jobs = collect_movie_jobs(&mov_dir, cfg.options.all_movies, filtered)?;
    if jobs.is_empty() {
        return Ok(());
    }

    let ff = cfg.ffmpeg_path.as_deref().ok_or_else(|| {
        "ffmpeg is required to convert .avi cutscenes (or pass --skip-movies)".to_string()
    })?;
    on_progress(
        0.30,
        &format!("Converting {} AVI movies to VP9/Opus WEBM...", jobs.len()),
    );

    let cb_mtx = Mutex::new(on_progress);
    let movies_res = convert_movies_parallel(ff, jobs, work_tmp_dir, |done, tot, stem| {
        let frac = 0.30 + 0.40 * (done as f32 / tot.max(1) as f32);
        (cb_mtx.lock().unwrap())(frac, &format!("Converted movie {}/{}: {}.webm", done, tot, stem));
    })?;

    for mr in movies_res {
        stage_disk(filtered, mr.kpf_webm_path, mr.webm_disk_path);
    }
    Ok(())
}

fn stage_overlay_assets(
    logo_pcx_bytes: Option<&[u8]>,
    filtered: &mut BTreeMap<String, StagedEntry>,
) -> Result<(), String> {
    let camp_png = make_campaign_image_png(logo_pcx_bytes)?;
    stage_memory(filtered, "campaignimage.png", camp_png);

    for ov in OVERLAY_SCRIPTS.iter().chain(OVERLAY_META.iter()) {
        stage_memory(filtered, ov.kpf_path, ov.bytes.to_vec());
    }
    Ok(())
}

fn write_and_verify_kpf<F: FnMut(f32, &str)>(
    output_kpf: &Path,
    work_tmp_dir: &Path,
    filtered: BTreeMap<String, StagedEntry>,
    mut opened_zips: HashMap<PathBuf, ZipArchive<File>>,
    on_progress: &mut F,
) -> Result<VerificationReport, String> {
    on_progress(
        0.76,
        &format!("Packing {} entries (ZIP_STORED)...", filtered.len()),
    );
    if let Some(parent) = output_kpf.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp_kpf = output_kpf.with_extension("kpf.tmp");
    {
        let out_file =
            File::create(&tmp_kpf).map_err(|e| format!("Create {}: {}", tmp_kpf.display(), e))?;
        let mut zw = ZipWriter::new(out_file);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let tot = filtered.len();
        for (idx, (_, item)) in filtered.into_iter().enumerate() {
            let bytes = item.src.read_bytes(&mut opened_zips)?;
            zw.start_file(&item.canon_path, opts)
                .map_err(|e| e.to_string())?;
            zw.write_all(&bytes).map_err(|e| e.to_string())?;
            if idx % 200 == 0 || idx + 1 == tot {
                let frac = 0.76 + 0.19 * ((idx + 1) as f32 / tot.max(1) as f32);
                on_progress(frac, &format!("Packed {}/{} entries...", idx + 1, tot));
            }
        }
        zw.finish().map_err(|e| e.to_string())?;
    }
    drop(opened_zips);
    let _ = fs::remove_dir_all(work_tmp_dir);

    on_progress(0.96, "Verifying archive invariants...");
    let report = verify_kpf(&tmp_kpf)?;
    if !report.is_ok() {
        let _ = fs::remove_file(&tmp_kpf);
        return Err(format!("KPF verification failed: {:?}", report));
    }

    if output_kpf.exists() {
        fs::remove_file(output_kpf).map_err(|e| e.to_string())?;
    }
    fs::rename(&tmp_kpf, output_kpf).map_err(|e| format!("Rename kpf: {}", e))?;

    on_progress(
        1.0,
        &format!(
            "Done! Built {} ({} entries, {} bytes).",
            output_kpf.display(),
            report.total_entries,
            report.total_bytes
        ),
    );
    Ok(report)
}

pub fn build_tdp_kpf<F: FnMut(f32, &str) + Send>(
    cfg: &BuildConfig,
    mut on_progress: F,
) -> Result<VerificationReport, String> {
    on_progress(0.02, "Indexing Nightdive Remaster archives...");
    let cats = RemasterCatalogs::load(&cfg.remaster_dir);

    on_progress(0.08, "Collecting original Thief CRFs, missions, and patches...");
    let mut entries: BTreeMap<String, StagedEntry> = BTreeMap::new();
    stage_base_assets(&cfg.tdp_dir, &mut entries)?;
    if cfg.options.include_tfix {
        stage_tfix_layers(&cfg.tdp_dir, &mut entries)?;
    }

    on_progress(
        0.22,
        "Filtering, unshadowing Remaster assets, and patching DMLs...",
    );
    let mut opened_zips: HashMap<PathBuf, ZipArchive<File>> = HashMap::new();
    let logo_pcx_bytes = extract_logo_pcx(&entries, &mut opened_zips);
    let mut filtered =
        filter_and_transform_entries(entries, &cfg.options, &cats, &mut opened_zips)?;

    let work_tmp_dir = cfg
        .output_kpf
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(".tdp_1998_converter_work");
    let _ = fs::remove_dir_all(&work_tmp_dir);

    stage_movies(cfg, &work_tmp_dir, &mut filtered, &mut on_progress)?;

    on_progress(
        0.72,
        "Generating campaign badge and injecting Remastered compatibility metadata...",
    );
    stage_overlay_assets(logo_pcx_bytes.as_deref(), &mut filtered)?;

    write_and_verify_kpf(
        &cfg.output_kpf,
        &work_tmp_dir,
        filtered,
        opened_zips,
        &mut on_progress,
    )
}

fn scan_dml_lines(txt: &str, rep: &mut VerificationReport) {
    for line in txt.lines() {
        let s = line.trim();
        if s.starts_with("++Receptron") || s.starts_with("++StimSource") {
            rep.plus_plus_receptron_count += 1;
        } else if s.starts_with("+Receptron")
            || s.starts_with("-Receptron")
            || s.starts_with("Receptron")
            || s.starts_with("StimSource")
            || s.starts_with("+StimSource")
        {
            rep.bad_receptron_count += 1;
        }
    }
}

fn check_mission_entry(low: &str, rep: &mut VerificationReport) {
    let Some(rest) = low.strip_prefix("miss").and_then(|s| s.strip_suffix(".mis")) else {
        return;
    };
    let Ok(num) = rest.parse::<u32>() else {
        return;
    };
    if TDP_MISSION_NUMS.contains(&num) {
        rep.mission_count += 1;
    } else if GOLD_ONLY_MISSION_NUMS.contains(&num) || num == 18 {
        rep.gold_mission_count += 1;
    }
}

pub fn verify_kpf(kpf_path: &Path) -> Result<VerificationReport, String> {
    let f = File::open(kpf_path).map_err(|e| format!("Open {}: {}", kpf_path.display(), e))?;
    let total_bytes = f.metadata().map_err(|e| e.to_string())?.len();
    let mut za =
        ZipArchive::new(f).map_err(|e| format!("Invalid ZIP {}: {}", kpf_path.display(), e))?;

    let mut seen: HashSet<String> = HashSet::with_capacity(za.len());
    let mut rep = VerificationReport {
        total_bytes,
        ..Default::default()
    };

    for i in 0..za.len() {
        let mut entry = za
            .by_index(i)
            .map_err(|e| format!("Corrupt entry {}: {}", i, e))?;
        if entry.is_dir() {
            continue;
        }
        rep.total_entries += 1;
        if entry.compression() != CompressionMethod::Stored {
            rep.non_stored_count += 1;
        }
        let low = entry.name().to_ascii_lowercase();
        if !seen.insert(low.clone()) {
            rep.duplicate_count += 1;
        }
        if low.ends_with(".avi") {
            rep.avi_count += 1;
        }
        if low.ends_with(".dds") {
            rep.dds_count += 1;
        }
        if low.ends_with(".osm") {
            rep.osm_count += 1;
        }
        if low == "sq_scripts/init.nut" {
            rep.has_init_nut = true;
        }
        if low.starts_with("sq_scripts/") && low.ends_with(".nut") {
            rep.nut_count += 1;
        }
        if low == "dark.gam" {
            rep.has_dark_gam = true;
        }
        if low == "campaigninfo.json" {
            rep.has_campaigninfo = true;
        }
        if low == "fm.cfg" {
            rep.has_fm_cfg = true;
        }
        if low == "strings/missflag.str" {
            rep.has_missflag = true;
        }
        check_mission_entry(&low, &mut rep);
        if low.ends_with(".dml") {
            let mut txt = String::new();
            let _ = entry.read_to_string(&mut txt);
            scan_dml_lines(&txt, &mut rep);
        }
    }

    Ok(rep)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_official_tdp_dml_filters_gold_and_fm_patches() {
        assert!(is_official_tdp_dml("dark.gam.dml"));
        assert!(is_official_tdp_dml("miss_all.dml"));
        assert!(is_official_tdp_dml("miss1.mis.dml"));
        assert!(is_official_tdp_dml("miss14.mis.dml"));
        assert!(is_official_tdp_dml("dbmods/50_tfix_gamesys.dml"));
        assert!(is_official_tdp_dml("dbmods/consword_enable.dml"));
        assert!(is_official_tdp_dml("dbmods/miss7.mis/fix.dml"));

        assert!(!is_official_tdp_dml("miss15.mis.dml"));
        assert!(!is_official_tdp_dml("miss16.mis.dml"));
        assert!(!is_official_tdp_dml("miss17.mis.dml"));
        assert!(!is_official_tdp_dml("dbmods/miss15.mis/fix.dml"));
        assert!(!is_official_tdp_dml("fmdml/some_fm.dml"));
    }

    #[test]
    fn test_crf_prefix() {
        assert_eq!(crf_prefix("fam"), Some("fam/"));
        assert_eq!(crf_prefix("obj"), Some("obj/"));
        assert_eq!(crf_prefix("strings"), Some("strings/"));
        assert_eq!(crf_prefix("unknown"), None);
    }

    #[test]
    fn test_mock_end_to_end_build_and_verify() {
        let tmp = std::env::temp_dir().join("t1_tdp_converter_unit_test");
        let _ = fs::remove_dir_all(&tmp);
        let tdp = tmp.join("tdp");
        let rem = tmp.join("remaster");
        fs::create_dir_all(tdp.join("res")).unwrap();
        fs::create_dir_all(tdp.join("patches")).unwrap();
        fs::create_dir_all(tdp.join("osm")).unwrap();
        fs::create_dir_all(tdp.join("mods/gamepad")).unwrap();
        fs::create_dir_all(rem.join("fms")).unwrap();

        fs::write(tdp.join("dark.gam"), b"DARKGAM").unwrap();
        fs::write(tdp.join("motiondb.bin"), b"MOTIONDB").unwrap();
        for &m in TDP_MISSION_NUMS {
            fs::write(tdp.join(format!("miss{}.mis", m)), b"MIS").unwrap();
        }
        fs::write(tdp.join("gen.osm"), b"MZ32").unwrap();
        fs::write(tdp.join("mods/gamepad/gamepad.osm"), b"MZ32").unwrap();
        fs::write(
            tdp.join("osm/gamesys.dml"),
            b"DML1\r\n#script \"script-t1\"\r\n+MetaProp \"Garrett\" \"VictoryCheck_Script\"\r\n",
        )
        .unwrap();
        fs::write(
            tdp.join("miss1.mis.dml"),
            b"DML1\r\n+Receptron 341 SlashStim\r\n{\r\n}\r\n",
        )
        .unwrap();

        // res/strings.crf with missflag.str (kept/patched) + playcmd.str (Tier 1 dropped)
        {
            let f = File::create(tdp.join("res/strings.crf")).unwrap();
            let mut zw = ZipWriter::new(f);
            zw.start_file("missflag.str", SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"miss_14: \"no_loadout,cutscene,end\"\r\n")
                .unwrap();
            zw.start_file("playcmd.str", SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"ReadySword_command: \"inv_select sword\"\r\n")
                .unwrap();
            zw.finish().unwrap();
        }

        // patches/mesh.crf (kept) + patches/INTRFACE.CRF (skipped)
        {
            let f = File::create(tdp.join("patches/mesh.crf")).unwrap();
            let mut zw = ZipWriter::new(f);
            zw.start_file("armcn2.bin", SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"MESH").unwrap();
            zw.finish().unwrap();

            let fi = File::create(tdp.join("patches/INTRFACE.CRF")).unwrap();
            let mut zwi = ZipWriter::new(fi);
            zwi.start_file("F_SCRP12.FON", SimpleFileOptions::default())
                .unwrap();
            zwi.write_all(b"FON").unwrap();
            zwi.finish().unwrap();
        }

        // Minimal Remaster archives
        for rp in ["thief.kpf", "thiefee.kpf"] {
            let f = File::create(rem.join(rp)).unwrap();
            ZipWriter::new(f).finish().unwrap();
        }
        fs::write(rem.join("Thief1Remastered.exe"), b"MZ").unwrap();

        let out_kpf = rem.join("fms/tdp_1998.kpf");
        let cfg = BuildConfig {
            tdp_dir: tdp,
            remaster_dir: rem,
            output_kpf: out_kpf.clone(),
            ffmpeg_path: None,
            options: BuildOptions {
                skip_movies: true,
                ..BuildOptions::default()
            },
        };

        let rep = build_tdp_kpf(&cfg, |_, _| {}).expect("build_tdp_kpf");
        assert!(rep.is_ok());
        assert_eq!(rep.plus_plus_receptron_count, 1);
        assert_eq!(rep.mission_count, 13);

        let mut za = ZipArchive::new(File::open(&out_kpf).unwrap()).unwrap();
        let names: Vec<String> = (0..za.len())
            .map(|i| za.name_for_index(i).unwrap().to_string())
            .collect();
        assert!(names.iter().any(|n| n.eq_ignore_ascii_case("mesh/armcn2.bin")));
        assert!(names.iter().any(|n| n.eq_ignore_ascii_case("sq_scripts/T1_Compat.nut")));
        assert!(names.iter().any(|n| n.eq_ignore_ascii_case("dbmods/50_tfix_gamesys.dml")));
        assert!(!names.iter().any(|n| n.eq_ignore_ascii_case("strings/playcmd.str")));
        assert!(!names.iter().any(|n| n.eq_ignore_ascii_case("gen.osm")));
        assert!(!names.iter().any(|n| n.to_ascii_lowercase().contains("gamepad")));

        let mut missflag = String::new();
        za.by_name("strings/missflag.str")
            .unwrap()
            .read_to_string(&mut missflag)
            .unwrap();
        assert!(missflag.contains("no_loadout,cutscene,end,credits"));

        let mut fm_cfg = String::new();
        za.by_name("fm.cfg")
            .unwrap()
            .read_to_string(&mut fm_cfg)
            .unwrap();
        assert!(!fm_cfg.contains("starting_mission"));
        assert!(fm_cfg.contains("mission_map 1 2 3 4 5 6 7 9 10 11 12 13 14"));

        let _ = fs::remove_dir_all(&tmp);
    }
}
