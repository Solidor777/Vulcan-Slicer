// SPDX-License-Identifier: GPL-3.0-only
//! Splits sorted tracks into the spans of each frame, and hands a frame's spans to the
//! aggregator.

use std::ops::Range;

use super::aggregate::{Aggregator, FrameWindow, Owner, runs, work_ns};
use super::{Span, Track};

/// A run of spans: the index of its track, and where the spans are in that track.
pub(crate) type Piece = (usize, Range<usize>);

/// The spans of a set of tracks, split by the frame they belong to.
pub(crate) struct Split<'a> {
    /// The tracks, each sorted by start and then depth.
    tracks: &'a [Track],
    /// The start of every frame, nanoseconds.
    frames: &'a [u64],
    /// Whether the first track is the thread that marks the frames.
    frame_track: bool,
    /// The pieces of each frame, by frame index. A track has at most one piece in a frame: its
    /// spans are sorted, so the top-level spans of one frame are neighbours.
    by_frame: Vec<Vec<Piece>>,
    /// The pieces that belong to no frame.
    unframed: Vec<Piece>,
    /// The pieces whose top-level scope is not among the spans.
    orphans: Vec<Piece>,
}

impl<'a> Split<'a> {
    /// Splits `tracks` over `frames`. With `frame_track` the first track is the frame thread.
    pub(crate) fn new(tracks: &'a [Track], frames: &'a [u64], frame_track: bool) -> Split<'a> {
        let mut split = Split {
            tracks,
            frames,
            frame_track,
            by_frame: vec![Vec::new(); frames.len()],
            unframed: Vec::new(),
            orphans: Vec::new(),
        };
        for (at, track) in tracks.iter().enumerate() {
            for run in runs(&track.spans, frames) {
                match run.owner {
                    Owner::Frame(index) => split.by_frame[index].push((at, run.range)),
                    Owner::Unframed => split.unframed.push((at, run.range)),
                    Owner::Orphan => split.orphans.push((at, run.range)),
                }
            }
        }
        split
    }

    /// The spans of `piece`.
    fn spans(&self, piece: &Piece) -> &'a [Span] {
        &self.tracks[piece.0].spans[piece.1.clone()]
    }

    /// The pieces of `pieces` with their track names. With `others` the frame thread's are left
    /// out.
    fn named(&self, pieces: &[Piece], others: bool) -> Vec<(&'a str, &'a [Span])> {
        pieces
            .iter()
            .filter(|piece| !(others && self.frame_track && piece.0 == 0))
            .map(|piece| (self.tracks[piece.0].name.as_str(), self.spans(piece)))
            .collect()
    }

    /// The frame thread's spans of the frame of `index`.
    fn frame_spans(&self, index: usize) -> &'a [Span] {
        self.by_frame[index]
            .iter()
            .find(|piece| self.frame_track && piece.0 == 0)
            .map_or(&[], |piece| self.spans(piece))
    }

    /// The pieces of the frame of `index`.
    pub(crate) fn pieces(&self, index: usize) -> &[Piece] {
        &self.by_frame[index]
    }

    /// The pieces whose top-level scope is not among the spans.
    pub(crate) fn orphans(&self) -> &[Piece] {
        &self.orphans
    }

    /// How many spans the frame of `index` has.
    pub(crate) fn len(&self, index: usize) -> usize {
        self.by_frame[index].iter().map(|piece| piece.1.len()).sum()
    }

    /// How long the frame of `index` worked, nanoseconds.
    pub(crate) fn work_ns(&self, index: usize) -> u64 {
        work_ns(self.frame_spans(index), self.frames[index])
    }

    /// Folds the whole frame of `index`, which runs until `next_ns`.
    pub(crate) fn fold_frame(&self, aggregator: &mut Aggregator, index: usize, next_ns: u64) {
        let window = FrameWindow {
            index,
            start_ns: self.frames[index],
            next_ns,
        };
        aggregator.ingest_frame(window, self.frame_spans(index));
        aggregator.ingest_others(index, &self.named(&self.by_frame[index], true));
    }

    /// Adds every span of the frame of `index` to a frame whose frame-thread part is folded.
    pub(crate) fn fold_late(&self, aggregator: &mut Aggregator, index: usize) {
        aggregator.ingest_others(index, &self.named(&self.by_frame[index], false));
    }

    /// Folds the spans that belong to no frame.
    pub(crate) fn fold_unframed(&self, aggregator: &mut Aggregator) {
        aggregator.ingest_unframed(&self.named(&self.unframed, false));
    }
}

/// Removes `pieces` from `tracks`. The pieces of one track do not overlap.
pub(crate) fn remove(tracks: &mut [Track], mut pieces: Vec<Piece>) {
    pieces.sort_by_key(|piece| (piece.0, piece.1.start));
    let mut pieces = pieces.into_iter().peekable();
    for (at, track) in tracks.iter_mut().enumerate() {
        if pieces.peek().is_none_or(|piece| piece.0 != at) {
            continue;
        }
        let mut kept = Vec::with_capacity(track.spans.len());
        let mut from = 0;
        while let Some((_, range)) = pieces.next_if(|piece| piece.0 == at) {
            kept.extend_from_slice(&track.spans[from..range.start]);
            from = range.end;
        }
        kept.extend_from_slice(&track.spans[from..]);
        track.spans = kept;
    }
}
