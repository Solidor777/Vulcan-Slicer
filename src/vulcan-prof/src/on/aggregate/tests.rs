// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the folding of spans into frames, on hand-made spans.

use super::{Aggregator, FRAME_ROOT, Folded, FrameWindow, Key, Owner, UNFRAMED_ROOT, runs};
use crate::on::Span;

/// Nanoseconds in a millisecond.
const MS: u64 = 1_000_000;

/// A span of name id `name` at `depth`, from `start` to `end` milliseconds.
pub(crate) fn span(name: u32, depth: u16, start: u64, end: u64) -> Span {
    Span {
        name,
        depth,
        start_ns: start * MS,
        len_ns: (end - start) * MS,
    }
}

/// Folds `tracks` (the first is the frame thread when there are marks) over the frames that
/// start at `marks` milliseconds, in the frame order `order` gives; the session ends at `end`
/// milliseconds.
pub(crate) fn fold_in(
    marks: &[u64],
    end: u64,
    tracks: &[(&str, Vec<Span>)],
    order: &[usize],
) -> Folded {
    let frames: Vec<u64> = marks.iter().map(|mark| mark * MS).collect();
    let split: Vec<_> = tracks
        .iter()
        .map(|(_, spans)| runs(spans, &frames))
        .collect();
    let of = |owner: Owner, from: usize| -> Vec<(&str, &[Span])> {
        (from..tracks.len())
            .flat_map(|track| {
                split[track]
                    .iter()
                    .filter(move |run| run.owner == owner)
                    .map(move |run| (tracks[track].0, &tracks[track].1[run.range.clone()]))
            })
            .collect()
    };
    let mut aggregator = Aggregator::new();
    aggregator.ingest_unframed(&of(Owner::Unframed, 0));
    for &index in order {
        let window = FrameWindow {
            index,
            start_ns: frames[index],
            next_ns: frames.get(index + 1).copied().unwrap_or(end * MS),
        };
        let main = split[0]
            .iter()
            .find(|run| run.owner == Owner::Frame(index))
            .map_or(&[][..], |run| &tracks[0].1[run.range.clone()]);
        aggregator.ingest_others(index, &of(Owner::Frame(index), 1));
        aggregator.ingest_frame(window, main);
    }
    aggregator.finish(frames.len())
}

/// Folds every frame in order.
pub(crate) fn fold(marks: &[u64], end: u64, tracks: &[(&str, Vec<Span>)]) -> Folded {
    let order: Vec<usize> = (0..marks.len()).collect();
    fold_in(marks, end, tracks, &order)
}

/// The index of the node reached from `root` through `path`.
fn node(folded: &Folded, root: usize, path: &[Key]) -> usize {
    path.iter().fold(root, |at, key| {
        *folded.nodes[at]
            .children
            .iter()
            .find(|child| folded.nodes[**child].key == *key)
            .unwrap_or_else(|| panic!("no node {key:?}"))
    })
}

#[test]
fn a_frame_ends_at_its_last_main_thread_span() {
    let main = vec![span(0, 0, 0, 10), span(1, 0, 20, 30)];
    let folded = fold(&[0, 100], 150, &[("main", main)]);
    assert_eq!(folded.rows[0].work_ns, 30 * MS);
    assert_eq!(folded.rows[0].wait_ns, 70 * MS);
    assert_eq!(folded.rows[1].work_ns, 0);
    assert_eq!(folded.rows[1].wait_ns, 50 * MS);
}

#[test]
fn a_worker_span_belongs_to_the_frame_it_starts_in() {
    let main = vec![span(0, 0, 0, 10), span(0, 0, 100, 110)];
    let worker = vec![span(1, 0, 90, 140), span(2, 1, 120, 130)];
    let folded = fold(&[0, 100], 200, &[("main", main), ("worker", worker)]);
    let track = node(&folded, FRAME_ROOT, &[Key::Track("worker".to_owned())]);
    let step = node(&folded, track, &[Key::Scope(1)]);
    let inner = node(&folded, step, &[Key::Scope(2)]);
    assert_eq!(folded.rows[0].cell(step).unwrap().total_ns, 50 * MS);
    assert_eq!(folded.rows[0].cell(inner).unwrap().total_ns, 10 * MS);
    assert_eq!(folded.rows[0].cell(track).unwrap().total_ns, 50 * MS);
    assert!(folded.rows[1].cell(step).is_none());
    assert_eq!(folded.nodes[step].stats.worst, Some(0));
}

#[test]
fn same_path_spans_merge_and_self_time_excludes_children() {
    let main = vec![
        span(0, 0, 0, 10),
        span(1, 1, 2, 6),
        span(0, 0, 20, 26),
        span(1, 1, 21, 23),
    ];
    let folded = fold(&[0], 100, &[("main", main)]);
    let render = node(&folded, FRAME_ROOT, &[Key::Scope(0)]);
    let upload = node(&folded, render, &[Key::Scope(1)]);
    assert_eq!(folded.nodes[render].stats.calls, 2);
    assert_eq!(folded.nodes[render].stats.total_ns, 16 * MS);
    assert_eq!(folded.nodes[render].stats.min_ns, 6 * MS);
    assert_eq!(folded.nodes[render].stats.max_ns, 10 * MS);
    assert_eq!(folded.nodes[upload].stats.calls, 2);
    assert_eq!(folded.nodes[upload].stats.total_ns, 6 * MS);
    assert_eq!(folded.nodes[render].children, vec![upload]);
}

#[test]
fn not_covered_is_work_minus_main_top_level_time() {
    let main = vec![span(0, 0, 2, 10), span(1, 0, 14, 30)];
    let folded = fold(&[0], 100, &[("main", main)]);
    let not_covered = node(&folded, FRAME_ROOT, &[Key::NotCovered]);
    assert_eq!(folded.rows[0].work_ns, 30 * MS);
    assert_eq!(folded.rows[0].cell(not_covered).unwrap().total_ns, 6 * MS);
    assert_eq!(folded.nodes[not_covered].stats.total_ns, 6 * MS);
    assert_eq!(folded.nodes[FRAME_ROOT].stats.calls, 1);
    assert_eq!(folded.nodes[FRAME_ROOT].stats.total_ns, 30 * MS);
}

#[test]
fn worst_frame_is_the_frame_of_the_longest_single_call() {
    let main = vec![
        span(0, 0, 0, 5),
        span(0, 0, 100, 103),
        span(0, 0, 104, 112),
        span(0, 0, 200, 206),
    ];
    let folded = fold(&[0, 100, 200], 300, &[("main", main)]);
    let scope = node(&folded, FRAME_ROOT, &[Key::Scope(0)]);
    assert_eq!(folded.nodes[scope].stats.worst, Some(1));
    assert_eq!(folded.nodes[scope].stats.max_ns, 8 * MS);
    assert_eq!(folded.nodes[FRAME_ROOT].stats.worst, Some(1));
    assert_eq!(folded.nodes[FRAME_ROOT].stats.max_ns, 12 * MS);
}

#[test]
fn spans_before_the_first_mark_fall_under_none() {
    let main = vec![span(0, 0, 0, 40), span(1, 0, 50, 60)];
    let folded = fold(&[50], 100, &[("main", main)]);
    let track = node(&folded, UNFRAMED_ROOT, &[Key::Track("main".to_owned())]);
    let early = node(&folded, track, &[Key::Scope(0)]);
    assert_eq!(folded.nodes[early].stats.total_ns, 40 * MS);
    assert_eq!(folded.nodes[early].stats.worst, None);
    assert_eq!(folded.nodes[UNFRAMED_ROOT].stats.calls, 1);
    assert_eq!(folded.nodes[UNFRAMED_ROOT].stats.total_ns, 40 * MS);
    let framed = node(&folded, FRAME_ROOT, &[Key::Scope(1)]);
    assert_eq!(folded.nodes[framed].stats.total_ns, 10 * MS);
}

#[test]
fn no_marks_at_all_gives_zero_frames_and_a_full_summary() {
    let main = vec![span(0, 0, 0, 10), span(1, 1, 1, 4)];
    let worker = vec![span(2, 0, 5, 9)];
    let folded = fold(&[], 100, &[("main", main), ("worker", worker)]);
    assert!(folded.rows.is_empty());
    assert_eq!(folded.nodes[FRAME_ROOT].stats.calls, 0);
    let main_track = node(&folded, UNFRAMED_ROOT, &[Key::Track("main".to_owned())]);
    let outer = node(&folded, main_track, &[Key::Scope(0)]);
    let inner = node(&folded, outer, &[Key::Scope(1)]);
    let worker_track = node(&folded, UNFRAMED_ROOT, &[Key::Track("worker".to_owned())]);
    let step = node(&folded, worker_track, &[Key::Scope(2)]);
    assert_eq!(folded.nodes[outer].stats.total_ns, 10 * MS);
    assert_eq!(folded.nodes[inner].stats.total_ns, 3 * MS);
    assert_eq!(folded.nodes[step].stats.total_ns, 4 * MS);
    assert_eq!(folded.nodes[UNFRAMED_ROOT].stats.calls, 2);
    assert_eq!(folded.nodes[UNFRAMED_ROOT].stats.total_ns, 14 * MS);
    assert_eq!(folded.nodes[UNFRAMED_ROOT].stats.min_ns, 4 * MS);
    assert_eq!(folded.nodes[UNFRAMED_ROOT].stats.max_ns, 10 * MS);
}

#[test]
fn ingesting_frames_out_of_order_gives_the_same_result() {
    let main = vec![
        span(0, 0, 0, 5),
        span(1, 1, 1, 2),
        span(2, 0, 100, 109),
        span(0, 0, 200, 203),
    ];
    let worker = vec![span(3, 0, 50, 120), span(3, 0, 210, 220)];
    let tracks = [("main", main), ("worker", worker)];
    let in_order = fold_in(&[0, 100, 200], 300, &tracks, &[0, 1, 2]);
    let shuffled = fold_in(&[0, 100, 200], 300, &tracks, &[2, 0, 1]);
    assert_eq!(in_order.rows.len(), 3);
    for index in 0..3 {
        assert_eq!(in_order.rows[index].work_ns, shuffled.rows[index].work_ns);
        assert_eq!(in_order.rows[index].wait_ns, shuffled.rows[index].wait_ns);
    }
    let stats = |folded: &Folded, path: &[Key]| folded.nodes[node(folded, FRAME_ROOT, path)].stats;
    for path in [
        vec![Key::Scope(0)],
        vec![Key::Scope(0), Key::Scope(1)],
        vec![Key::Scope(2)],
        vec![Key::Track("worker".to_owned()), Key::Scope(3)],
        vec![Key::NotCovered],
        vec![],
    ] {
        assert_eq!(stats(&in_order, &path), stats(&shuffled, &path), "{path:?}");
    }
}

#[test]
fn a_span_whose_top_level_scope_is_missing_is_an_orphan() {
    let spans = vec![span(0, 0, 0, 10), span(1, 1, 2, 4), span(1, 1, 20, 24)];
    let split = runs(&spans, &[0]);
    assert_eq!(split.len(), 2);
    assert_eq!(split[0].owner, Owner::Frame(0));
    assert_eq!(split[0].range, 0..2);
    assert_eq!(split[1].owner, Owner::Orphan);
    assert_eq!(split[1].range, 2..3);
}

/// The GPU can report the same time for the start and the end of a short draw.
#[test]
fn a_span_of_no_length_at_the_end_of_its_parent_belongs_to_it() {
    let spans = [span(0, 0, 0, 5), span(1, 1, 0, 5), span(1, 1, 5, 5)];
    let split = runs(&spans, &[0]);
    assert_eq!(split.len(), 1, "{split:?}");
    assert_eq!(split[0].owner, Owner::Frame(0));
    let folded = fold(&[0], 6, &[("main", spans.to_vec())]);
    let inner = node(&folded, FRAME_ROOT, &[Key::Scope(0), Key::Scope(1)]);
    assert_eq!(folded.nodes[inner].stats.calls, 2);
}

#[test]
fn spans_added_to_a_folded_frame_add_to_its_row() {
    let mut aggregator = Aggregator::new();
    let window = FrameWindow {
        index: 0,
        start_ns: 0,
        next_ns: 100 * MS,
    };
    aggregator.ingest_frame(window, &[span(0, 0, 0, 10)]);
    aggregator.ingest_others(0, &[("gpu", &[span(1, 0, 4, 6)])]);
    aggregator.ingest_others(0, &[("gpu", &[span(1, 0, 7, 10)])]);
    let folded = aggregator.finish(1);
    let track = node(&folded, FRAME_ROOT, &[Key::Track("gpu".to_owned())]);
    let paint = node(&folded, track, &[Key::Scope(1)]);
    assert_eq!(folded.rows[0].work_ns, 10 * MS);
    assert_eq!(folded.rows[0].cell(paint).unwrap().calls, 2);
    assert_eq!(folded.rows[0].cell(paint).unwrap().total_ns, 5 * MS);
    assert_eq!(folded.rows[0].cell(track).unwrap().total_ns, 5 * MS);
    assert_eq!(folded.nodes[paint].stats.max_ns, 3 * MS);
}
