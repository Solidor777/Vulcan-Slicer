// SPDX-License-Identifier: GPL-3.0-only
//! The interface toolkit's own timers, recorded as scopes of the group `toolkit`.
//!
//! The toolkit marks its steps (running the interface, tessellating, waiting for the next screen
//! image, submitting, presenting) through the `profiling` crate, which a build with the `profile`
//! feature makes emit `tracing` spans. [`toolkit_timers`] is a `tracing` layer that opens a
//! recorder scope when such a span is entered and closes it when the span is left, so the
//! toolkit's steps nest with the program's own scopes on the thread they run on.
//!
//! Scopes are recorded for a frame only. The window marks a frame from inside toolkit spans that
//! are already entered; [`begin_frame`] opens their scopes at the mark, and recording stops when
//! the outermost of them is left. A toolkit span of a window event that draws no frame opens no
//! scope, so the time between two frames holds no scope of the frame thread and counts as wait.
//!
//! Hidden coupling: spans are entered and left on one thread in last-in, first-out order, which is
//! how the toolkit's scope guards behave.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id};
use tracing::{Metadata, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::LookupSpan;
use vulcan_prof::{ScopeGuard, Site};

use crate::prof::TOOLKIT;

#[cfg(test)]
mod tests;

/// The crates of the toolkit whose spans are recorded: a span's target is its module path, and
/// each of these is the start of a crate name.
const TARGETS: [&str; 2] = ["eframe", "egui"];

/// The name of the span the toolkit's function timer makes. The function's path is the span's
/// message.
const FUNCTION_SPAN: &str = "function_scope";

/// The field of the event the toolkit sends as its own frame mark. The window marks its frames
/// itself, so the event is used for nothing.
const FRAME_MARK_FIELD: &str = "tracy.frame_mark";

/// Whether `metadata` is of a toolkit crate.
fn of_toolkit(metadata: &Metadata<'_>) -> bool {
    TARGETS
        .iter()
        .any(|target| metadata.target().starts_with(target))
}

/// Whether `metadata` describes a timer of the toolkit: one of its spans, or its frame mark. A
/// log leaves these out; they are not messages.
pub fn is_toolkit_timer(metadata: &Metadata<'_>) -> bool {
    of_toolkit(metadata)
        && (metadata.is_span() || metadata.fields().field(FRAME_MARK_FIELD).is_some())
}

/// The layer that records the toolkit's spans as scopes of the group `toolkit`.
pub fn toolkit_timers<S>() -> impl Layer<S>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    ToolkitTimers::default().with_filter(filter_fn(|metadata| {
        metadata.is_span() && of_toolkit(metadata)
    }))
}

/// Opens a scope for every toolkit span that is entered on the calling thread, outermost first,
/// and for every span entered inside them until the outermost is left. Does nothing when no
/// toolkit span is entered.
pub(crate) fn begin_frame() {
    OPEN.with(|open| open.borrow_mut().begin_frame());
}

thread_local! {
    /// The toolkit spans entered on this thread, outermost first.
    static OPEN: RefCell<Stack> = const { RefCell::new(Stack::new()) };
}

/// One entered span.
struct Open {
    /// The span's id.
    span: u64,
    /// The site of the span's scope.
    site: &'static Site,
    /// The span's scope; `None` for a span entered outside a frame.
    guard: Option<ScopeGuard>,
}

/// The spans entered on one thread, outermost first.
struct Stack {
    /// The entered spans.
    open: Vec<Open>,
    /// Whether a span that is entered opens a scope.
    in_frame: bool,
}

impl Stack {
    /// A stack with no span, outside a frame.
    const fn new() -> Stack {
        Stack {
            open: Vec::new(),
            in_frame: false,
        }
    }

    /// Notes that `span` was entered, and opens its scope inside a frame.
    fn enter(&mut self, span: u64, site: &'static Site) {
        let guard = self.in_frame.then(|| ScopeGuard::enter(&TOOLKIT, site));
        self.open.push(Open { span, site, guard });
    }

    /// Closes the scope of `span` and of every span entered after it, innermost first. The frame
    /// ends when no span is left.
    fn exit(&mut self, span: u64) {
        let Some(at) = self.open.iter().rposition(|open| open.span == span) else {
            return;
        };
        while self.open.len() > at {
            self.open.pop();
        }
        self.in_frame &= !self.open.is_empty();
    }

    /// Opens the scope of every span that has none, outermost first.
    fn begin_frame(&mut self) {
        self.in_frame = !self.open.is_empty();
        for open in &mut self.open {
            if open.guard.is_none() {
                open.guard = Some(ScopeGuard::enter(&TOOLKIT, open.site));
            }
        }
    }
}

/// The site of a span, kept with the span from its creation.
struct SpanSite(&'static Site);

/// The layer: it gives every span a site when the span is made, and opens and closes the site's
/// scope as the span is entered and left.
#[derive(Default)]
struct ToolkitTimers {
    /// The site of each place in the toolkit that makes a span. A site lives as long as the
    /// process, as a scope's site must; the toolkit has a fixed number of such places.
    sites: Mutex<HashMap<tracing::callsite::Identifier, &'static Site>>,
}

impl ToolkitTimers {
    /// The site of the place that makes the span of `attributes`.
    fn site(&self, attributes: &Attributes<'_>) -> &'static Site {
        let callsite = attributes.metadata().callsite();
        let mut sites = self.sites.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(site) = sites.get(&callsite).copied() {
            return site;
        }
        let name = scope_name(&span_label(attributes));
        let tagged = format!("{}{name}", vulcan_prof::NAME_TAG);
        let site: &'static Site =
            Box::leak(Box::new(Site::new(Box::leak(tagged.into_boxed_str()))));
        sites.insert(callsite, site);
        site
    }
}

impl<S> Layer<S> for ToolkitTimers
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, attributes: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        if let Some(span) = ctx.span(id) {
            span.extensions_mut()
                .insert(SpanSite(self.site(attributes)));
        }
    }

    fn on_enter(&self, id: &Id, ctx: Context<'_, S>) {
        let site = ctx
            .span(id)
            .and_then(|span| span.extensions().get::<SpanSite>().map(|site| site.0));
        if let Some(site) = site {
            OPEN.with(|open| open.borrow_mut().enter(id.into_u64(), site));
        }
    }

    fn on_exit(&self, id: &Id, _ctx: Context<'_, S>) {
        OPEN.with(|open| open.borrow_mut().exit(id.into_u64()));
    }
}

/// What the toolkit calls the span of `attributes`: the function's path for a function timer, the
/// span's name otherwise.
fn span_label(attributes: &Attributes<'_>) -> String {
    let name = attributes.metadata().name();
    if name != FUNCTION_SPAN {
        return name.to_owned();
    }
    let mut message = Message(None);
    attributes.record(&mut message);
    message.0.unwrap_or_else(|| name.to_owned())
}

/// Reads the message of a span.
struct Message(Option<String>);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0 = Some(format!("{value:?}"));
        }
    }
}

/// The scope name for the toolkit's `label`, which is a path such as `Queue::submit` or plain
/// words: the last two parts of the path joined by a dot, each in lower case with every run of
/// characters that are not letters or digits as one underscore. A part that names a closure is
/// left out. A scope name is lower-case text with no white space.
fn scope_name(label: &str) -> String {
    let mut parts: Vec<String> = label
        .rsplit("::")
        .filter(|part| !part.starts_with('{'))
        .map(part_name)
        .filter(|part| !part.is_empty())
        .take(2)
        .collect();
    parts.reverse();
    if parts.is_empty() {
        "unnamed".to_owned()
    } else {
        parts.join(".")
    }
}

/// One part of a path in lower case, with every run of characters that are not letters or digits
/// as one underscore and none at either end.
fn part_name(part: &str) -> String {
    let mut name = String::new();
    for character in part.chars() {
        if character.is_ascii_alphanumeric() {
            name.push(character.to_ascii_lowercase());
        } else if !name.is_empty() && !name.ends_with('_') {
            name.push('_');
        }
    }
    name.trim_end_matches('_').to_owned()
}
