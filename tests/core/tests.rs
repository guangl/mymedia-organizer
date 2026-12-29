use super::intake::{Work, title};
use super::naming::{Season, component, expand, validate_template};
use super::{assess, compare};
use super::{
    compare_tracks,
    naming::{Release, destination},
};
use super::{duplicates, naming, scan_notice};
use serde_json::json;
use std::{env, fs, path::Path, process};
#[test]
fn recommends_only_comparable_intact_duplicates() {
    let low = json!({"id":"a","path":"a.mp4","problem":"","info":{"width":1280,"height":720,"duration":120}});
    let high = json!({"id":"b","path":"b.mp4","problem":"","info":{"width":1920,"height":1080,"duration":121}});
    let compare = |peer| {
        let mut group = json!({"kind":"related","files":[low,peer]});
        assess(&mut group);
        group["recommendation"].clone()
    };
    assert_eq!(
        compare(high.clone()),
        json!({"id":"b","reason":"resolution"})
    );
    let mut broken = high.clone();
    broken["problem"] = json!("损坏");
    assert_eq!(compare(broken), json!({"id":"a","reason":"integrity"}));
    for (key, value) in [
        ("path", json!("Film.Director's.Cut.mp4")),
        ("info", json!(null)),
        ("info", low["info"].clone()),
    ] {
        let mut peer = high.clone();
        peer[key] = value;
        assert!(compare(peer).is_null());
    }
    let mut group = json!({"kind":"exact","files":[low,high]});
    assess(&mut group);
    assert!(group["recommendation"].is_null());
    let mut peer = high;
    peer["info"]["duration"] = json!(121.01);
    assert!(compare(peer).is_null());
}

#[test]
fn explains_decisive_quality_and_avoids_cross_codec_bitrate_ranking() {
    let a = json!({"id":"a","problem":"","bytes":"100","info":{"width":1920,"height":1080,"duration":120,"video":"hevc"}});
    for (field, value, reason) in [
        ("hdr", json!("yes"), "hdr"),
        ("chinese", json!("yes"), "chinese_subtitles"),
        (
            "tracks",
            json!([{"kind":"audio","codec":"flac","channels":6}]),
            "lossless",
        ),
        ("video", json!("hevc"), "average_bitrate"),
        ("video", json!("h264"), ""),
    ] {
        let mut b = a.clone();
        b["id"] = json!("b");
        b["bytes"] = json!("80000000");
        b["info"][field] = value;
        let mut group = json!({"kind":"sample","files":[a,b]});
        assess(&mut group);
        if reason.is_empty() {
            assert!(group["recommendation"].is_null());
        } else {
            assert_eq!(group["recommendation"], json!({"id":"b","reason":reason}));
        }
    }
}

#[test]
fn counts_distinct_known_audio_languages_and_requires_dimensions() {
    let info = json!({"width":1280,"height":720,"duration":90});
    let files = [["jpn", "eng"], ["jpn", "jpn"], ["eng", "und"]].map(|languages| {
        let mut file = json!({"id":languages.join("-"),"problem":"","info":info});
        file["info"]["tracks"] =
            json!(languages.map(|language| json!({"kind":"audio","language":language})));
        file
    });
    let mut group = json!({"kind":"related","files":files});
    assess(&mut group);
    assert_eq!(
        group["recommendation"],
        json!({"id":"jpn-eng","reason":"audio_languages"})
    );
    let mut unknown = json!({"kind":"related","files":files});
    unknown["files"][1]["info"]["width"] = json!(0);
    assess(&mut unknown);
    assert!(unknown["recommendation"].is_null());
}

#[test]
fn keeps_template_syntax_separate_from_metadata() {
    for bad in [
        "",
        "{flat}{title}/file",
        "../{title}",
        "{title}/{bad}",
        "{title}{",
        "{title}}",
        "{title}}{tags}",
    ] {
        assert!(validate_template(bad).is_err(), "{bad}");
    }
    assert!(validate_template("{title}/{season}/{episode}").is_ok());
    assert_eq!(expand("{title} (HD)", |_| "{year}").unwrap(), "{year} (HD)");
    for bad in ["", "..", "/tmp", "a\\b", "a\n", "a/b"] {
        assert!(component(bad).is_err());
    }
}

#[test]
fn rejects_unsafe_lengths_and_nested_flat_templates() {
    assert!(component(&"a".repeat(256)).is_err());
    assert!(validate_template("{flat}{title}/film").is_err());
    assert!(validate_template(&format!("{}{{title}}", "a".repeat(200))).is_err());
    assert!(validate_template("a/b/c/d/e/f/{title}").is_err());
    assert!(validate_template("{flat}{title}").is_ok());
}

#[test]
fn skips_missing_singleton_and_zero_length_candidates() {
    for mut group in [
        json!({}),
        json!({"files":[{}]}),
        json!({"files":[{"info":{"duration":0}},{}]}),
    ] {
        assess(&mut group);
        assert!(group["recommendation"].is_null());
    }
}

#[test]
fn compares_distinct_track_labels_per_file_and_flags_older_scans() {
    let mut files = [
        json!({"info":{"trackLabels":["音轨 aac","音轨 aac","内封字幕 ass"],"sidecar":"unknown"}}),
        json!({"info":{"trackLabels":["内封字幕 ass"],"sidecar":"unknown"}}),
        json!({"info":null}),
    ];
    compare_tracks(&mut files);
    assert_eq!(files[0]["warnings"], json!(["本组仅此文件标有音轨 aac"]));
    assert_eq!(files[1]["warnings"], json!([]));
    assert_eq!(
        files[2]["warnings"],
        json!(["缺少轨道明细，请先核对原文件"])
    );
}

#[test]
fn renders_relative_paths_and_preserves_identity_without_touching_disk() {
    let release = || Release {
        original: "[Group] Original.1080p.x265.X265",
        parent: Some(Path::new("Film (2020) [tmdbid=12]/Season 02")),
        title: "Film",
        season: "2",
        episode: "4",
        year: "",
        quality: "HD",
        naming: "{flat}{title}",
        tmdb_id: Some("12"),
    };
    let build = |r| destination(r).map(|p| p.to_str().unwrap().to_owned());
    assert_eq!(
        build(release()).unwrap(),
        "[Group] Film (2020) [tmdbid=12].S02E04.1080p.x265"
    );
    assert!(
        build(Release {
            season: "",
            ..release()
        })
        .is_err()
    );
    assert!(
        build(Release {
            title: "../bad",
            ..release()
        })
        .is_err()
    );
    assert_eq!(
        build(Release {
            episode: "",
            ..release()
        })
        .unwrap(),
        "Film"
    );
    assert_eq!(
        build(Release {
            naming: "{title}.{quality}.{clean}",
            ..release()
        })
        .unwrap(),
        "Film/Season 2/Film.HD..S2E4"
    );
    assert_eq!(
        build(Release {
            naming: "{title}/{season}/{title}.{tags}",
            season: "",
            episode: "",
            ..release()
        })
        .unwrap(),
        "Film/Film.1080p.x265"
    );
    assert_eq!(
        build(Release {
            naming: "{flat}{title}.{season}.{episode}.{group}.{year}",
            year: "2021",
            tmdb_id: None,
            ..release()
        })
        .unwrap(),
        "Film.2.4.Group.2021"
    );
}

#[test]
fn warning_and_edition_analysis_remains_local_to_each_group() {
    let mut groups = [
        json!({"files":[{"path":"Film.extended.mkv","info":{"trackLabels":["A"],"sidecar":"yes"}},{"info":{"sidecar":"no","trackLabels":[]}}]}),
        json!({"files":[{"info":{"trackLabels":["A"]}}]}),
        json!({"files":null}),
    ];
    compare(&mut groups);
    assert_eq!(groups[0]["files"][0]["edition"], "extended");
    assert_eq!(
        groups[0]["files"][0]["warnings"].as_array().unwrap().len(),
        2
    );
    assert_eq!(
        groups[1]["files"][0]["warnings"],
        json!(["本组仅此文件标有A"])
    );
    assert!(groups[2]["files"].is_null());
}

#[test]
fn checks_year_hints_and_does_not_duplicate_existing_tags() {
    let episode = Release {
        original: "Film.1080p",
        parent: Some(Path::new("Film (2023)/Film (201)/Film (202x)")),
        title: "Film",
        season: "1",
        episode: "3",
        year: "",
        quality: "1080p",
        naming: "{flat}{title}.{quality}",
        tmdb_id: None,
    };
    let path = |item| destination(item).unwrap();
    assert_eq!(
        path(Release { ..episode }),
        Path::new("Film.1080p (2023).S01E03")
    );
    assert_eq!(
        path(Release {
            parent: None,
            ..episode
        }),
        Path::new("Film.1080p.S01E03")
    );
    assert_eq!(
        path(Release {
            naming: "{flat}{title} (2023)",
            ..episode
        }),
        Path::new("Film (2023).S01E03.1080p")
    );
    assert_eq!(
        path(Release {
            naming: "{flat}{title} [tmdbid=12]",
            tmdb_id: Some("12"),
            parent: None,
            ..episode
        }),
        Path::new("Film [tmdbid=12].S01E03.1080p")
    );
    assert_eq!(
        path(Release {
            naming: "{title}",
            episode: "",
            season: "",
            ..episode
        }),
        Path::new("Film/Film.1080p")
    );
    assert!(
        destination(Release {
            naming: "{title}/{year}/{title}",
            ..episode
        })
        .is_err()
    );
    assert!(
        destination(Release {
            naming: "{title}/{season}/{title}",
            season: " ",
            ..episode
        })
        .is_err()
    );
}

#[test]
fn organizes_verified_downloads_with_original_sources_and_localized_titles() {
    let root = Path::new("library");
    let source = Path::new("99.9 (2016) S02E01.mkv");
    let caption = Path::new("99.9 (2016) S02E01.zh.srt");
    for kind in ["series", "anime"] {
        let work = Work {
            kind,
            title: "99.9 -刑事专业律师-",
            season: 2,
        };
        let plan = work
            .organize(root, 1, source, vec![caption, Path::new("en.ass")])
            .unwrap();
        let folder = root.join("99.9 -刑事专业律师-/Season 02");
        assert_eq!(work.folder(root).unwrap(), folder);
        assert_eq!(plan.video, folder.join("99.9 -刑事专业律师- S02E01.mkv"));
        assert_eq!(
            plan.subtitles[0],
            (
                caption,
                folder.join("Subs/99.9 -刑事专业律师- S02E01.zh.srt")
            )
        );
        assert_eq!(
            plan.subtitles[1].1,
            folder.join("Subs/99.9 -刑事专业律师- S02E01.en.ass")
        );
    }
    let movie = Work {
        kind: "movie",
        title: "湖！",
        season: 1,
    };
    assert_eq!(movie.folder(root).unwrap(), root);
    assert_eq!(
        movie.organize(root, 1, source, vec![]).unwrap().video,
        root.join("湖！.mkv")
    );
    let private = Work {
        kind: "av",
        title: "AB-123",
        season: 1,
    };
    assert_eq!(
        private
            .organize(root, 1, source, vec![caption])
            .unwrap()
            .subtitles[0]
            .1,
        root.join("AB-123.zh.srt")
    );
    assert_eq!(title("anime", "湖！ (2025) [tmdbid=73]").unwrap(), "湖！");
    assert_eq!(title("anime", "(2025)").unwrap(), "(2025)");
    assert!(title("series", "../湖").is_err());
    assert!(
        Work {
            kind: "unknown",
            ..movie
        }
        .folder(root)
        .is_err()
    );
    let temp = env::temp_dir().join(format!("organizer-intake-{}", process::id()));
    fs::create_dir(&temp).unwrap();
    let work = temp.join("湖！");
    let season = Season {
        title: "湖！",
        year: "",
        number: 1,
    };
    fs::write(&work, "file").unwrap();
    assert!(season.folder(&temp).is_err());
    assert!(season.folder(&work).is_err());
    fs::remove_file(&work).unwrap();
    fs::create_dir_all(work.join("Season 1")).unwrap();
    fs::create_dir_all(work.join("Season 2")).unwrap();
    assert_eq!(season.folder(&temp).unwrap(), work.join("Season 1"));
    fs::create_dir_all(work.join("Season 01")).unwrap();
    assert!(season.folder(&temp).is_err());
    fs::remove_dir_all(temp).unwrap();
}

#[test]
fn matches_delivered_seasons_without_crossing_remakes() {
    let season = Season {
        title: "剧集",
        year: "2024",
        number: 0,
    };
    assert!(season.matches_season("特别篇") && season.matches_season("Specials"));
    assert!(!season.matches_season("S01"));
    assert!(season.delivered("剧集 (2024) [bangumiid=10]"));
    assert!(!season.delivered("剧集 (2023) [tmdbid=3]"));
    assert_eq!(season.default_name(), "Season 00");
    assert_eq!(season.episode_stem("1").unwrap(), "剧集 S00E01");
    assert_eq!(season.episode_stem("103").unwrap(), "剧集 S00E103");
    assert!(season.episode_stem("../2").is_err());
}

#[test]
fn intake_excludes_shared_paths_and_disc_members() {
    let mut v = super::naming::Arrival {
        trigger: "event",
        kind: "movie",
        episode: "",
        title: "Film",
        path: "/dir/a.mp4",
        problem: "",
        has_rule: false,
        shared: false,
    };
    assert!(v.organize());
    v.shared = true;
    assert!(!v.organize());
    v.shared = false;
    v.path = "/dir/BDMV/a.m2ts";
    assert!(!v.organize());
}

#[test]
fn directory_reuse_rejects_ambiguity_and_non_directories() {
    assert_eq!(super::naming::directory("First", &[]).unwrap(), "First");
    let names = [("Season 01".to_owned(), true), ("S01".to_owned(), false)];
    assert_eq!(
        super::naming::directory("First", &names[..1]).unwrap(),
        "Season 01"
    );
    assert!(super::naming::directory("First", &names[1..]).is_err());
    assert!(super::naming::directory("First", &names).is_err());
}

#[test]
fn distinguishes_root_private_moves_and_series_naming() {
    let mut file = json!({"provider":"av","library_provider":"auto","naming":"{flat}","episode":"01","series":"Show","title":"Part"});
    super::naming::prepare_file(&mut file);
    assert_eq!(file["title"], "Show");
    assert_eq!(file["kind"], "av");
    assert_eq!(file["preserve_stem"], true);
    let candidate = |at_root| {
        super::naming::Automatic {
            explicit: false,
            no_rule: true,
            enabled: true,
            default_library: true,
            other_action: false,
            structured: true,
            private: true,
            at_root,
        }
        .eligible()
    };
    assert!(candidate(true));
    assert!(!candidate(false));
    assert_eq!(super::naming::automatic_scope(true), "private");
    assert_eq!(super::naming::automatic_scope(false), "version");
}

#[test]
fn sample_comparison_respects_cuts_and_exclusions() {
    assert!(super::duplicates::sample(false, false, true, false, true));
    assert!(super::duplicates::sample(false, false, true, true, false));
    assert!(!super::duplicates::sample(false, true, true, true, true));
    assert!(!super::duplicates::sample(false, false, false, true, true));
}

#[test]
fn attachment_ignores_unsafe_language_components() {
    let tracks = [json!({"kind":"audio","codec":"aac","language":"../unsafe"})];
    let audio = super::naming::attachment(&tracks, 0, "id", |_| None).unwrap();
    assert_eq!(audio.suffix, "und.id-a0.mka");
}

#[test]
fn chinese_work_title_takes_precedence_over_parsed_series_in_flat_libraries() {
    for kind in ["movie", "series", "anime"] {
        let mut row = json!({"kind":kind,"naming":"{flat}{title}","library_language":"zh-CN",
            "episode":if kind=="movie"{""}else{"03"},"title":" 99.9 -刑事专业律师- ","series":"99 9","chinese_title":true});
        super::naming::prepare_file(&mut row);
        assert_eq!(row["title"], "99.9 -刑事专业律师-");
        assert_eq!(row["metadata_title"], true);
    }
    let mut row = json!({"kind":"series","naming":"{flat}{title}","library_language":"zh-CN",
        "episode":"03","title":null,"series":"99.9"});
    super::naming::prepare_file(&mut row);
    assert_eq!(row["title"], "99.9");
    assert_eq!(row["metadata_title"], false);
}

#[test]
fn per_library_templates_distinguish_rename_from_organizing_into_folders() {
    for kind in [
        "movie",
        "series",
        "anime",
        "documentary",
        "music",
        "novel",
        "comic",
    ] {
        validate_template(super::naming::library_template(kind)).unwrap();
    }
    let pattern = "{title} ({year})/Season {season}/{title}.S{season}E{episode}{clean}";
    let release = || Release {
        original: "[Team] Old.HD",
        parent: None,
        title: "月球",
        season: "01",
        episode: "02",
        quality: "",
        year: "2009",
        naming: pattern,
        tmdb_id: None,
    };
    assert_eq!(
        destination(release()).unwrap(),
        Path::new("月球 (2009)/Season 01/月球.S01E02")
    );
    assert_eq!(
        super::naming::rename(release()).unwrap(),
        Path::new("月球.S01E02")
    );
    assert_eq!(super::naming::private_template(pattern), pattern);
    assert!(!super::naming::default_intake(pattern));
    assert!(super::naming::default_intake(
        super::naming::library_template("anime")
    ));
    let mut invalid = release();
    invalid.title = "../escape";
    assert!(super::naming::rename(invalid).is_err());
}

#[test]
fn duplicate_flags_and_scan_messages_preserve_exclusions() {
    for known in [false, true] {
        for ignored in [false, true] {
            assert_eq!(duplicates::exact(known, ignored), known && !ignored);
            assert_eq!(duplicates::related(known, ignored), known && !ignored);
            assert_eq!(duplicates::versions(true, known, ignored), known || ignored);
            assert_eq!(
                duplicates::sample(ignored, false, true, known, false),
                !ignored && known
            );
        }
    }
    assert_eq!(scan_notice("failed", 1, false).unwrap().0, "扫描失败");
    assert_eq!(scan_notice("completed", 3, true).unwrap().0, "部分扫描");
    assert_eq!(
        scan_notice("completed", 3, false).unwrap().1,
        "扫描完成，共 3 个文件"
    );
    assert!(scan_notice("running", 0, true).is_none());
}

#[test]
fn plans_private_movies_and_episodes_without_changing_parent() {
    let item = |naming| Release {
        original: "Film",
        parent: None,
        title: "Film",
        season: "",
        episode: "",
        year: "",
        quality: "",
        naming,
        tmdb_id: None,
    };
    assert_eq!(naming::rename(item("{title}")).unwrap(), Path::new("Film"));
    assert_eq!(
        naming::private_template(naming::VIDEO_DEFAULT),
        "{title}/{title}{clean}"
    );
    assert_eq!(naming::intake_template("1"), "{title}");
    assert_eq!(
        naming::disambiguate("Film", "abcdefghi").unwrap(),
        "Film.abcdefgh"
    );
    for (pattern, intake, preserve, expected) in [
        (naming::VIDEO_DEFAULT, false, true, "raw"),
        (naming::VIDEO_DEFAULT, false, false, "Film"),
        (naming::intake_template(""), true, true, "raw"),
        ("{title}", true, true, "Film/Film"),
        ("{title}", true, false, "Film/Film"),
    ] {
        assert_eq!(
            naming::library_destination(item(pattern), intake, preserve, |_| Some("raw".into()))
                .unwrap(),
            Path::new(expected)
        );
    }
    let source = Path::new("/m/Show (2020)/Season 01/pilot.mkv");
    let season = Season {
        number: 1,
        title: "Show",
        year: "",
    };
    assert!(season.delivered("Show"));
    assert!(season.delivered("Show (2020)"));
    let mut private = item(naming::private_template("{title}"));
    private.title = "ABC-123_[4K]";
    private.original = "[example.test]@ABC-123_[4K]";
    assert_eq!(
        destination(private).unwrap(),
        Path::new("ABC-123_[4K]/ABC-123_[4K]")
    );
    assert!(
        Season {
            title: "Show",
            year: "2020",
            number: 1
        }
        .delivered("Show (2020)")
    );
    for (same, reserved, expected) in [
        (true, true, false),
        (false, true, true),
        (false, false, true),
    ] {
        assert_eq!(
            naming::conflict(same, reserved, || {
                assert!(!same && !reserved);
                Ok(true)
            })
            .unwrap(),
            expected
        );
    }
    let mut missing = json!({"title":"","series":"Fallback","naming":"{title}"});
    naming::prepare_file(&mut missing);
    assert_eq!(missing["title"], "Fallback");
    assert!(!season.delivered("Other (2020)"));
    assert_eq!(season.existing(source, Path::new("/m")), source.parent());
    assert!(season.existing(source, Path::new("/")).is_none());
    assert!(
        season
            .existing(Path::new("/m/Show/S02/a"), Path::new("/m"))
            .is_none()
    );
    assert!(matches!(
        naming::destination_plan(true, "1", "3", source, None),
        Ok(naming::Destination::Season(1, "pilot"))
    ));
    assert!(matches!(
        naming::destination_plan(false, "", "", source, Some(source)),
        Ok(naming::Destination::Planned(_))
    ));
    assert!(matches!(
        naming::destination_plan(true, "", "", source, None),
        Ok(naming::Destination::Default)
    ));
    for (intake, deleting, pattern, companions) in [
        (true, true, "", true),
        (false, true, "", false),
        (false, false, "", false),
        (false, false, naming::VIDEO_DEFAULT, true),
    ] {
        assert_eq!(naming::companions(intake, deleting, pattern), companions);
        assert_eq!(
            naming::needs_hint(pattern, intake, "1"),
            !intake && naming::flat(pattern)
        );
    }
    assert!(!naming::needs_hint(naming::VIDEO_DEFAULT, true, "1"));
    assert!(!naming::needs_hint(naming::VIDEO_DEFAULT, false, ""));
}

#[test]
fn auto_intake_requires_identified_unclaimed_titles() {
    let mut a = naming::Arrival {
        trigger: "cron",
        kind: "series",
        title: "Show",
        episode: "",
        path: "x",
        problem: "",
        has_rule: false,
        shared: false,
    };
    assert!(!a.organize());
    a.episode = "1";
    assert!(a.organize());
    a.has_rule = true;
    assert!(!a.organize());
    a.has_rule = false;
    a.title = "";
    assert!(!a.organize());
    a.title = "Show";
    a.problem = "damaged";
    assert!(!a.organize());
    for mut file in [
        json!({"provider":"av","title":"raw"}),
        json!({"library_provider":"av","title":"raw"}),
    ] {
        naming::prepare_file(&mut file);
        assert_eq!(file["kind"], "av");
    }
    for (pattern, episode, title) in [
        ("{title}", "2", "raw"),
        ("{flat}{title}", "", "raw"),
        ("{flat}{title}", "2", "Show"),
    ] {
        let mut file = json!({"kind":"anime","library_language":"en","series":"Show","episode":episode,"title":"raw","naming":pattern});
        naming::prepare_file(&mut file);
        assert_eq!(file["title"], title);
    }
}

#[test]
fn converts_text_subtitles_and_sanitizes_language_tags() {
    for (lang, expected) in [
        ("zh-Hans", "zh-Hans"),
        ("", "und"),
        ("zh/", "und"),
        ("12345678901234567", "und"),
    ] {
        let tracks = [
            json!({"kind":"video","codec":"h264"}),
            json!({"kind":"subtitle","codec":"ass","language":lang}),
            json!({"kind":"audio","codec":"aac","language":"en"}),
        ];
        let extract = |index| naming::attachment(&tracks, index, "id", |_| Some(("srt", "srt")));
        assert!(extract(0).is_none());
        assert!(!extract(2).unwrap().convert_text);
        let track = extract(1).unwrap();
        assert_eq!(track.suffix, format!("{expected}.id-s0.srt"));
        assert!(track.convert_text);
    }
}
