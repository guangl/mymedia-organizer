use super::{chapter, identify};
use std::path::Path;
#[cfg(unix)]
use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

#[test]
fn parse_names() {
    for (path, t, s, e) in [
        ("/m/湖！/Season 1/湖! S01E12.mkv", "湖！", "1", "12"),
        ("/m/湖！/Season 1/海 S01E12.mkv", "海", "1", "12"),
        ("/m/Show/Specials/第04话.mp4", "Show", "0", "4"),
        ("/m/番剧/特别篇/第05话.mp4", "番剧", "0", "5"),
        ("/m/Show [tmdbid=73].S00E03.mkv", "Show", "0", "3"),
        ("/m/[Group] Show.2x03.1080p.mkv", "Show", "2", "3"),
        (
            "/m/99.9 (2016)/Season 02/99.9 (2016) S02E03.mkv",
            "99.9",
            "2",
            "3",
        ),
        ("/m/Show.S02E03.mkv", "Show", "2", "3"),
        ("/m/番剧/Season 2/第03话.mp4", "番剧", "2", "3"),
        ("/m/[组] 动画 - 01 [1080p].mkv", "动画", "1", "1"),
        (
            "/m/【繁星字幕组】[Blue Planet S02][03v2][1080p].mkv",
            "Blue Planet",
            "2",
            "3",
        ),
        (
            "/m/[Group] Blue.Planet.S02E04.1080p.mkv",
            "Blue Planet",
            "2",
            "4",
        ),
        (
            "/m/[字幕组][星际牛仔][Cowboy Bebop][05][1080p].mkv",
            "星际牛仔",
            "1",
            "5",
        ),
        (
            "/m/[Group] My Show Season 2 - 07v2 [1080p].mkv",
            "My Show",
            "2",
            "7",
        ),
        ("/m/特别 SP01.mkv", "特别", "0", "1"),
    ] {
        let (name, a, b, _) = identify(Path::new(path), Path::new("/m"), "anime");
        assert_eq!((name.as_str(), a.as_str(), b.as_str()), (t, s, e));
    }
    let (title, _, _, year) = identify(
        Path::new("/m/电影 (2021) 1080p.mkv"),
        Path::new("/m"),
        "movie",
    );
    assert_eq!((title, year), ("电影".into(), "2021".into()));
}

#[test]
fn excludes_menus_and_unrelated_files_from_disc_order() {
    for (path, season, episode) in [
        ("/Movie/BDMV/STREAM/00000.m2ts", "1", "1"),
        ("/Movie/video_ts/vts_03_2.VOB", "3", "2"),
    ] {
        let row = chapter(Path::new(path)).unwrap();
        assert_eq!(
            (row.0.as_str(), row.1.as_str(), row.2.as_str()),
            ("Movie", season, episode)
        );
    }
    for path in [
        "/Movie/VIDEO_TS/VTS_01_0.VOB",
        "/Movie/VIDEO_TS/VIDEO_TS.VOB",
        "/Movie/STREAM/00001.m2ts",
    ] {
        assert!(chapter(Path::new(path)).is_none());
    }
}

#[test]
fn preserves_titles_inside_brackets_and_ambiguous_folders() {
    for raw in [
        "[Film]",
        "[Film] 01",
        "[Film] S1E2",
        "[Film] - preview",
        "[Film] [1080p]",
    ] {
        assert_eq!(super::release_name(raw), raw);
    }
    assert_eq!(super::release_name("[字幕][字幕] Film"), "Film");
    assert_eq!(super::release_name("[字幕][Film] S1E2"), "[Film] S1E2");
    let parse = |path: &str| identify(Path::new(path), Path::new("/m"), "series");
    assert_eq!(parse("/m/Film/BDMV/STREAM/00000.M2TS").0, "Film");
    assert_eq!(parse("/m/Work 第2季 - 07.mkv").1, "2");
    assert_eq!(parse("/m/Work S3 S1E2.mkv").1, "1");
    assert_eq!(parse("/m/Show/Work S1E2.mkv").0, "Work");
    assert_eq!(parse("/m/Group/Show/Season 1/Work S1E2.mkv").0, "Work");
    assert_eq!(parse("/m/2024.mkv").0, "2024");
    assert_eq!(parse("/m/1.Film.mkv").0, "1 Film");
    assert_eq!(parse("/m/Film ／ Other.mkv").0, "Film");
    assert_eq!(parse("/m/E01.mkv").0, "E01");
    assert!(super::bluray_number("1.M2TS").is_none());
    for name in ["VTS_1_2.VOB", "VTS_01_22.VOB", "VTS_00_1.VOB"] {
        assert!(super::dvd_number(name).is_none());
    }
}

#[cfg(unix)]
#[test]
fn tolerates_non_utf8_show_folders() {
    let root = Path::new("/m");
    let path = root
        .join(OsStr::from_bytes(b"bad\xff"))
        .join("Season 1/Show S1E01.mkv");
    assert_eq!(identify(&path, root, "series").0, "Show");
}
