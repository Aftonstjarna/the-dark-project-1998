fn upgrade_act_react_prefix(line: &str) -> String {
    let trimmed = line.trim_start();
    let indent = &line[..line.len() - trimmed.len()];
    if (trimmed.starts_with("+Receptron") && !trimmed.starts_with("++Receptron"))
        || (trimmed.starts_with("+StimSource") && !trimmed.starts_with("++StimSource"))
    {
        format!("{}+{}", indent, trimmed)
    } else {
        line.to_string()
    }
}

fn is_script_t1_directive(trimmed: &str) -> bool {
    let low = trimmed.to_ascii_lowercase();
    low.starts_with("#script") && low.contains("script-t1")
}

fn is_victory_check_header(trimmed: &str) -> bool {
    trimmed.contains("VictoryCheck_Script")
        || (trimmed.contains("ObjProp") && trimmed.contains("VictoryCheckAux"))
}

fn strip_victory_check_blocks(lines: Vec<String>) -> Vec<String> {
    let mut out = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if is_victory_check_header(trimmed) {
            i += 1;
            if i < lines.len() && lines[i].trim() == "{" {
                let mut depth = 0i32;
                while i < lines.len() {
                    let s = lines[i].trim();
                    if s.contains('{') {
                        depth += s.matches('{').count() as i32;
                    }
                    if s.contains('}') {
                        depth -= s.matches('}').count() as i32;
                    }
                    i += 1;
                    if depth <= 0 {
                        break;
                    }
                }
            }
            continue;
        }

        // Also drop any ObjProp block whose body attaches VictoryCheckAux
        if (trimmed.starts_with("ObjProp") || trimmed.starts_with("+ObjProp"))
            && i + 1 < lines.len()
            && lines[i + 1].trim() == "{"
        {
            let mut j = i + 1;
            let mut depth = 0i32;
            let mut has_victory = false;
            while j < lines.len() {
                let s = lines[j].trim();
                if s.contains("VictoryCheckAux") || s.contains("VictoryCheck_Script") {
                    has_victory = true;
                }
                if s.contains('{') {
                    depth += s.matches('{').count() as i32;
                }
                if s.contains('}') {
                    depth -= s.matches('}').count() as i32;
                }
                j += 1;
                if depth <= 0 {
                    break;
                }
            }
            if has_victory {
                i = j;
                continue;
            }
        }

        out.push(lines[i].clone());
        i += 1;
    }
    out
}

/// Normalizes OG TDP / TFix DML1 files for Thief: The Dark Project Remastered:
/// 1. Upgrades single leading `+Receptron` / `+StimSource` -> `++Receptron` / `++StimSource`.
/// 2. Strips dead 32-bit `#script "script-t1"` directives.
/// 3. Strips `VictoryCheck_Script` / `VictoryCheckAux` blocks so native `convict` `DoneGoal` doesn't double-trigger.
/// 4. Injects `#script "squirrel"` if the DML references `TransformLock`.
pub fn patch_dml_content(_rel_path_lower: &str, raw: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(raw);
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };

    let lines: Vec<String> = text
        .lines()
        .filter(|line| !is_script_t1_directive(line.trim()))
        .map(upgrade_act_react_prefix)
        .collect();

    let mut lines = strip_victory_check_blocks(lines);

    let needs_squirrel = lines.iter().any(|l| l.contains("TransformLock"));
    if needs_squirrel {
        let has_squirrel = lines
            .iter()
            .any(|l| l.trim().eq_ignore_ascii_case("#script \"squirrel\""));
        if !has_squirrel {
            if let Some(pos) = lines
                .iter()
                .position(|l| l.trim().eq_ignore_ascii_case("DML1"))
            {
                lines.insert(pos + 1, String::new());
                lines.insert(pos + 2, "#script \"squirrel\"".to_string());
            } else {
                lines.insert(0, "#script \"squirrel\"".to_string());
            }
        }
    }

    let mut out = lines.join(eol);
    out.push_str(eol);
    out.into_bytes()
}

/// Ensures `miss_14` includes `credits` so the 1998 credits movie plays after Into the Maw of Chaos.
pub fn patch_missflag_str(raw: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(raw);
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.to_ascii_lowercase().starts_with("miss_14:") {
            if let (Some(q1), Some(q2)) = (line.find('"'), line.rfind('"')) {
                if q2 > q1 {
                    let flags = &line[q1 + 1..q2];
                    let has_credits = flags
                        .split(',')
                        .any(|f| f.trim().eq_ignore_ascii_case("credits"));
                    if !has_credits {
                        let new_flags = if flags.trim().is_empty() {
                            "credits".to_string()
                        } else {
                            format!("{},credits", flags.trim())
                        };
                        let mut updated = String::new();
                        updated.push_str(&line[..q1 + 1]);
                        updated.push_str(&new_flags);
                        updated.push_str(&line[q2..]);
                        lines.push(updated);
                        continue;
                    }
                }
            }
        }
        lines.push(line.to_string());
    }
    let mut out = lines.join(eol);
    out.push_str(eol);
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_patch_dml_upgrades_act_react_and_strips_t1_osm() {
        let src = b"DML1\r\n#script \"script-t1\"\r\n#script \"squirrel\"\r\nCreateArch \"MetaProperty\" \"VictoryCheck_Script\"\r\n{\r\n}\r\n+ObjProp \"VictoryCheck_Script\" \"Scripts\"\r\n{\r\n\t\"Script 0\" VictoryCheckAux\r\n}\r\n+MetaProp \"Garrett\" \"VictoryCheck_Script\"\r\n\t+Receptron 341 SlashStim\r\n{\r\n}\r\n+StimSource -1 HeatStim\r\n{\r\n}\r\n++Receptron -20 WaterStim\r\n";
        let res = String::from_utf8(patch_dml_content("dbmods/50_tfix_gamesys.dml", src)).unwrap();
        assert!(!res.contains("script-t1"));
        assert!(!res.contains("VictoryCheck_Script"));
        assert!(!res.contains("VictoryCheckAux"));
        assert!(res.contains("#script \"squirrel\""));
        assert!(res.contains("\t++Receptron 341 SlashStim"));
        assert!(res.contains("++StimSource -1 HeatStim"));
        assert!(res.contains("++Receptron -20 WaterStim"));
        assert!(!res.contains("\n+Receptron"));
    }

    #[test]
    fn test_patch_dml_injects_squirrel_for_transform_lock() {
        let src = b"DML1\r\nObjProp 1182 \"Scripts\"\r\n{\r\n\t\"Script 2\" TransformLock\r\n}\r\n";
        let res = String::from_utf8(patch_dml_content("miss7.mis.dml", src)).unwrap();
        assert!(res.contains("#script \"squirrel\""));
        assert!(res.contains("TransformLock"));
    }

    #[test]
    fn test_patch_missflag_str_adds_credits_to_miss14() {
        let src = b"miss_13: \"\"\r\nmiss_14: \"no_loadout,cutscene,end\"\r\n";
        let res = String::from_utf8(patch_missflag_str(src)).unwrap();
        assert!(res.contains("miss_14: \"no_loadout,cutscene,end,credits\""));

        // Idempotent if already present
        let res2 = String::from_utf8(patch_missflag_str(res.as_bytes())).unwrap();
        assert_eq!(res, res2);
    }
}
