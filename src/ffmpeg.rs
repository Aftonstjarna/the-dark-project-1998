use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
const FFMPEG_URL: &str =
    "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-lgpl.zip";

#[cfg(not(windows))]
const FFMPEG_URL: &str =
    "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-linux64-lgpl.tar.xz";

pub fn ffmpeg_binary_name() -> &'static str {
    if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    }
}

pub fn cached_ffmpeg_path() -> PathBuf {
    let base = crate::detect::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("tdp-1998-converter").join(ffmpeg_binary_name())
}

pub fn find_ffmpeg(override_path: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = override_path {
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let cand = dir.join(ffmpeg_binary_name());
            if cand.is_file() {
                return Some(cand);
            }
        }
    }

    let cached = cached_ffmpeg_path();
    if cached.is_file() {
        return Some(cached);
    }

    if let Some(base) = crate::detect::data_local_dir() {
        let shared_t2 = base
            .join("t2-re-impatient-installer")
            .join(ffmpeg_binary_name());
        if shared_t2.is_file() {
            return Some(shared_t2);
        }
    }

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join(ffmpeg_binary_name());
            if cand.is_file() {
                return Some(cand);
            }
        }
    }

    None
}

pub fn download_ffmpeg<F: FnMut(&str)>(mut log: F) -> Result<PathBuf, String> {
    let dest = cached_ffmpeg_path();
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed creating cache dir: {}", e))?;
    }

    log(&format!("Downloading static ffmpeg from {} ...", FFMPEG_URL));
    let resp = ureq::get(FFMPEG_URL)
        .call()
        .map_err(|e| format!("Failed to download ffmpeg: {}", e))?;

    let tmp_archive = dest.with_extension("download.tmp");
    {
        let mut reader = resp.into_reader();
        let mut out = File::create(&tmp_archive)
            .map_err(|e| format!("Failed creating temp download file: {}", e))?;
        std::io::copy(&mut reader, &mut out)
            .map_err(|e| format!("Error downloading ffmpeg archive: {}", e))?;
    }

    log("Extracting ffmpeg binary...");
    let res = extract_ffmpeg_archive(&tmp_archive, &dest);
    let _ = fs::remove_file(&tmp_archive);
    res?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dest, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("Failed setting +x on ffmpeg: {}", e))?;
    }

    log(&format!("ffmpeg ready at {}", dest.display()));
    Ok(dest)
}

#[cfg(windows)]
fn extract_ffmpeg_archive(archive_path: &Path, dest: &Path) -> Result<(), String> {
    let f = File::open(archive_path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(f).map_err(|e| format!("Invalid ffmpeg zip: {}", e))?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let name_low = entry.name().to_ascii_lowercase();
        if name_low.ends_with("/bin/ffmpeg.exe") || name_low == "ffmpeg.exe" {
            let mut out = File::create(dest).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
            return Ok(());
        }
    }
    Err("ffmpeg.exe not found inside downloaded zip archive".into())
}

#[cfg(not(windows))]
fn extract_ffmpeg_archive(archive_path: &Path, dest: &Path) -> Result<(), String> {
    let f = File::open(archive_path).map_err(|e| e.to_string())?;
    let mut buf_reader = std::io::BufReader::new(f);
    let mut tar_bytes = Vec::new();
    lzma_rs::xz_decompress(&mut buf_reader, &mut tar_bytes)
        .map_err(|e| format!("XZ decompression failed: {}", e))?;

    let mut archive = tar::Archive::new(std::io::Cursor::new(tar_bytes));
    for entry_res in archive.entries().map_err(|e| e.to_string())? {
        let mut entry = entry_res.map_err(|e| e.to_string())?;
        let path_str = entry
            .path()
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .to_ascii_lowercase();
        if (path_str.ends_with("/bin/ffmpeg") || path_str == "ffmpeg")
            && entry.header().entry_type().is_file()
        {
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf).map_err(|e| e.to_string())?;
            fs::write(dest, buf).map_err(|e| e.to_string())?;
            return Ok(());
        }
    }
    Err("bin/ffmpeg not found inside downloaded tar.xz archive".into())
}

pub struct MovieJob {
    pub stem_low: String,
    pub avi_path: PathBuf,
}

pub struct MovieResult {
    pub kpf_webm_path: String,
    pub webm_disk_path: PathBuf,
}

fn spawn_ffmpeg(ffmpeg: &Path, args: &[&str]) -> std::io::Result<std::process::Output> {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.output()
}

pub fn convert_movies_parallel<F: Fn(usize, usize, &str) + Sync>(
    ffmpeg: &Path,
    jobs: Vec<MovieJob>,
    work_dir: &Path,
    on_progress: F,
) -> Result<Vec<MovieResult>, String> {
    if jobs.is_empty() {
        return Ok(Vec::new());
    }
    fs::create_dir_all(work_dir).map_err(|e| e.to_string())?;

    let total = jobs.len();
    let queue = Mutex::new(jobs.into_iter().enumerate().collect::<Vec<_>>());
    let results = Mutex::new(Vec::with_capacity(total));
    let done_count = Mutex::new(0usize);
    let err_slot: Mutex<Option<String>> = Mutex::new(None);

    let threads = std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, 4))
        .unwrap_or(2)
        .min(total);

    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                if err_slot.lock().unwrap().is_some() {
                    break;
                }
                let next = queue.lock().unwrap().pop();
                let Some((_idx, job)) = next else {
                    break;
                };

                let out_webm = work_dir.join(format!("{}.webm", job.stem_low));
                let in_s = job.avi_path.to_string_lossy().into_owned();
                let out_s = out_webm.to_string_lossy().into_owned();
                let args = [
                    "-y",
                    "-i",
                    &in_s,
                    "-map",
                    "0:v:0",
                    "-map",
                    "0:a?",
                    "-c:v",
                    "libvpx-vp9",
                    "-crf",
                    "30",
                    "-b:v",
                    "0",
                    "-c:a",
                    "libopus",
                    &out_s,
                ];
                match spawn_ffmpeg(ffmpeg, &args) {
                    Ok(o) if o.status.success() => {}
                    Ok(o) => {
                        let msg = String::from_utf8_lossy(&o.stderr);
                        *err_slot.lock().unwrap() = Some(format!(
                            "ffmpeg failed on {}: {}",
                            job.avi_path.display(),
                            msg.lines().last().unwrap_or("unknown error")
                        ));
                        break;
                    }
                    Err(e) => {
                        *err_slot.lock().unwrap() =
                            Some(format!("Failed spawning ffmpeg: {}", e));
                        break;
                    }
                }

                results.lock().unwrap().push(MovieResult {
                    kpf_webm_path: format!("movies/{}.webm", job.stem_low),
                    webm_disk_path: out_webm,
                });

                let mut dc = done_count.lock().unwrap();
                *dc += 1;
                on_progress(*dc, total, &job.stem_low);
            });
        }
    });

    if let Some(e) = err_slot.into_inner().unwrap() {
        return Err(e);
    }
    Ok(Arc::new(results.into_inner().unwrap())
        .iter()
        .map(|r| MovieResult {
            kpf_webm_path: r.kpf_webm_path.clone(),
            webm_disk_path: r.webm_disk_path.clone(),
        })
        .collect())
}
