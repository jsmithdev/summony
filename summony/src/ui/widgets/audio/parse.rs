use std::collections::HashMap;

pub(super) fn parse_status(raw: &str) -> Vec<(u32, String, f32, bool)> {
    parse_section(raw, "Sources:")
}

pub(super) fn parse_sinks(raw: &str) -> Vec<(u32, String, f32, bool)> {
    parse_section(raw, "Sinks:")
}

fn parse_section(raw: &str, section: &str) -> Vec<(u32, String, f32, bool)> {
    let mut out = Vec::new();
    let mut in_audio = false;
    let mut in_section = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !line.starts_with(' ') {
            in_audio = trimmed == "Audio";
            in_section = false;
            continue;
        }
        if trimmed.ends_with(':') && trimmed.contains('─') {
            in_section = in_audio && trimmed.ends_with(section);
            continue;
        }
        if !in_section {
            continue;
        }
        let entry = trimmed.trim_start_matches('│').trim_start();
        let (is_default, entry) = match entry.strip_prefix('*') {
            Some(rest) => (true, rest.trim_start()),
            None => (false, entry),
        };
        let Some((id, rest)) = entry.split_once(". ") else {
            continue;
        };
        let Ok(id) = id.trim().parse::<u32>() else {
            continue;
        };
        let Some(vol_at) = rest.rfind("[vol: ") else {
            continue;
        };
        let name = rest[..vol_at].trim().to_string();
        if name.is_empty() {
            continue;
        }
        let volume = rest[vol_at + "[vol: ".len()..]
            .trim_end_matches(']')
            .split_whitespace()
            .next()
            .unwrap_or("")
            .parse::<f32>()
            .unwrap_or(1.0);
        out.push((id, name, volume, is_default));
    }
    out
}

pub(super) fn parse_mutes(raw: &str) -> HashMap<u32, bool> {
    let mut out = HashMap::new();
    let mut current: Option<u32> = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(id) = trimmed
            .strip_prefix("Source #")
            .or_else(|| trimmed.strip_prefix("Sink #"))
        {
            current = id.trim().parse().ok();
        } else if let Some(id) = current {
            match trimmed {
                "Mute: yes" => {
                    out.insert(id, true);
                }
                "Mute: no" => {
                    out.insert(id, false);
                }
                _ => {}
            }
        }
    }
    out
}
