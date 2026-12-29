//! Non-recursive template expansion. Validate the rendered component before joining a path.
use regex::Regex;
use serde_json::{Value, json};
use std::ops::{BitAnd, BitOr};
use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
};
use unicode_normalization::UnicodeNormalization;

type Result<T> = std::result::Result<T, &'static str>;

pub fn component(value: &str) -> Result<&str> {
    if value.trim().is_empty()
        || value.starts_with('.')
        || value.contains(['/', '\\'])
        || value.chars().any(char::is_control)
        || value.len() > 255
    {
        return Err("文件名或模板无效");
    }
    Ok(value)
}
pub fn validate_template(naming: &str) -> Result<()> {
    let length = naming.len();
    let flat = naming.starts_with("{flat}");
    if flat && naming.contains('/') {
        return Err("平铺命名不能包含目录");
    }
    let naming = naming.strip_prefix("{flat}").unwrap_or(naming);
    if length > 200 || !naming.contains("{title}") || naming.split('/').count() > 6 {
        return Err("命名规则需包含 {title}，最多六层、200 字节");
    }
    for part in naming.split('/') {
        component(part.trim())?;
        expand(part, |_| "x")?;
    }
    Ok(())
}

// Do not expand braces or path separators contributed by metadata.
pub fn expand<'a>(mut part: &str, value: impl Fn(&str) -> &'a str) -> Result<String> {
    let mut out = String::new();
    while let Some((literal, rest)) = part.split_once('{') {
        let Some((key, tail)) = rest.split_once('}') else {
            return Err("命名字段缺少右括号");
        };
        if literal.contains('}')
            || !matches!(
                key,
                "title" | "year" | "season" | "episode" | "quality" | "group" | "tags" | "clean"
            )
        {
            return Err("未知命名字段");
        }
        out.push_str(literal);
        out.push_str(value(key));
        part = tail;
    }
    if part.contains('}') {
        return Err("命名字段缺少左括号");
    }
    out.push_str(part);
    Ok(out)
}

/// Names only. The caller owns filesystem access, version checks and execution.
pub struct Release<'a> {
    pub original: &'a str,
    pub parent: Option<&'a Path>,
    pub title: &'a str,
    pub season: &'a str,
    pub episode: &'a str,
    pub quality: &'a str,
    pub year: &'a str,
    pub naming: &'a str,
    pub tmdb_id: Option<&'a str>,
}

/// Return a relative destination without an extension. Validate every component
/// after expansion so metadata cannot inject directories.
pub fn destination(item: Release<'_>) -> Result<PathBuf> {
    render_path(item, false)
}

/// Render only the last component. The caller keeps each file in its own
/// directory, even for multi-root selections and nested subtitle folders.
pub fn rename(item: Release<'_>) -> Result<PathBuf> {
    render_path(item, true)
}

fn render_path(item: Release<'_>, in_place: bool) -> Result<PathBuf> {
    validate_template(item.naming)?;
    let flat = item.naming.starts_with("{flat}");
    let title = component(item.title)?;
    let original = item.original;
    let group = original
        .strip_prefix('[')
        .and_then(|s| s.split_once(']'))
        .map_or("", |(g, _)| g);
    let mut tags = Vec::new();
    for tag in original.split(['.', ' ', '[', ']', '_']) {
        let lower = tag.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "4k" | "8k"
                | "2160p"
                | "1080p"
                | "720p"
                | "480p"
                | "hdr"
                | "hdr10"
                | "av1"
                | "hevc"
                | "x264"
                | "x265"
                | "h264"
                | "h265"
        ) && !tags.iter().any(|t: &&str| t.eq_ignore_ascii_case(tag))
        {
            tags.push(tag);
        }
    }
    let joined = tags.join(".");
    let render = |part: &str| {
        expand(part, |key| match key {
            "title" => title,
            "year" => item.year,
            "season" => item.season,
            "episode" => item.episode,
            "quality" => item.quality,
            "group" => group,
            "tags" => &joined,
            _ => "",
        })
    };
    let mut parent = PathBuf::new();
    let name = if let Some(name) = item.naming.strip_prefix("{flat}") {
        name
    } else if let Some((folders, name)) = item.naming.rsplit_once('/') {
        if !in_place {
            for folder in folders.split('/') {
                let part = render(folder)?;
                if part.trim().is_empty() && folder == "{season}" && item.season.is_empty() {
                    continue;
                }
                parent.push(component(part.trim())?);
            }
        }
        name
    } else if in_place {
        item.naming
    } else {
        parent.push(title);
        if !item.season.is_empty() {
            parent.push(component(&format!("Season {}", item.season))?);
        }
        item.naming
    };
    let mut stem = render(name)?;
    component(stem.trim())?;
    if flat && !item.episode.is_empty() {
        // A release year may be present only on the original work folder.
        let year = if item.year.is_empty() {
            item.parent
                .and_then(|p| {
                    p.iter().rev().find_map(|v| {
                        let suffix = v
                            .to_str()?
                            .strip_prefix(title)?
                            .trim_start()
                            .strip_prefix('(')?;
                        let (y, rest) = suffix.split_once(')')?;
                        (y.len() == 4
                            && y.bytes().all(|b| b.is_ascii_digit())
                            && (rest.is_empty()
                                || rest
                                    .trim_start()
                                    .to_ascii_lowercase()
                                    .starts_with("[tmdbid=")))
                        .then_some(y)
                    })
                })
                .unwrap_or_default()
        } else {
            item.year
        };
        if !year.is_empty() && !name.contains("{year}") && !stem.ends_with(&format!("({year})")) {
            stem.push_str(&format!(" ({year})"));
        }
        if let Some(id) = item.tmdb_id
            && !stem.to_ascii_lowercase().contains("[tmdbid=")
        {
            stem.push_str(&format!(" [tmdbid={id}]"));
        }
    }
    if flat && !item.episode.is_empty() && !name.contains("{episode}") {
        if item.season.is_empty() {
            return Err("缺少季号，无法平铺剧集");
        }
        stem.push_str(&format!(".S{:0>2}E{:0>2}", item.season, item.episode));
    } else if !item.episode.is_empty() && !name.contains("{episode}") {
        stem.push_str(&format!(".S{}E{}", item.season, item.episode));
    }
    if !(flat && item.episode.is_empty())
        && !["{group}", "{tags}", "{clean}"]
            .iter()
            .any(|token| item.naming.contains(token))
    {
        if !group.is_empty() {
            stem = format!("[{group}] {stem}");
        }
        for tag in tags {
            if !stem.to_lowercase().contains(&tag.to_ascii_lowercase()) {
                stem.push('.');
                stem.push_str(tag);
            }
        }
    }
    Ok(parent.join(component(stem.trim())?))
}

pub const VIDEO_DEFAULT: &str = "{flat}{title}";

pub fn library_template(kind: &str) -> &'static str {
    match kind {
        "movie" | "series" | "anime" | "documentary" => VIDEO_DEFAULT,
        _ => "{title}",
    }
}

/// Use the built-in arrival layout unless the library has a custom pattern.
pub fn default_intake(pattern: &str) -> bool {
    pattern == VIDEO_DEFAULT
}

pub fn private_template(pattern: &str) -> &str {
    // Legacy libraries use {title}. Keep the sanitized private stem in both layouts.
    if default_intake(pattern) || pattern == "{title}" {
        "{title}/{title}{clean}"
    } else {
        pattern
    }
}

pub fn intake_template(episode: &str) -> &'static str {
    if episode.is_empty() {
        "{flat}{title}{clean}"
    } else {
        "{title}"
    }
}

pub fn disambiguate(stem: &str, id: &str) -> Result<String> {
    let name = format!("{stem}.{}", id.chars().take(8).collect::<String>());
    component(&name)?;
    Ok(name)
}

pub struct Season<'a> {
    pub title: &'a str,
    pub year: &'a str,
    pub number: u32,
}
impl Season<'_> {
    pub fn default_name(&self) -> String {
        format!("Season {:02}", self.number)
    }
    pub fn episode_stem(&self, episode: &str) -> Result<String> {
        let episode = episode.parse::<u32>().map_err(|_| "集编号无效")?;
        let stem = format!(
            "{} S{:02}E{episode:02}",
            component(self.title)?,
            self.number
        );
        component(&stem)?;
        Ok(stem)
    }
    pub fn matches_season(&self, s: &str) -> bool {
        static SEASON: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)^(?:season\s*|s|第)(\d{1,3})季?$").unwrap());

        let season = self.number;
        (season == 0 && (s.eq_ignore_ascii_case("specials") || s == "特别篇"))
            || SEASON
                .captures(s)
                .is_some_and(|c| c[1].parse() == Ok(season))
    }
    pub fn matches_title(&self, s: &str) -> bool {
        static YEAR: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^(.+?)\s*\((\d{4})\)$").unwrap());

        let title = self.title;
        s.eq_ignore_ascii_case(title)
            || (self.year.is_empty()
                && YEAR
                    .captures(s)
                    .is_some_and(|c| c[1].eq_ignore_ascii_case(title)))
    }
    pub fn delivered(&self, name: &str) -> bool {
        static HINT: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)\s*\[(?:tmdbid|bangumiid)=[0-9]+\]$").unwrap());

        let name = name.nfkc().collect::<String>();
        let bare = HINT.replace(&name, "");
        let expected = self.title.nfkc().collect::<String>();
        let normalized = Season {
            title: &expected,
            ..*self
        };
        normalized.matches_title(&bare)
            || (!self.year.is_empty() && bare == format!("{expected} ({})", self.year))
    }
}

pub fn flat(template: &str) -> bool {
    template.starts_with(FLAT_PREFIX)
}
pub fn intake_series(intake: bool, episode: &str) -> bool {
    intake && !episode.is_empty()
}
pub fn needs_hint(template: &str, intake: bool, episode: &str) -> bool {
    flat(template) && !intake && !episode.is_empty()
}
pub fn library_destination(
    item: Release<'_>,
    intake: bool,
    preserve: bool,
    private_name: impl FnOnce(bool) -> Option<String>,
) -> Result<PathBuf> {
    validate_template(item.naming)?;
    if default_intake(item.naming) && preserve
        || intake && preserve && item.naming == intake_template("")
    {
        let name = private_name(intake).ok_or("无法识别原文件名")?;
        return Ok(PathBuf::from(component(&name)?));
    }
    destination(item)
}
impl Season<'_> {
    pub fn existing<'a>(&self, path: &'a Path, root: &Path) -> Option<&'a Path> {
        let dir = path.parent()?;
        let show = dir.parent()?;
        (show.parent() == Some(root)
            && self.matches_season(dir.file_name()?.to_str()?)
            && self.delivered(show.file_name()?.to_str()?))
        .then_some(dir)
    }
}
pub struct Arrival<'a> {
    pub trigger: &'a str,
    pub kind: &'a str,
    pub title: &'a str,
    pub episode: &'a str,
    pub path: &'a str,
    pub problem: &'a str,
    pub has_rule: bool,
    pub shared: bool,
}
impl Arrival<'_> {
    pub fn organize(&self) -> bool {
        static EXCLUDED: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)/(BDMV|VIDEO_TS)/|\.m3u8?$").unwrap());
        matches!(self.trigger, "event" | "reconcile" | "cron")
            && self.problem.is_empty()
            && matches!(self.kind, "movie" | "series" | "anime" | "documentary")
            && (matches!(self.kind, "movie" | "documentary") || !self.episode.is_empty())
            && !self.title.is_empty()
            && !EXCLUDED.is_match(self.path)
            && !self.has_rule
            && !self.shared
    }
}

/// Reuse exactly one matching directory. A file, symlink or ambiguous
/// match requires manual organization.
pub fn directory(default: &str, matches: &[(String, bool)]) -> Result<String> {
    let selected = match matches {
        [] => default,
        [(name, true)] => name,
        _ => return Err("目录匹配不唯一或目标不可用，请手动整理"),
    };
    component(selected).map(str::to_owned)
}

pub const AWAIT_TITLE: &str = "等待中文片名";
pub const FLAT_PREFIX: &str = "{flat}";
pub const DEFAULT_LIBRARY: &str = "movie";
pub const PRIVATE: &str = "av";
pub const MOVE: &str = "move";

pub fn prepare_file(row: &mut Value) {
    let private = row["provider"] == PRIVATE;
    row["preserve_stem"] = json!(private);
    if private || row["library_provider"] == PRIVATE {
        row["kind"] = json!(PRIVATE);
    }
    let localized = matches!(row["kind"].as_str(), Some("movie" | "series" | "anime"))
        && row["library_language"]
            .as_str()
            .and_then(|s| s.split('-').next())
            == Some("zh")
        && row["chinese_title"] == true;
    row["metadata_title"] = json!(localized);
    if localized {
        row["title"] = json!(row["title"].as_str().unwrap_or_default().trim());
    }
    let prefer_series = !localized
        && flat(row["naming"].as_str().unwrap_or_default())
        && row["episode"] != ""
        && row["series"] != "";
    if prefer_series || row["title"].as_str().is_none_or(str::is_empty) {
        row["title"] = row["series"].take();
    }
}

pub struct Automatic<T> {
    pub explicit: T,
    pub no_rule: T,
    pub enabled: T,
    pub default_library: T,
    pub other_action: T,
    pub structured: T,
    pub private: T,
    pub at_root: T,
}
impl<T: BitAnd<Output = T> + BitOr<Output = T>> Automatic<T> {
    pub fn eligible(self) -> T {
        (self.explicit | (self.no_rule & self.enabled & self.default_library))
            & (self.other_action | (self.structured & self.private & self.at_root))
    }
}
pub fn automatic_scope(moving: bool) -> &'static str {
    if moving { "private" } else { "version" }
}

pub struct Attachment {
    pub suffix: String,
    pub stream: String,
    pub format: &'static str,
    pub convert_text: bool,
}
pub fn attachment(
    tracks: &[Value],
    index: usize,
    id: &str,
    subtitle: impl Fn(&str) -> Option<(&'static str, &'static str)>,
) -> Option<Attachment> {
    let track = tracks.get(index)?;
    let kind = track["kind"].as_str()?;
    let codec = track["codec"].as_str()?;
    let number = tracks[..index].iter().filter(|t| t["kind"] == kind).count();
    let (prefix, format, ext) = match kind {
        "audio" => ("a", "matroska", "mka"),
        "subtitle" => {
            let (format, ext) = subtitle(codec)?;
            ("s", format, ext)
        }
        _ => return None,
    };
    let language = track["language"]
        .as_str()
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 16
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        .unwrap_or("und");
    Some(Attachment {
        suffix: format!("{language}.{id}-{prefix}{number}.{ext}"),
        stream: format!("0:{prefix}:{number}"),
        format,
        convert_text: format == "srt" && codec != "subrip",
    })
}
pub enum Destination<'a> {
    Season(u32, &'a str),
    Planned(&'a Path),
    Default,
}
pub fn destination_plan<'a>(
    intake: bool,
    season: &str,
    episode: &str,
    path: &'a Path,
    planned: Option<&'a Path>,
) -> Result<Destination<'a>> {
    if intake_series(intake, episode) {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or("文件名无效")?;
        return Ok(Destination::Season(
            season.parse().map_err(|_| "季编号无效")?,
            stem,
        ));
    }
    Ok(planned
        .map(Destination::Planned)
        .unwrap_or(Destination::Default))
}
pub fn companions(intake: bool, deleting: bool, naming: &str) -> bool {
    intake || (!deleting && flat(naming))
}
pub fn conflict(
    same: bool,
    reserved: bool,
    exists: impl FnOnce() -> std::io::Result<bool>,
) -> std::io::Result<bool> {
    Ok(!same && (reserved || exists()?))
}
