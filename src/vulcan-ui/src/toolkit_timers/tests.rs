// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the toolkit timers: spans made the way the toolkit makes them, read back through a
//! recording session. Sessions run one at a time in a process, and every test uses span names of
//! its own.

use tracing::Level;
use tracing_subscriber::layer::SubscriberExt;
use vulcan_prof::SessionConfig;

use super::{begin_frame, scope_name, toolkit_timers};

/// The lines of the summary of the profile `text`.
fn summary(text: &str) -> Vec<&str> {
    text.lines()
        .skip_while(|line| !line.starts_with("# summary"))
        .skip(1)
        .take_while(|line| !line.is_empty())
        .collect()
}

/// How deep the summary of `text` lists the scope `scope` of the toolkit group, in levels of
/// indentation; `None` when it does not list it.
fn depth_of(text: &str, scope: &str) -> Option<usize> {
    let wanted = format!("{scope} toolkit ");
    summary(text).iter().find_map(|line| {
        let rest = line.trim_start();
        rest.starts_with(&wanted)
            .then(|| (line.len() - rest.len()) / 2)
    })
}

#[test]
fn a_scope_name_is_the_last_two_parts_of_a_path_in_lower_case() {
    assert_eq!(scope_name("get_current_texture"), "get_current_texture");
    assert_eq!(scope_name("Queue::submit"), "queue.submit");
    assert_eq!(scope_name("a::b::Painter::paint_now"), "painter.paint_now");
    assert_eq!(scope_name("a::Painter::run::{{closure}}"), "painter.run");
    assert_eq!(scope_name("prepare callbacks"), "prepare_callbacks");
    assert_eq!(scope_name("<a::B as c::D>::run"), "d.run");
    assert_eq!(scope_name("::"), "unnamed");
}

/// Spans entered before the frame's mark get their scopes at the mark, spans entered after it
/// nest inside them, and a span that ended before the mark, a span after the outermost span of
/// the frame ended, and a span of another crate get none.
#[test]
fn toolkit_spans_are_scopes_from_the_frame_mark_until_the_outermost_ends() {
    let session = vulcan_prof::start(SessionConfig::default());
    let subscriber = tracing_subscriber::registry().with(toolkit_timers());
    tracing::subscriber::with_default(subscriber, || {
        let outer = tracing::span!(target: "eframe::fixture", Level::INFO, "Fixture::outer");
        let outer = outer.entered();
        tracing::span!(target: "egui::fixture", Level::INFO, "fixture early").in_scope(|| {});
        vulcan_prof::mark_frame();
        begin_frame();
        tracing::span!(
            target: "egui_wgpu::fixture",
            Level::INFO,
            "function_scope",
            "{}",
            "egui_wgpu::fixture::Fixture::inner"
        )
        .in_scope(|| {});
        tracing::span!(target: "other_crate", Level::INFO, "fixture foreign").in_scope(|| {});
        drop(outer);
        tracing::span!(target: "eframe::fixture", Level::INFO, "fixture stray").in_scope(|| {});
    });
    let text = session.finish().unwrap();
    let outer = depth_of(&text, "fixture.outer");
    assert!(outer.is_some(), "{text}");
    assert_eq!(
        depth_of(&text, "fixture.inner"),
        outer.map(|depth| depth + 1),
        "{text}"
    );
    for absent in ["fixture_early", "fixture_foreign", "fixture_stray"] {
        assert!(!text.contains(absent), "{absent}: {text}");
    }
}

/// A frame mark with no toolkit span entered starts no recording: a span after it is not a scope.
#[test]
fn a_frame_marked_outside_every_toolkit_span_records_no_toolkit_scope() {
    let session = vulcan_prof::start(SessionConfig::default());
    let subscriber = tracing_subscriber::registry().with(toolkit_timers());
    tracing::subscriber::with_default(subscriber, || {
        begin_frame();
        tracing::span!(target: "eframe::fixture", Level::INFO, "fixture lone").in_scope(|| {});
    });
    let text = session.finish().unwrap();
    assert!(!text.contains("fixture_lone"), "{text}");
}
