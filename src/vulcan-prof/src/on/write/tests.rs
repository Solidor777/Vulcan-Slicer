// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the profile text.

use super::{Header, render};
use crate::on::aggregate::tests::{fold, fold_in, span};
use crate::on::{Dump, Span, Track};

/// The sample profile the layout test compares with. The viewer's tests read the same file, so
/// the writer and the viewer cannot drift apart.
const SAMPLE: &str = include_str!("sample-profile.txt");

/// The group and scope name of every name id.
type Names = Vec<(&'static str, &'static str)>;

/// Tracks by name, each with its spans.
type Tracks = Vec<(&'static str, Vec<Span>)>;

/// A header for a release build that recorded every group.
fn header() -> Header {
    Header {
        release: true,
        groups: None,
        scope_cost_ns: 31,
        gpu_timing: "yes",
        frames_without_spans: 0,
        groups_not_seen: Vec::new(),
    }
}

/// A span of name id `name` at `depth`, from `start` to `end` microseconds.
fn micro(name: u32, depth: u16, start: u64, end: u64) -> Span {
    Span {
        name,
        depth,
        start_ns: start * 1_000,
        len_ns: (end - start) * 1_000,
    }
}

/// A dump of `tracks` with name ids `names`, started at 0.
fn dump(names: &[(&str, &str)], tracks: &[(&str, Vec<Span>)]) -> Dump {
    Dump {
        names: names
            .iter()
            .map(|(group, name)| ((*group).to_owned(), (*name).to_owned()))
            .collect(),
        tracks: tracks
            .iter()
            .map(|(name, spans)| Track {
                name: (*name).to_owned(),
                spans: spans.clone(),
            })
            .collect(),
        started_ns: 0,
    }
}

/// The sample session: a load before the first frame, three frames with interface and render
/// work, a worker whose second step runs past a frame mark, and two GPU spans.
fn sample() -> (Names, Tracks) {
    let names = vec![
        ("io", "io.load"),
        ("ui", "interface"),
        ("ui", "draw"),
        ("render", "render"),
        ("render", "view3d.prepare"),
        ("sim", "physics"),
        ("sim", "solver.step"),
        ("gpu", "view3d.paint"),
    ];
    let main = vec![
        micro(0, 0, 2_000, 8_500),
        micro(1, 0, 10_000, 14_250),
        micro(2, 1, 11_000, 13_000),
        micro(3, 0, 15_000, 16_000),
        micro(4, 1, 15_100, 15_900),
        micro(1, 0, 30_000, 33_000),
        micro(2, 1, 30_500, 32_500),
        micro(3, 0, 33_500, 34_000),
        micro(4, 1, 33_600, 33_900),
        micro(1, 0, 50_000, 51_000),
    ];
    let worker = vec![
        micro(5, 0, 12_000, 21_000),
        micro(6, 1, 13_000, 20_000),
        micro(5, 0, 25_000, 39_000),
        micro(6, 1, 26_000, 38_000),
    ];
    let gpu = vec![micro(7, 0, 16_000, 18_000), micro(7, 0, 36_000, 37_500)];
    (
        names,
        vec![("main", main), ("vulcan-sim", worker), ("gpu", gpu)],
    )
}

/// The text of the sample session.
fn sample_text() -> String {
    let (names, tracks) = sample();
    let marks = [10, 30, 50];
    let folded = fold(&marks, 70, &tracks);
    render(&dump(&names, &tracks), &folded, &header())
}

#[test]
fn the_file_matches_the_documented_layout() {
    assert_eq!(sample_text(), SAMPLE.replace("\r\n", "\n"));
}

#[test]
fn section_line_numbers_point_at_their_headings() {
    let text = sample_text();
    let lines: Vec<&str> = text.lines().collect();
    let places = lines[3].strip_prefix("# sections: ").unwrap();
    let mut seen = 0;
    for place in places.split("; ") {
        let (name, line) = place.split_once(' ').unwrap();
        let line: usize = line.parse().unwrap();
        let heading = lines[line - 1];
        let starts = if name == "slowest" {
            "# slowest frames".to_owned()
        } else {
            format!("# {name}")
        };
        assert!(heading.starts_with(&starts), "{name}: {heading}");
        assert_eq!(lines[line - 2], "", "a blank line comes before {name}");
        seen += 1;
    }
    assert_eq!(seen, 6);
}

#[test]
fn a_zero_value_prints_as_0_and_a_time_with_three_decimals() {
    let text = sample_text();
    let frames: Vec<&str> = text
        .lines()
        .skip_while(|line| !line.starts_with("# frames (ms)"))
        .skip(2)
        .take_while(|line| !line.is_empty())
        .collect();
    assert_eq!(frames.len(), 3);
    // Frame 2 has interface work only: no draw, no render, no worker step, no GPU span.
    assert_eq!(
        frames[2],
        "2 50.000000 1.000 19.000 1.000 0 0 0 0 0 0 0 0 0"
    );
}

#[test]
fn span_starts_are_deltas_per_thread() {
    let text = sample_text();
    let spans: Vec<&str> = text
        .lines()
        .skip_while(|line| !line.starts_with("# spans"))
        .skip(1)
        .collect();
    assert_eq!(spans[0], "0 0 0 2000000 6500000");
    assert_eq!(spans[1], "0 1 0 8000000 4250000");
    assert_eq!(spans[2], "0 2 1 1000000 2000000");
    // The first span of the second thread is measured from the session's start again.
    assert_eq!(spans[10], "1 5 0 12000000 9000000");
    assert_eq!(spans[14], "2 7 0 16000000 2000000");
    assert_eq!(spans.len(), 16);
}

#[test]
fn the_ten_slowest_frames_are_kept_by_work_time() {
    // Twelve frames 100 ms apart; frame i works i + 1 ms, except frame 3, which works 40 ms.
    let marks: Vec<u64> = (0..12).map(|index| index * 100).collect();
    let main: Vec<Span> = (0..12)
        .map(|index| {
            let work = if index == 3 { 40 } else { index + 1 };
            span(0, 0, index * 100, index * 100 + work)
        })
        .collect();
    let tracks = [("main", main)];
    let folded = fold(&marks, 1_200, &tracks);
    let text = render(&dump(&[("ui", "interface")], &tracks), &folded, &header());
    let slowest: Vec<&str> = text
        .lines()
        .skip_while(|line| !line.starts_with("# slowest frames"))
        .take_while(|line| !line.is_empty())
        .filter(|line| line.starts_with("frame ") || line.starts_with('#'))
        .collect();
    assert_eq!(slowest[0], "# slowest frames (10): scope calls ms");
    assert_eq!(slowest[1], "frame 3 40.000");
    assert_eq!(slowest[2], "frame 11 12.000");
    assert_eq!(slowest[10], "frame 2 3.000");
    assert_eq!(slowest.len(), 11);
}

#[test]
fn groups_and_frames_without_spans_are_stated_in_the_header() {
    let (names, tracks) = sample();
    let marks = [10, 30, 50];
    let folded = fold(&marks, 70, &tracks);
    let header = Header {
        release: false,
        groups: Some(vec!["sim".to_owned(), "seam work".to_owned()]),
        scope_cost_ns: 80,
        gpu_timing: "unavailable",
        frames_without_spans: 2,
        groups_not_seen: vec!["seam work".to_owned()],
    };
    let text = render(&dump(&names, &tracks), &folded, &header);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines[1],
        "# build debug; groups sim,seam_work; scope cost 80 ns; gpu timing unavailable"
    );
    assert_eq!(
        lines[2],
        "# frames 3; frames without spans 2; groups not seen seam_work"
    );
}

#[test]
fn sibling_scopes_are_listed_in_the_order_they_first_ran() {
    // The name ids run against the order in time, as they do when another thread names a scope
    // first; and the later frame is folded first, as the span budget does.
    let names = [("ui", "late"), ("ui", "early"), ("ui", "outer")];
    let main = vec![
        span(2, 0, 0, 10),
        span(1, 1, 1, 2),
        span(0, 1, 3, 4),
        span(2, 0, 100, 110),
        span(0, 1, 101, 102),
    ];
    let tracks = [("main", main)];
    let marks = [0, 100];
    let folded = fold_in(&marks, 200, &tracks, &[1, 0]);
    let text = render(&dump(&names, &tracks), &folded, &header());
    let summary: Vec<&str> = text
        .lines()
        .skip_while(|line| !line.starts_with("# summary"))
        .skip(1)
        .take(4)
        .map(|line| line.split(" ui ").next().unwrap())
        .collect();
    assert_eq!(summary[1..], ["  outer", "    early", "    late"]);
    assert!(text.contains("\n# columns: outer outer/early outer/late [not-covered]\n"));
}

#[test]
fn an_empty_text_is_one_field() {
    assert_eq!(super::field(""), "_");
    assert_eq!(super::field("render worker"), "render_worker");
    assert_eq!(super::field("main"), "main");
}

#[test]
fn a_frame_start_is_written_to_the_nanosecond() {
    assert_eq!(super::exact_ms(0), "0");
    assert_eq!(super::exact_ms(10_000_000), "10.000000");
    assert_eq!(super::exact_ms(1_234_567), "1.234567");
    assert_eq!(super::exact_ms(190_000_123_456), "190000.123456");
}
