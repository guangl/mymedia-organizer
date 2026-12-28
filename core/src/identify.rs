//! Extract work, year and episode from ordinary releases and disc layouts.
use regex::Regex;
use std::path::Path;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

static EP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?ix)(?:^|[\s._\[\-])(?:s([0-9]{1,3})[ ._-]*e|(?:ep?|第)\s*|(sp|ova|oad)[. _-]*)([0-9]{1,4})(?:v[0-9]+)?(?:[集话話]|\b|_)").unwrap()
});
static CROSS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?:^|[ ._\-])([0-9]{1,2})x([0-9]{1,3})(?:\b|_)").unwrap());
static NUM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?:^| - |\[)([0-9]{1,3})(?:v[0-9]+)?(?:\]|$| )").unwrap());
static SEASON: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:s(?:eason)?\s*|第)([0-9]{1,3})季?$").unwrap());
static YEAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[\s.(\[])(19[0-9]{2}|20[0-9]{2})(?:\b|_)").unwrap());
static TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)[\s._\-\[]+(?:2160p|1080p|720p|4k|web-dl|bluray|x26[45]|hevc|tmdb(?:id)?[-=]).*$",
    )
    .unwrap()
});
static GROUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[([^]]+)\]\s*").unwrap());
static SEASON_SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[ ._\[\-]|第)(?:s(?:eason)?[ ._]*([0-9]{1,3})|([0-9]{1,3})季)\]?[ ._-]*$")
        .unwrap()
});

fn release_name(stem: &str) -> String {
    let normalized = stem
        .nfkc()
        .collect::<String>()
        .replace('【', "[")
        .replace('】', "]");
    let mut name = normalized.trim();
    while let Some(tag) = GROUP.captures(name) {
        let rest = name[tag.get(0).unwrap().end()..].trim_start();
        let value = tag[1].to_lowercase();
        let label = [
            "字幕", "压制", "發布", "发布", "汉化", "漢化", "sub", "fansub", "合集", "招募",
            "1080p", "2160p",
        ]
        .iter()
        .any(|s| value.contains(s));
        if rest.is_empty()
            || (!label
                && (NUM.find(rest).is_some_and(|m| m.start() == 0)
                    || EP.find(rest).is_some_and(|m| m.start() == 0)
                    || rest.starts_with("- ")
                    || TAG.find(rest).is_some_and(|m| m.start() == 0)))
        {
            break;
        }
        name = rest;
        if !label
            || rest.starts_with('[') && !rest.split(']').next().unwrap_or_default().contains("字幕")
        {
            break;
        }
    }
    name.to_owned()
}

pub fn identify(path: &Path, root: &Path, kind: &str) -> (String, String, String, String) {
    if let Some(disc) = chapter(path) {
        return disc;
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let mut title = release_name(&stem);
    let mut season = String::new();
    let mut episode = String::new();
    let mut parent = path.parent().filter(|p| *p != root);
    let folder = |p: &Path| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    if kind != "movie" {
        if let Some(dir) = parent {
            let name = folder(dir);
            if let Some(c) = SEASON.captures(&name) {
                season = c[1].parse::<u32>().unwrap().to_string();
                parent = dir.parent().filter(|p| *p != root);
            } else if name.eq_ignore_ascii_case("specials") || name == "特别篇" {
                season = "0".into();
                parent = dir.parent().filter(|p| *p != root);
            }
        }
        if let Some(c) = EP.captures(&title) {
            if c.get(2).is_some() {
                season = "0".into()
            } else if let Some(s) = c.get(1) {
                season = s.as_str().parse::<u32>().unwrap().to_string()
            }
            episode = c[3].parse::<u32>().unwrap().to_string();
            title.truncate(c.get(0).unwrap().start());
        } else if let Some(c) = CROSS.captures(&title) {
            season = c[1].parse::<u32>().unwrap().to_string();
            episode = c[2].parse::<u32>().unwrap().to_string();
            title.truncate(c.get(0).unwrap().start());
        } else if let Some(c) = NUM.captures(&title) {
            episode = c[1].parse::<u32>().unwrap().to_string();
            title.truncate(c.get(0).unwrap().start());
        }
        if !episode.is_empty()
            && let Some(c) = SEASON_SUFFIX.captures(&title)
        {
            if season.is_empty() {
                season = c
                    .get(1)
                    .or_else(|| c.get(2))
                    .unwrap()
                    .as_str()
                    .parse::<u32>()
                    .unwrap()
                    .to_string();
            }
            title.truncate(c.get(0).unwrap().start());
        }
        if !episode.is_empty() && season.is_empty() {
            season = "1".into()
        }
        if title.trim().is_empty()
            && let Some(dir) = parent
        {
            title = release_name(&folder(dir))
        }
    }
    let mut year = String::new();
    if let Some(c) = YEAR.captures(&title)
        && c.get(0).unwrap().start() > 0
    {
        year = c[1].into();
        title.truncate(c.get(0).unwrap().start());
    }
    let stripped = TAG.replace(&title, "");
    let clean = stripped.trim_matches(['.', ' ', '_', '-', '[', ']']);
    // Dots separate release tokens, but a decimal point is part of the title.
    let bytes = clean.as_bytes();
    title = clean
        .char_indices()
        .map(|(i, ch)| match ch {
            '.' if i > 0
                && bytes[i - 1].is_ascii_digit()
                && bytes.get(i + 1).is_some_and(u8::is_ascii_digit) =>
            {
                '.'
            }
            '.' | '_' => ' ',
            _ => ch,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if let Some((primary, _)) = title.split_once(" / ") {
        title = primary.trim().to_owned();
    }
    if let Some((primary, _)) = title.split_once("][") {
        title = primary.trim().to_owned();
    }
    if title.is_empty() {
        title = stem.into_owned()
    }
    // Parsing normalizes release tokens, but episode navigation uses the exact
    // series spelling. Preserve an equivalent plain work folder above Season N.
    if !episode.is_empty()
        && let Some(show) = parent
        && show.parent() == Some(root)
        && path.parent() != Some(show)
        && let Some(name) = show.file_name().and_then(|s| s.to_str())
        && name.nfkc().eq(title.chars())
    {
        title = name.to_owned();
    }
    (title, season, episode, year)
}

pub fn bluray_number(name: &str) -> Option<u32> {
    let number = name.strip_suffix(".M2TS")?;
    (number.len() == 5 && number.bytes().all(|b| b.is_ascii_digit()))
        .then(|| number.parse().ok())?
}

pub fn dvd_number(name: &str) -> Option<(u32, u32)> {
    let (set, part) = name
        .strip_prefix("VTS_")?
        .strip_suffix(".VOB")?
        .split_once('_')?;
    if set.len() != 2 || part.len() != 1 {
        return None;
    }
    let title = set.parse().ok()?;
    let index = part.parse().ok()?;
    (title > 0 && index > 0).then_some((title, index))
}

fn chapter(path: &Path) -> Option<(String, String, String, String)> {
    let name = path.file_name()?.to_str()?.to_ascii_uppercase();
    let parent = path.parent()?;
    let folder = parent.file_name()?.to_str()?;
    let (directory, season, episode) = if folder.eq_ignore_ascii_case("STREAM")
        && parent.parent()?.file_name()?.eq_ignore_ascii_case("BDMV")
    {
        (parent.parent()?.parent()?, 1, bluray_number(&name)? + 1)
    } else if folder.eq_ignore_ascii_case("VIDEO_TS") {
        let (title, part) = dvd_number(&name)?;
        (parent.parent()?, title, part)
    } else {
        return None;
    };
    Some((
        directory.file_name()?.to_str()?.to_owned(),
        season.to_string(),
        episode.to_string(),
        String::new(),
    ))
}

#[cfg(test)]
#[path = "../../tests/core/identify.rs"]
mod tests;
