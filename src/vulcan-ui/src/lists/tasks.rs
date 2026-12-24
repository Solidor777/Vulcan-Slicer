// SPDX-License-Identifier: AGPL-3.0-only
//! The Tasks panel: the jobs, running and ended.

use std::time::Duration;

use vulcan_cmd::{JobInfo, JobState};

use super::{ListText, command_id};
use crate::panel_context::scrolled_rows;
use crate::theme;
use crate::{PanelContext, PanelView};

/// The Tasks panel.
pub(super) struct TasksPanel;

impl PanelView for TasksPanel {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        theme::panel(ui, |ui| tasks(ui, cx));
    }
}

fn tasks(ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
    let jobs: Vec<_> = cx.jobs().iter().collect();
    if jobs.is_empty() {
        ui.weak(cx.strings().text(ListText::NoTasks));
        return;
    }
    scrolled_rows(ui, |ui| {
        egui::Grid::new("tasks")
            .num_columns(2)
            .show(ui, |ui| rows(ui, cx, jobs));
    });
}

fn rows(ui: &mut egui::Ui, cx: &mut PanelContext<'_>, jobs: Vec<&JobInfo>) {
    for job in jobs.into_iter().rev() {
        let strings = cx.strings();
        ui.label(strings.message(&job.label));
        ui.horizontal(|ui| match &job.state {
            JobState::Running => {
                let bar = egui::ProgressBar::new(job.progress)
                    .desired_width(120.0)
                    .show_percentage();
                ui.add(bar);
                if ui.button(strings.text(ListText::Stop)).clicked() {
                    cx.cancel_job(job.id);
                }
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
            JobState::Done => {
                ui.weak(strings.text(ListText::Done));
                for said in &job.said {
                    ui.label(strings.message(said));
                }
            }
            JobState::Cancelled => {
                ui.weak(strings.text(ListText::Stopped));
            }
            JobState::Failed(why) => {
                let colour = ui.visuals().error_fg_color;
                ui.colored_label(colour, strings.message(why));
                let save =
                    ["file.save", "file.save_as"].contains(&job.command.to_string().as_str());
                if save && ui.button(strings.text(ListText::SaveAs)).clicked() {
                    cx.invoke(command_id("file.save_as"));
                }
            }
        });
        ui.end_row();
    }
}
