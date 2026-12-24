// SPDX-License-Identifier: AGPL-3.0-only
//! The Profiler panel: the latest frames, the workers and queues of the pool, the slowest scopes,
//! and "Save profile". It is part of profiling builds only.

use std::sync::Arc;
use std::time::Duration;

use vulcan_cmd::{
    CommandDef, CommandError, CommandId, DockSide, Mod, PanelContent, PanelDef, PanelId, Registrar,
    RegistryError, Session,
};
use vulcan_graph::{ParamDef, ParamName, ParamSchema, ParamType, Value};
use vulcan_prof::{LiveFrame, LiveProfile};
use vulcan_task::{PoolStats, Queue, Task, TaskEnd};

use crate::panel_context::scrolled_rows;
use crate::sections::FILE_MORE;
use crate::strings::define_texts;
use crate::theme;
use crate::{PanelContext, PanelView, Strings, UiMod, UiRegistrar, UiRegistryError};

define_texts! {
    enum ProfilerText {
        Save => "profiler.save_button" = "Save profile",
        NotRecording => "profiler.not_recording" = "No profile is being recorded.",
        Frames => "profiler.frames" = "Frames",
        NoFrames => "profiler.no_frames" = "No finished frames yet.",
        /// Placeholders: `count`, `mean`, `longest`, `wait`.
        FrameSummary => "profiler.frame_summary" = "{count} frames: work {mean} ms on average, {longest} ms at most; {wait} ms waiting on average",
        /// The name of the chart of frame work times.
        FrameChart => "profiler.frame_chart" = "Work time of each frame",
        /// Placeholders: `work`, `wait`.
        FrameHover => "profiler.frame_hover" = "{work} ms work, {wait} ms wait",
        Workers => "profiler.workers" = "Workers",
        Worker => "profiler.worker" = "Worker",
        Task => "profiler.task" = "Task",
        Idle => "profiler.idle" = "Idle",
        Queues => "profiler.queues" = "Queues",
        Queue => "profiler.queue" = "Queue",
        Waiting => "profiler.waiting" = "Waiting",
        Running => "profiler.running" = "Running",
        LongestWait => "profiler.longest_wait" = "Longest wait (ms)",
        Render => "profiler.queue_render" = "Render",
        Interface => "profiler.queue_interface" = "Interface",
        LivePreview => "profiler.queue_live_preview" = "Live preview",
        Background => "profiler.queue_background" = "Background",
        Slowest => "profiler.slowest" = "Slowest scopes",
        Scope => "profiler.scope" = "Scope",
        Group => "profiler.group" = "Group",
        Calls => "profiler.calls" = "Calls",
        Total => "profiler.total" = "Total (ms)",
        Longest => "profiler.longest" = "Longest (ms)",
    }
}

/// The names of the queues, in the order of `PoolStats::queues`.
const QUEUE_NAMES: [ProfilerText; 4] = [
    ProfilerText::Render,
    ProfilerText::Interface,
    ProfilerText::LivePreview,
    ProfilerText::Background,
];

const PANEL: &str = "profiler.main";

const SAVE: &str = "profiler.save";

/// The time between two reads of the recording, seconds.
const REFRESH_S: f64 = 0.5;

/// The height of the frame chart, points.
const CHART_HEIGHT: f32 = 48.0;

/// The Profiler panel and the command that saves the profile. It is both the engine mod that
/// registers them and the interface mod that draws the panel.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProfilerUiMod;

impl Mod for ProfilerUiMod {
    fn namespace(&self) -> &str {
        "profiler"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        registrar.panel(PanelDef {
            id: panel_id(),
            label: "Profiler".to_owned(),
            default_dock: DockSide::Bottom,
            build: Arc::new(|_: &Session| PanelContent { items: Vec::new() }),
        })?;
        let params = ParamSchema::new(vec![ParamDef {
            name: path_name(),
            label: "File".to_owned(),
            help: "The file to write.".to_owned(),
            ty: ParamType::FilePath {
                save: true,
                extensions: vec!["txt".to_owned()],
            },
            default: None,
        }])
        .expect("a built-in command schema is valid")
        .grouped_as_options();
        let command = CommandDef::new(command_id(), "Save profile", |_, params| {
            let Some(Value::Path(path)) = params.get(&path_name()) else {
                return Ok(());
            };
            vulcan_prof::save(path).map_err(|error| CommandError::Io {
                path: path.clone(),
                message: error.to_string(),
            })
        });
        registrar.command(command.with_params(params))
    }
}

impl UiMod for ProfilerUiMod {
    fn namespace(&self) -> &str {
        "profiler"
    }

    fn register_ui(&self, registrar: &mut UiRegistrar<'_>) -> Result<(), UiRegistryError> {
        registrar.panel_view(&panel_id(), Arc::new(|| Box::<ProfilerPanel>::default()))?;
        registrar.menu_item(FILE_MORE, &command_id())
    }
}

fn panel_id() -> PanelId {
    PanelId::parse(PANEL).expect("a built-in panel id is valid")
}

fn command_id() -> CommandId {
    CommandId::parse(SAVE).expect("a built-in command id is valid")
}

fn path_name() -> ParamName {
    ParamName::new("path").expect("a built-in setting name is valid")
}

#[derive(Default)]
struct ProfilerPanel {
    /// The last read of the recording.
    read: Option<LiveProfile>,
    /// When the recording was last asked for, in egui's time.
    asked: Option<f64>,
    /// The read under way. It looks at every kept span, so it runs on the pool.
    reading: Option<Task<LiveProfile>>,
}

impl PanelView for ProfilerPanel {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        let now = ui.input(|input| input.time);
        if self.reading.is_none() && self.asked.is_none_or(|at| now - at >= REFRESH_S) {
            self.asked = Some(now);
            let read = cx
                .pool()
                .submit(Queue::Interface, "profiler.read", |_| vulcan_prof::live());
            self.reading = Some(read);
        }
        if let Some(end) = self.reading.as_mut().and_then(Task::try_take) {
            self.reading = None;
            match end {
                TaskEnd::Done(profile) => self.read = Some(profile),
                TaskEnd::Panicked(error) => {
                    tracing::error!(%error, "reading the profile failed");
                }
                TaskEnd::Cancelled => {}
            }
        }
        // A read under way is looked for again in the next frame.
        ui.ctx().request_repaint_after(if self.reading.is_some() {
            Duration::from_millis(16)
        } else {
            Duration::from_secs_f64(REFRESH_S)
        });
        let Some(profile) = &self.read else {
            return;
        };
        let env = cx.env();
        let strings = env.strings;
        let stats = env.engine.pool().stats();
        theme::panel(ui, |ui| {
            scrolled_rows(ui, |ui| {
                let save = egui::Button::new(strings.text(ProfilerText::Save));
                if ui.add_enabled(profile.recording, save).clicked() {
                    cx.invoke(command_id());
                }
                if !profile.recording {
                    ui.label(strings.text(ProfilerText::NotRecording));
                }
                frames(ui, strings, &profile.frames);
                workers(ui, strings, &stats);
                queues(ui, strings, &stats);
                slowest(ui, strings, profile);
            })
        });
    }
}

fn milliseconds(ns: u64) -> String {
    format!("{:.2}", ns as f64 / 1e6)
}

fn frames(ui: &mut egui::Ui, strings: &Strings, frames: &[LiveFrame]) {
    ui.strong(strings.text(ProfilerText::Frames));
    let longest = frames.iter().map(|frame| frame.work_ns).max();
    let Some(longest) = longest else {
        ui.label(strings.text(ProfilerText::NoFrames));
        return;
    };
    let count = frames.len() as u64;
    let mean = |of: fn(&LiveFrame) -> u64| milliseconds(frames.iter().map(of).sum::<u64>() / count);
    let summary = strings.format(
        ProfilerText::FrameSummary,
        &[
            ("count", &count.to_string()),
            ("mean", &mean(|frame| frame.work_ns)),
            ("longest", &milliseconds(longest)),
            ("wait", &mean(|frame| frame.wait_ns)),
        ],
    );
    ui.label(summary);

    let width = ui.available_width().max(frames.len() as f32);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, CHART_HEIGHT), egui::Sense::hover());
    let name = strings.text(ProfilerText::FrameChart);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, name));
    let bar = rect.width() / frames.len() as f32;
    let colour = ui.visuals().selection.bg_fill;
    for (at, frame) in frames.iter().enumerate() {
        let height = rect.height() * (frame.work_ns as f32 / longest.max(1) as f32);
        let left = rect.left() + at as f32 * bar;
        let column = egui::Rect::from_min_max(
            egui::pos2(left, rect.bottom() - height),
            egui::pos2(left + bar, rect.bottom()),
        );
        ui.painter().rect_filled(column, 0.0, colour);
    }
    let pointed = response.hover_pos().and_then(|pointer| {
        let at = ((pointer.x - rect.left()) / bar) as usize;
        frames.get(at)
    });
    if let Some(frame) = pointed {
        let text = strings.format(
            ProfilerText::FrameHover,
            &[
                ("work", &milliseconds(frame.work_ns)),
                ("wait", &milliseconds(frame.wait_ns)),
            ],
        );
        response.on_hover_text_at_pointer(text);
    }
}

/// A heading and a striped table with the columns `heads`.
fn table(
    ui: &mut egui::Ui,
    strings: &Strings,
    title: ProfilerText,
    heads: &[ProfilerText],
    rows: impl IntoIterator<Item = Vec<String>>,
) {
    ui.add_space(8.0);
    ui.strong(strings.text(title));
    egui::Grid::new(title).striped(true).show(ui, |ui| {
        for head in heads {
            ui.weak(strings.text(*head));
        }
        ui.end_row();
        for row in rows {
            for cell in row {
                ui.label(cell);
            }
            ui.end_row();
        }
    });
}

fn workers(ui: &mut egui::Ui, strings: &Strings, stats: &PoolStats) {
    let rows = stats.workers.iter().enumerate().map(|(at, task)| {
        let task = task.unwrap_or_else(|| strings.text(ProfilerText::Idle));
        vec![(at + 1).to_string(), task.to_owned()]
    });
    let heads = [ProfilerText::Worker, ProfilerText::Task];
    table(ui, strings, ProfilerText::Workers, &heads, rows);
}

fn queues(ui: &mut egui::Ui, strings: &Strings, stats: &PoolStats) {
    let rows = QUEUE_NAMES.iter().zip(&stats.queues).map(|(name, queue)| {
        vec![
            strings.text(*name).to_owned(),
            queue.waiting.to_string(),
            queue.running.to_string(),
            format!("{:.2}", queue.longest_wait.as_secs_f64() * 1e3),
        ]
    });
    let heads = [
        ProfilerText::Queue,
        ProfilerText::Waiting,
        ProfilerText::Running,
        ProfilerText::LongestWait,
    ];
    table(ui, strings, ProfilerText::Queues, &heads, rows);
}

fn slowest(ui: &mut egui::Ui, strings: &Strings, profile: &LiveProfile) {
    let rows = profile.slowest.iter().map(|scope| {
        vec![
            scope.name.to_owned(),
            scope.group.to_owned(),
            scope.calls.to_string(),
            milliseconds(scope.total_ns),
            milliseconds(scope.max_ns),
        ]
    });
    let heads = [
        ProfilerText::Scope,
        ProfilerText::Group,
        ProfilerText::Calls,
        ProfilerText::Total,
        ProfilerText::Longest,
    ];
    table(ui, strings, ProfilerText::Slowest, &heads, rows);
}
