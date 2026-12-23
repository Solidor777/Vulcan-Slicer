// SPDX-License-Identifier: GPL-3.0-only
//! GPU time of groups of draw calls: timestamps written inside a render pass, read back some
//! frames later and recorded on the `gpu` track of the scope recorder.
//!
//! A [`GpuTimer`] owns one query set that every frame reuses. A frame's timestamps are resolved
//! by the first [`GpuTimer::begin_frame`] after its draws, into a read-back buffer that is mapped
//! when that frame's commands are submitted, and read by a later `begin_frame`. A span therefore
//! reaches the recorder two or more frames after its draws were issued: the frames painted last
//! before the window stops redrawing get their spans when it redraws again, and the last frames
//! before the window closes get none.
//!
//! A window skips a frame when it has no image to draw to, and the commands `begin_frame` added
//! are then never submitted: the frame they resolved has no GPU spans, and its read-back buffer
//! waits for a mapping that never comes. A buffer that has waited `STALE_FRAMES` timed frames is
//! replaced.
//!
//! A span's place on the track is processor time: the first timestamp of a frame is put at the
//! recorder's clock when its scope was opened, and every other timestamp of the frame keeps its
//! GPU distance from the first. Scopes of one frame therefore nest on the track as they nested
//! when they were opened.
//!
//! Hidden coupling: a scope ends before the next `begin_frame`, and the commands a
//! `begin_frame` records are submitted before the one after it.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use vulcan_prof::Site;

#[cfg(test)]
mod tests;

vulcan_prof::group!(GPU, "gpu");

/// The track GPU spans are recorded on.
const TRACK: &str = "gpu";

/// The timestamps one frame can write: two for each scope.
const QUERIES: u32 = 64;

/// The bytes of one resolved timestamp.
const STAMP_BYTES: u64 = wgpu::QUERY_SIZE as u64;

/// The frames whose timestamps can wait to be read at one time.
const SLOTS: usize = 4;

/// The timed frames after which a read-back buffer that still waits for its mapping is replaced:
/// twice `SLOTS`. A mapping that took longer than `SLOTS` frames would leave the timer without a
/// free buffer in any case, so a buffer that waits twice as long belongs to commands that were
/// never submitted.
const STALE_FRAMES: u64 = 2 * SLOTS as u64;

/// The state of a read-back buffer whose mapping has not finished.
const WAITING: u8 = 0;

/// The state of a read-back buffer that is mapped.
const MAPPED: u8 = 1;

/// The state of a read-back buffer whose mapping failed.
const FAILED: u8 = 2;

/// The device features the timer needs: timestamp queries, and timestamps inside a pass.
fn pass_timestamps() -> wgpu::Features {
    wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_PASSES
}

/// The features to ask a device for so that a [`GpuTimer`] can be made on it, given the features
/// `adapter` has: the two timestamp features when the adapter has both, none otherwise.
pub fn timer_features(adapter: wgpu::Features) -> wgpu::Features {
    if adapter.contains(pass_timestamps()) {
        pass_timestamps()
    } else {
        wgpu::Features::empty()
    }
}

/// A buffer one frame's resolved timestamps are copied to and mapped from.
fn read_back_buffer(device: &wgpu::Device) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("gpu timer read-back"),
        size: u64::from(QUERIES) * STAMP_BYTES,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    })
}

/// One scope of a frame: its site, its depth, and the query that holds its first timestamp. The
/// query after it holds its last.
#[derive(Debug)]
struct Mark {
    /// The scope's site.
    site: &'static Site,
    /// How many scopes were open when it opened.
    depth: u16,
    /// The index of the query of its first timestamp.
    begin: u32,
}

/// The scopes of the frame being painted.
#[derive(Debug, Default)]
struct Frame {
    /// The scopes that have ended, in ending order.
    marks: Vec<Mark>,
    /// The queries handed out.
    used: u32,
    /// The scopes open now.
    open: u16,
    /// The recorder's clock when the frame's first scope opened, nanoseconds.
    anchor_ns: u64,
}

/// A frame whose timestamps are on their way to a read-back buffer.
#[derive(Debug)]
struct Pending {
    /// The frame's scopes.
    marks: Vec<Mark>,
    /// The recorder's clock when the frame's first scope opened, nanoseconds.
    anchor_ns: u64,
    /// The bytes of the frame's timestamps in the buffer.
    bytes: u64,
    /// The count of timed frames when the frame was handed to the buffer.
    issued: u64,
    /// `WAITING`, `MAPPED` or `FAILED`, stored by the mapping callback.
    state: Arc<AtomicU8>,
}

/// One read-back buffer and the frame it holds.
#[derive(Debug)]
struct Slot {
    /// The buffer the resolved timestamps are copied to and mapped from.
    buffer: wgpu::Buffer,
    /// The frame in the buffer, or `None` when the buffer is free.
    pending: Option<Pending>,
}

/// What a timer changes while it runs.
#[derive(Debug)]
struct Inner {
    /// The frame being painted.
    frame: Frame,
    /// The read-back buffers.
    slots: Vec<Slot>,
    /// How many frames with at least one scope `begin_frame` has taken.
    timed_frames: u64,
    /// Whether a scope found the query set full. The first one is logged.
    scope_lost: bool,
    /// Whether a frame found every read-back buffer in use. The first one is logged.
    frame_lost: bool,
}

/// Measures the GPU time of groups of draw calls and records it with the scope recorder.
#[derive(Debug)]
pub struct GpuTimer {
    /// The device the buffers are made on.
    device: wgpu::Device,
    /// The timestamps of the frame being painted.
    queries: wgpu::QuerySet,
    /// The buffer a frame's timestamps are resolved into before they are copied to a slot.
    resolve: wgpu::Buffer,
    /// The length of one tick of a timestamp, nanoseconds.
    period_ns: f64,
    /// The frame being painted and the frames waiting to be read.
    inner: Mutex<Inner>,
}

impl GpuTimer {
    /// A timer on `device`, or `None` when the device was made without the features
    /// [`timer_features`] names.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<GpuTimer> {
        if !device.features().contains(pass_timestamps()) {
            return None;
        }
        let size = u64::from(QUERIES) * STAMP_BYTES;
        let queries = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("gpu timer queries"),
            ty: wgpu::QueryType::Timestamp,
            count: QUERIES,
        });
        let resolve = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gpu timer resolve"),
            size,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let slots = (0..SLOTS)
            .map(|_| Slot {
                buffer: read_back_buffer(device),
                pending: None,
            })
            .collect();
        Some(GpuTimer {
            device: device.clone(),
            queries,
            resolve,
            period_ns: f64::from(queue.get_timestamp_period()),
            inner: Mutex::new(Inner {
                frame: Frame::default(),
                slots,
                timed_frames: 0,
                scope_lost: false,
                frame_lost: false,
            }),
        })
    }

    /// The changing part of the timer. A panic while it was held leaves it usable.
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts a frame: records the timestamps of earlier frames that have been read back, and
    /// adds to `encoder` the commands that resolve the timestamps written since the last call.
    /// A second call before any scope opens does nothing, so every paint callback of a frame
    /// may call it.
    pub fn begin_frame(&self, encoder: &mut wgpu::CommandEncoder) {
        let mut inner = self.inner();
        let inner = &mut *inner;
        for slot in &mut inner.slots {
            self.collect(slot);
        }
        if inner.frame.used == 0 {
            return;
        }
        let frame = std::mem::take(&mut inner.frame);
        inner.timed_frames += 1;
        let now = inner.timed_frames;
        for slot in &mut inner.slots {
            let stale = slot
                .pending
                .as_ref()
                .is_some_and(|pending| pending.issued + STALE_FRAMES <= now);
            if stale {
                slot.buffer = read_back_buffer(&self.device);
                slot.pending = None;
            }
        }
        let Some(slot) = inner.slots.iter_mut().find(|slot| slot.pending.is_none()) else {
            if !inner.frame_lost {
                inner.frame_lost = true;
                tracing::debug!("GPU times of a frame are dropped: no read-back buffer is free");
            }
            return;
        };
        let bytes = u64::from(frame.used) * STAMP_BYTES;
        encoder.resolve_query_set(&self.queries, 0..frame.used, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &slot.buffer, 0, bytes);
        let state = Arc::new(AtomicU8::new(WAITING));
        let done = Arc::clone(&state);
        encoder.map_buffer_on_submit(&slot.buffer, wgpu::MapMode::Read, 0..bytes, move |result| {
            let mapped = if result.is_ok() { MAPPED } else { FAILED };
            done.store(mapped, Ordering::Release);
        });
        slot.pending = Some(Pending {
            marks: frame.marks,
            anchor_ns: frame.anchor_ns,
            bytes,
            issued: now,
            state,
        });
    }

    /// Records the frame in `slot` and frees the slot, when the slot's buffer has been mapped
    /// or its mapping has failed.
    fn collect(&self, slot: &mut Slot) {
        let Some(pending) = &slot.pending else {
            return;
        };
        match pending.state.load(Ordering::Acquire) {
            WAITING => return,
            MAPPED => {
                if let Ok(view) = slot.buffer.slice(..pending.bytes).get_mapped_range() {
                    self.record(pending, &view);
                }
                slot.buffer.unmap();
            }
            _ => {}
        }
        slot.pending = None;
    }

    /// Records the scopes of `pending` from `bytes`, its resolved timestamps.
    fn record(&self, pending: &Pending, bytes: &[u8]) {
        let stamps: Vec<u64> = bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|stamp| u64::from_le_bytes(*stamp))
            .collect();
        let ns = |ticks: u64| (ticks as f64 * self.period_ns) as u64;
        for mark in &pending.marks {
            let begin = stamps[mark.begin as usize];
            let end = stamps[mark.begin as usize + 1];
            vulcan_prof::record_track_span(
                TRACK,
                &GPU,
                mark.site,
                mark.depth,
                pending.anchor_ns + ns(begin.saturating_sub(stamps[0])),
                ns(end.saturating_sub(begin)),
            );
        }
    }

    /// Opens a GPU scope at `site` in `pass`: the draws recorded until the scope ends are timed
    /// as one span. Scopes nest. Nothing is timed when the running session does not record the
    /// `gpu` group, or when the frame has opened as many scopes as the query set holds.
    pub fn scope<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'_>,
        site: &'static Site,
    ) -> GpuScope<'a> {
        let mut scope = GpuScope {
            timer: self,
            mark: None,
        };
        if !GPU.recorded() {
            return scope;
        }
        let mut inner = self.inner();
        if inner.frame.used + 2 > QUERIES {
            if !inner.scope_lost {
                inner.scope_lost = true;
                tracing::debug!(
                    limit = QUERIES / 2,
                    "a frame opened more GPU scopes than can be timed; the rest are not timed"
                );
            }
            return scope;
        }
        let frame = &mut inner.frame;
        let begin = frame.used;
        if begin == 0 {
            frame.anchor_ns = vulcan_prof::now_ns();
        }
        frame.used += 2;
        let depth = frame.open;
        frame.open += 1;
        drop(inner);
        pass.write_timestamp(&self.queries, begin);
        scope.mark = Some(Mark { site, depth, begin });
        scope
    }

    /// The queries handed out in the frame being painted.
    #[cfg(test)]
    fn stamps_in_frame(&self) -> u32 {
        self.inner().frame.used
    }
}

/// One open GPU scope. It is timed only when [`GpuScope::end`] is called.
#[derive(Debug)]
#[must_use = "a GPU scope is timed only when it is ended"]
pub struct GpuScope<'a> {
    /// The timer the scope belongs to.
    timer: &'a GpuTimer,
    /// The scope, or `None` when it is not timed.
    mark: Option<Mark>,
}

impl GpuScope<'_> {
    /// Ends the scope in `pass`, the pass it was opened in.
    pub fn end(self, pass: &mut wgpu::RenderPass<'_>) {
        let Some(mark) = self.mark else {
            return;
        };
        pass.write_timestamp(&self.timer.queries, mark.begin + 1);
        let mut inner = self.timer.inner();
        inner.frame.open -= 1;
        inner.frame.marks.push(mark);
    }
}
