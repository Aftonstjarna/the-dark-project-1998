use std::fs;
use std::path::{Path, PathBuf};

pub fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE").map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

pub fn data_local_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .or_else(|| home_dir().map(|h| h.join("AppData").join("Local")))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| home_dir().map(|h| h.join(".local").join("share")))
    }
}

pub const TDP_MISSION_NUMS: &[u32] = &[1, 2, 3, 4, 5, 6, 7, 9, 10, 11, 12, 13, 14];
pub const GOLD_ONLY_MISSION_NUMS: &[u32] = &[15, 16, 17];

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct TdpInstallInfo {
    pub valid: bool,
    pub is_thief_gold: bool,
    pub has_dark_gam: bool,
    pub missions_found: usize,
    pub crf_count: usize,
    pub avi_count: usize,
    pub has_tfix: bool,
    pub status_text: String,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct RemasterInstallInfo {
    pub valid: bool,
    pub has_exe: bool,
    pub has_thief_kpf: bool,
    pub has_thiefee_kpf: bool,
    pub has_mods_thiefee_kpf: bool,
    pub has_fms_dir: bool,
    pub status_text: String,
}

/// Case-insensitive multi-segment path lookup relative to `root`.
pub fn find_ci_path(root: &Path, segments: &[&str]) -> Option<PathBuf> {
    let mut cur = root.to_path_buf();
    for seg in segments {
        let direct = cur.join(seg);
        if direct.exists() {
            cur = direct;
            continue;
        }
        let target_low = seg.to_ascii_lowercase();
        let entries = fs::read_dir(&cur).ok()?;
        let mut found = None;
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str() {
                if name.to_ascii_lowercase() == target_low {
                    found = Some(entry.path());
                    break;
                }
            }
        }
        cur = found?;
    }
    Some(cur)
}

fn count_ext_files(dir: Option<PathBuf>, ext: &str) -> usize {
    dir.and_then(|d| fs::read_dir(d).ok())
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    e.path()
                        .extension()
                        .and_then(|x| x.to_str())
                        .is_some_and(|x| x.eq_ignore_ascii_case(ext))
                })
                .count()
        })
        .unwrap_or(0)
}

pub fn inspect_tdp_dir(root: &Path) -> TdpInstallInfo {
    if root.as_os_str().is_empty() {
        return TdpInstallInfo {
            status_text: "Select your original Thief: The Dark Project folder".into(),
            ..Default::default()
        };
    }
    if !root.is_dir() {
        return TdpInstallInfo {
            status_text: "Folder does not exist".into(),
            ..Default::default()
        };
    }

    let has_dark_gam = find_ci_path(root, &["dark.gam"]).is_some();
    let missions_found = TDP_MISSION_NUMS
        .iter()
        .filter(|&&m| find_ci_path(root, &[&format!("miss{}.mis", m)]).is_some())
        .count();
    let is_thief_gold = GOLD_ONLY_MISSION_NUMS
        .iter()
        .any(|&m| find_ci_path(root, &[&format!("miss{}.mis", m)]).is_some());

    let crf_count = count_ext_files(find_ci_path(root, &["res"]), "crf");
    let avi_count = count_ext_files(find_ci_path(root, &["movies"]), "avi");

    let has_tfix = find_ci_path(root, &["miss1.mis.dml"]).is_some()
        || find_ci_path(root, &["dbmods"]).is_some()
        || find_ci_path(root, &["osm", "gamesys.dml"]).is_some()
        || find_ci_path(root, &["cam_mod.ini"]).is_some();

    if is_thief_gold {
        return TdpInstallInfo {
            valid: false,
            is_thief_gold: true,
            has_dark_gam,
            missions_found,
            crf_count,
            avi_count,
            has_tfix,
            status_text: "Thief Gold detected (miss15-17 present) — Remastered already includes Thief Gold; select an original 1998 Thief: The Dark Project install.".into(),
        };
    }

    let valid = has_dark_gam && missions_found == TDP_MISSION_NUMS.len() && crf_count > 0;
    let kind = if has_tfix {
        "GOG / TFix install"
    } else {
        "Stock 1998 install"
    };
    let status_text = if valid {
        format!(
            "{} · {} missions · {} cutscenes",
            kind, missions_found, avi_count
        )
    } else {
        let mut missing = Vec::new();
        if !has_dark_gam {
            missing.push("dark.gam".to_string());
        }
        if missions_found != TDP_MISSION_NUMS.len() {
            missing.push(format!(
                "mission files ({}/{} found)",
                missions_found,
                TDP_MISSION_NUMS.len()
            ));
        }
        if crf_count == 0 {
            missing.push("res/*.crf".to_string());
        }
        format!("Missing: {}", missing.join(", "))
    };

    TdpInstallInfo {
        valid,
        is_thief_gold: false,
        has_dark_gam,
        missions_found,
        crf_count,
        avi_count,
        has_tfix,
        status_text,
    }
}

pub fn inspect_remaster_dir(root: &Path) -> RemasterInstallInfo {
    if root.as_os_str().is_empty() {
        return RemasterInstallInfo {
            status_text: "Select your Thief Remastered folder".into(),
            ..Default::default()
        };
    }
    if !root.is_dir() {
        return RemasterInstallInfo {
            status_text: "Folder does not exist".into(),
            ..Default::default()
        };
    }

    let has_exe = find_ci_path(root, &["Thief1Remastered.exe"]).is_some();
    let has_thief_kpf = find_ci_path(root, &["thief.kpf"]).is_some();
    let has_thiefee_kpf = find_ci_path(root, &["thiefee.kpf"]).is_some();
    let has_mods_thiefee_kpf = find_ci_path(root, &["mods", "thiefee.kpf"]).is_some();
    let has_fms_dir = find_ci_path(root, &["fms"]).is_some_and(|p| p.is_dir());

    let valid = has_exe && has_thief_kpf && has_thiefee_kpf;
    let status_text = if valid {
        if has_mods_thiefee_kpf {
            "Ready (HD pack detected)".into()
        } else {
            "Ready".into()
        }
    } else {
        let mut missing = Vec::new();
        if !has_exe {
            missing.push("Thief1Remastered.exe");
        }
        if !has_thief_kpf {
            missing.push("thief.kpf");
        }
        if !has_thiefee_kpf {
            missing.push("thiefee.kpf");
        }
        format!("Missing: {}", missing.join(", "))
    };

    RemasterInstallInfo {
        valid,
        has_exe,
        has_thief_kpf,
        has_thiefee_kpf,
        has_mods_thiefee_kpf,
        has_fms_dir,
        status_text,
    }
}

fn parse_steam_library_vdf(vdf_path: &Path) -> Vec<PathBuf> {
    let mut libs = Vec::new();
    let Ok(text) = fs::read_to_string(vdf_path) else {
        return libs;
    };
    for line in text.lines() {
        let trimmed = line.trim();
        let parts: Vec<&str> = trimmed.split('"').collect();
        if parts.len() >= 4 && parts[1].eq_ignore_ascii_case("path") {
            let p = PathBuf::from(parts[3].replace("\\\\", "\\"));
            if p.is_dir() {
                libs.push(p);
            }
        }
    }
    libs
}

fn steam_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = home_dir() {
        roots.push(home.join(".local/share/Steam"));
        roots.push(home.join(".steam/steam"));
        roots.push(home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
    }
    #[cfg(windows)]
    {
        use winreg::enums::*;
        use winreg::RegKey;
        if let Ok(hkcu) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\Valve\\Steam") {
            if let Ok(p) = hkcu.get_value::<String, _>("SteamPath") {
                roots.push(PathBuf::from(p));
            }
        }
        if let Ok(hklm) = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey("SOFTWARE\\WOW6432Node\\Valve\\Steam")
        {
            if let Ok(p) = hklm.get_value::<String, _>("InstallPath") {
                roots.push(PathBuf::from(p));
            }
        }
        roots.push(PathBuf::from(r"C:\Program Files (x86)\Steam"));
        roots.push(PathBuf::from(r"C:\Program Files\Steam"));
    }

    let mut all_libs = Vec::new();
    for r in roots {
        if r.is_dir() {
            all_libs.push(r.clone());
            for sub in ["steamapps/libraryfolders.vdf", "config/libraryfolders.vdf"] {
                all_libs.extend(parse_steam_library_vdf(&r.join(sub)));
            }
        }
    }
    all_libs
}

pub fn detect_tdp_install() -> Option<PathBuf> {
    let mut candidates = Vec::new();

    if let Some(home) = home_dir() {
        for sub in [
            "GOG Games/Thief",
            "GOG Games/Thief The Dark Project",
            "GOG Games/Thief - The Dark Project",
            "Games/Thief",
            "Games/Thief The Dark Project",
            "Games/gog/Thief/Thief The Dark Project",
            "Games/heroic/Thief The Dark Project",
            ".wine/drive_c/GOG Games/Thief",
            ".wine/drive_c/GOG Games/Thief The Dark Project",
            ".wine/drive_c/Program Files (x86)/GOG Galaxy/Games/Thief The Dark Project",
        ] {
            candidates.push(home.join(sub));
        }
    }

    #[cfg(windows)]
    {
        use winreg::enums::*;
        use winreg::RegKey;
        for key in [
            "SOFTWARE\\WOW6432Node\\GOG.com\\Games\\1207659029",
            "SOFTWARE\\GOG.com\\Games\\1207659029",
        ] {
            if let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(key) {
                if let Ok(p) = k.get_value::<String, _>("path") {
                    candidates.push(PathBuf::from(p));
                }
            }
        }
        candidates.push(PathBuf::from(r"C:\GOG Games\Thief"));
        candidates.push(PathBuf::from(r"C:\GOG Games\Thief The Dark Project"));
        candidates.push(PathBuf::from(r"D:\GOG Games\Thief The Dark Project"));
        candidates.push(PathBuf::from(r"C:\Games\Thief The Dark Project"));
        candidates.push(PathBuf::from(r"C:\Program Files (x86)\GOG Galaxy\Games\Thief The Dark Project"));
    }

    candidates.into_iter().find(|p| inspect_tdp_dir(p).valid)
}

pub fn detect_remaster_install() -> Option<PathBuf> {
    let mut candidates = Vec::new();

    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.clone());
        if let Some(parent) = cwd.parent() {
            candidates.push(parent.to_path_buf());
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d1) = exe.parent() {
            candidates.push(d1.to_path_buf());
            if let Some(d2) = d1.parent() {
                candidates.push(d2.to_path_buf());
                if let Some(d3) = d2.parent() {
                    candidates.push(d3.to_path_buf());
                }
            }
        }
    }

    for lib in steam_roots() {
        let common = lib.join("steamapps/common");
        for name in [
            "Thief The Dark Project Remastered",
            "Thief 1 Remastered",
            "Thief Remastered",
        ] {
            candidates.push(common.join(name));
        }
    }

    if let Some(home) = home_dir() {
        for sub in [
            "GOG Games/Thief The Dark Project Remastered",
            "Games/Heroic/Thief The Dark Project Remastered",
            "Games/heroic/Thief The Dark Project Remastered",
            "Games/gog/Thief The Dark Project Remastered",
            "Games/GOG/Thief The Dark Project Remastered",
            ".wine/drive_c/GOG Games/Thief The Dark Project Remastered",
            ".wine/drive_c/Program Files (x86)/GOG Galaxy/Games/Thief The Dark Project Remastered",
        ] {
            candidates.push(home.join(sub));
        }
    }

    #[cfg(windows)]
    {
        use winreg::enums::*;
        use winreg::RegKey;
        for key in [
            "SOFTWARE\\WOW6432Node\\GOG.com\\Games\\1477689565",
            "SOFTWARE\\GOG.com\\Games\\1477689565",
        ] {
            if let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(key) {
                if let Ok(p) = k.get_value::<String, _>("path") {
                    candidates.push(PathBuf::from(p));
                }
            }
        }
        candidates.push(PathBuf::from(
            r"C:\Program Files (x86)\Steam\steamapps\common\Thief The Dark Project Remastered",
        ));
        candidates.push(PathBuf::from(
            r"C:\GOG Games\Thief The Dark Project Remastered",
        ));
        candidates.push(PathBuf::from(
            r"D:\GOG Games\Thief The Dark Project Remastered",
        ));
        candidates.push(PathBuf::from(
            r"C:\Program Files (x86)\GOG Galaxy\Games\Thief The Dark Project Remastered",
        ));
    }

    candidates.into_iter().find(|p| inspect_remaster_dir(p).valid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_mock_tdp_dir(root: &Path) {
        fs::create_dir_all(root.join("res")).unwrap();
        fs::write(root.join("dark.gam"), b"DARKGAM").unwrap();
        fs::write(root.join("res/strings.crf"), b"PK").unwrap();
        for &m in TDP_MISSION_NUMS {
            fs::write(root.join(format!("miss{}.mis", m)), b"MIS").unwrap();
        }
    }

    #[test]
    fn test_inspect_tdp_dir_valid_and_gold_rejection() {
        let tmp = std::env::temp_dir().join("t1_tdp_detect_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let empty = inspect_tdp_dir(&tmp);
        assert!(!empty.valid);
        assert!(!empty.is_thief_gold);

        create_mock_tdp_dir(&tmp);
        let stock = inspect_tdp_dir(&tmp);
        assert!(stock.valid);
        assert!(!stock.is_thief_gold);
        assert!(!stock.has_tfix);
        assert_eq!(stock.missions_found, 13);

        fs::write(tmp.join("miss1.mis.dml"), b"DML1\n").unwrap();
        let tfix = inspect_tdp_dir(&tmp);
        assert!(tfix.valid);
        assert!(tfix.has_tfix);

        fs::write(tmp.join("miss15.mis"), b"GOLD").unwrap();
        let gold = inspect_tdp_dir(&tmp);
        assert!(!gold.valid);
        assert!(gold.is_thief_gold);
        assert!(gold.status_text.contains("Thief Gold detected"));

        let _ = fs::remove_dir_all(&tmp);
    }
}
