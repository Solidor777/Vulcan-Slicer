// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the GPU timer: draws into an offscreen pass on the shared test device, read back
//! through a recording session. Sessions run one at a time in a process, and every test uses
//! scope names of its own.

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use vulcan_prof::SessionConfig;

use super::*;

/// The format of the offscreen target.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// The side of the offscreen target, pixels.
const SIDE: u32 = 64;

/// One span of a profile.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Recorded {
    /// The name of its thread or track.
    track: String,
    /// The depth on the track.
    depth: u16,
    /// The start, nanoseconds from the session's start.
    start: u64,
    /// The length, nanoseconds.
    len: u64,
}

impl Recorded {
    /// The end, nanoseconds from the session's start.
    fn end(&self) -> u64 {
        self.start + self.len
    }
}

/// The lines of the section of `text` whose heading starts with `heading`.
fn section<'a>(text: &'a str, heading: &str) -> Vec<&'a str> {
    text.lines()
        .skip_while(|line| !line.starts_with(heading))
        .skip(1)
        .take_while(|line| !line.is_empty())
        .collect()
}

/// The spans of the scope `scope` of the group `group` in `text`, in the order of the file.
fn spans(text: &str, group: &str, scope: &str) -> Vec<Recorded> {
    let wanted = format!(" {group} {scope}");
    let name = section(text, "# names")
        .iter()
        .find_map(|line| line.strip_suffix(&wanted)?.parse::<u64>().ok());
    let tracks: Vec<&str> = section(text, "# threads")
        .iter()
        .map(|line| line.split(' ').nth(1).unwrap())
        .collect();
    let mut at = vec![0_u64; tracks.len()];
    let mut found = Vec::new();
    for line in section(text, "# spans") {
        let n: Vec<u64> = line.split(' ').map(|part| part.parse().unwrap()).collect();
        let track = n[0] as usize;
        at[track] += n[3];
        if Some(n[1]) == name {
            found.push(Recorded {
                track: tracks[track].to_owned(),
                depth: n[2] as u16,
                start: at[track],
                len: n[4],
            });
        }
    }
    found
}

/// The spans of the scope `scope` of the `gpu` group in `text`. Asserts that each is on the
/// `gpu` track.
fn gpu_spans(text: &str, scope: &str) -> Vec<Recorded> {
    let found = spans(text, "gpu", scope);
    assert!(found.iter().all(|span| span.track == "gpu"), "{text}");
    found
}

/// A session that records only the `gpu` group and writes no file.
fn gpu_session() -> vulcan_prof::Session {
    vulcan_prof::start(SessionConfig {
        groups: Some(vec!["gpu".to_owned()]),
        ..SessionConfig::default()
    })
}

/// A triangle that covers the whole target.
const SHADER: &str = "
@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs() -> @location(0) vec4<f32> {
    return vec4<f32>(1.0, 0.0, 0.0, 1.0);
}
";

/// Fills the target.
struct Square(wgpu::RenderPipeline);

impl Square {
    /// Records the draw in `pass`.
    fn paint(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.0);
        pass.draw(0..3, 0..1);
    }
}

/// A renderer that fills a target, and the view of a target to draw it into.
fn square(device: &wgpu::Device) -> (Square, wgpu::TextureView) {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("timer test shader"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("timer test pipeline"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(FORMAT.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("timer test target"),
        size: wgpu::Extent3d {
            width: SIDE,
            height: SIDE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let target = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (Square(pipeline), target)
}

/// Runs `f` to completion by polling it with a no-op waker.
fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(value) = f.as_mut().poll(&mut cx) {
            return value;
        }
        std::thread::yield_now();
    }
}

/// Requests a device from the first adapter wgpu offers, then from the fallback adapter. The
/// device has the features `features` picks from those of its adapter, or none without a pick.
fn request_device(
    features: Option<fn(wgpu::Features) -> wgpu::Features>,
) -> (wgpu::Device, wgpu::Queue) {
    let instance = wgpu::Instance::default();
    for force_fallback_adapter in [false, true] {
        let options = wgpu::RequestAdapterOptions {
            force_fallback_adapter,
            ..wgpu::RequestAdapterOptions::default()
        };
        let Ok(adapter) = block_on(instance.request_adapter(&options)) else {
            continue;
        };
        let descriptor = wgpu::DeviceDescriptor {
            required_features: features
                .map_or_else(wgpu::Features::empty, |pick| pick(adapter.features())),
            ..wgpu::DeviceDescriptor::default()
        };
        if let Ok(pair) = block_on(adapter.request_device(&descriptor)) {
            return pair;
        }
    }
    panic!("no GPU adapter; on Linux install the Mesa software Vulkan driver");
}

/// Runs one frame: starts the timer's frame twice, as two paint callbacks of one frame do, lets
/// `draw` record into a pass over `target`, and submits.
fn frame(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    timer: &GpuTimer,
    target: &wgpu::TextureView,
    draw: impl FnOnce(&mut wgpu::RenderPass<'_>),
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    timer.begin_frame(&mut encoder);
    timer.begin_frame(&mut encoder);
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("timer test pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        draw(&mut pass);
    }
    queue.submit([encoder.finish()]);
}

/// Runs the two empty frames after which the timestamps of the frame before them are recorded:
/// the first resolves them, the device finishes its work, and the second reads them.
fn read_back(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    timer: &GpuTimer,
    target: &wgpu::TextureView,
) {
    frame(device, queue, timer, target, |_| {});
    let polled = device.poll(wgpu::PollType::wait_indefinitely());
    assert!(polled.is_ok(), "device poll failed");
    frame(device, queue, timer, target, |_| {});
}

/// The timer of the shared test device, or `None` on an adapter that cannot write timestamps
/// inside a pass. Asserts that a timer exists exactly when the device has the features.
fn shared_timer() -> Option<(wgpu::Device, wgpu::Queue, GpuTimer)> {
    let (device, queue) = request_device(Some(timer_features));
    let timer = GpuTimer::new(&device, &queue);
    let wanted = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_PASSES;
    assert_eq!(timer.is_some(), device.features().contains(wanted));
    Some((device, queue, timer?))
}

#[test]
fn timer_features_needs_both_features() {
    let query = wgpu::Features::TIMESTAMP_QUERY;
    let passes = wgpu::Features::TIMESTAMP_QUERY_INSIDE_PASSES;
    let other = wgpu::Features::DEPTH_CLIP_CONTROL;
    assert_eq!(timer_features(query | passes | other), query | passes);
    assert_eq!(timer_features(query | other), wgpu::Features::empty());
    assert_eq!(timer_features(passes), wgpu::Features::empty());
    assert_eq!(
        timer_features(wgpu::Features::empty()),
        wgpu::Features::empty()
    );
}

#[test]
fn a_scope_around_a_draw_reports_one_gpu_span() {
    static DRAW: Site = vulcan_prof::site!("t_gpu.draw");
    vulcan_prof::group!(ISSUE, "t_gpu_issue");
    let Some((device, queue, timer)) = shared_timer() else {
        return;
    };
    let (renderer, target) = square(&device);
    let session = vulcan_prof::start(SessionConfig {
        groups: Some(vec!["gpu".to_owned(), "t_gpu_issue".to_owned()]),
        ..SessionConfig::default()
    });
    {
        vulcan_prof::scope!(ISSUE, "t_gpu.issue");
        frame(&device, &queue, &timer, &target, |pass| {
            let scope = timer.scope(pass, &DRAW);
            renderer.paint(pass);
            scope.end(pass);
        });
    }
    read_back(&device, &queue, &timer, &target);
    let text = session.finish().unwrap();
    let drawn = gpu_spans(&text, "t_gpu.draw");
    let issued = spans(&text, "t_gpu_issue", "t_gpu.issue");
    assert_eq!((drawn.len(), issued.len()), (1, 1), "{text}");
    assert_eq!(drawn[0].depth, 0);
    assert!(drawn[0].len > 0);
    // The span sits at the processor time its scope was opened, not at the time it was read.
    assert!(drawn[0].start >= issued[0].start && drawn[0].start <= issued[0].end());
}

#[test]
fn a_scope_inside_another_is_one_level_down_and_inside_it() {
    static OUTER: Site = vulcan_prof::site!("t_gpu.outer");
    static INNER: Site = vulcan_prof::site!("t_gpu.inner");
    let Some((device, queue, timer)) = shared_timer() else {
        return;
    };
    let (renderer, target) = square(&device);
    let session = gpu_session();
    frame(&device, &queue, &timer, &target, |pass| {
        let outer = timer.scope(pass, &OUTER);
        for _ in 0..2 {
            let inner = timer.scope(pass, &INNER);
            renderer.paint(pass);
            inner.end(pass);
        }
        outer.end(pass);
    });
    read_back(&device, &queue, &timer, &target);
    let text = session.finish().unwrap();
    let outer = gpu_spans(&text, "t_gpu.outer");
    let inner = gpu_spans(&text, "t_gpu.inner");
    assert_eq!((outer.len(), inner.len()), (1, 2), "{text}");
    assert_eq!(outer[0].depth, 0);
    for span in &inner {
        assert_eq!(span.depth, 1);
        assert!(span.start >= outer[0].start && span.end() <= outer[0].end());
    }
    assert!(inner[0].end() <= inner[1].start);
}

#[test]
fn scopes_past_the_query_set_are_left_out() {
    static MANY: Site = vulcan_prof::site!("t_gpu.many");
    let Some((device, queue, timer)) = shared_timer() else {
        return;
    };
    let (_, target) = square(&device);
    let session = gpu_session();
    frame(&device, &queue, &timer, &target, |pass| {
        for _ in 0..40 {
            timer.scope(pass, &MANY).end(pass);
        }
    });
    read_back(&device, &queue, &timer, &target);
    let text = session.finish().unwrap();
    assert_eq!(gpu_spans(&text, "t_gpu.many").len(), 32, "{text}");
}

#[test]
fn a_group_that_is_not_recorded_writes_no_timestamps() {
    static QUIET: Site = vulcan_prof::site!("t_gpu.quiet");
    let Some((device, queue, timer)) = shared_timer() else {
        return;
    };
    let (renderer, target) = square(&device);
    let session = vulcan_prof::start(SessionConfig {
        groups: Some(vec!["t_gpu_other".to_owned()]),
        ..SessionConfig::default()
    });
    frame(&device, &queue, &timer, &target, |pass| {
        let scope = timer.scope(pass, &QUIET);
        renderer.paint(pass);
        scope.end(pass);
    });
    assert_eq!(timer.stamps_in_frame(), 0);
    session.finish().unwrap();
}

#[test]
fn a_device_without_the_features_has_no_timer() {
    let (device, queue) = request_device(None);
    assert!(GpuTimer::new(&device, &queue).is_none());
}

/// A frame whose commands are never submitted (a window skips a frame when it has no image to
/// draw to) leaves its read-back buffer waiting for a mapping that never comes. More such frames
/// than there are buffers do not end GPU timing.
#[test]
fn frames_that_are_never_submitted_do_not_end_the_timing() {
    static SKIPPED: Site = vulcan_prof::site!("t_gpu.skipped");
    static AFTER: Site = vulcan_prof::site!("t_gpu.after");
    let Some((device, queue, timer)) = shared_timer() else {
        return;
    };
    let (renderer, target) = square(&device);
    let session = gpu_session();
    let draw = |site: &'static Site| {
        frame(&device, &queue, &timer, &target, |pass| {
            let scope = timer.scope(pass, site);
            renderer.paint(pass);
            scope.end(pass);
        });
    };
    for _ in 0..=SLOTS {
        draw(&SKIPPED);
        let mut unsubmitted =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        timer.begin_frame(&mut unsubmitted);
        drop(unsubmitted);
    }
    for _ in 0..2 * SLOTS {
        draw(&SKIPPED);
    }
    // The device finishes the submitted frames, so their read-back buffers are mapped and free.
    // An adapter that maps a buffer only when the device is polled would leave every buffer
    // waiting here, and the timer would drop the next frame for a reason this test is not about.
    let polled = device.poll(wgpu::PollType::wait_indefinitely());
    assert!(polled.is_ok(), "device poll failed");
    draw(&AFTER);
    read_back(&device, &queue, &timer, &target);
    let text = session.finish().unwrap();
    assert_eq!(gpu_spans(&text, "t_gpu.after").len(), 1, "{text}");
}
