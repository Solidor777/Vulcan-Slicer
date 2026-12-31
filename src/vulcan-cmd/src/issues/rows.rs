// SPDX-License-Identifier: AGPL-3.0-only
//! The one list of what is wrong: the problems of the project and the issues of a plate.

use std::collections::BTreeSet;

use vulcan_geom::Box3;
use vulcan_graph::eval::StepState;
use vulcan_graph::{ObjectId, Value, built_in_name as name};
use vulcan_profile::MachineValues;

use super::{Issue, IssueKind, IssueList, IssueSize, fixes, level_fits, low_enough};
use crate::engine::Engine;
use crate::problems::{self, Side, Stray};
use crate::slice::strays;
use crate::{IssueView, Problem, plate};

/// Overhangs smaller than this are folded into one row, mm^2.
const SMALL_MM2: f64 = 1.0;

/// One row of the list of what is wrong.
#[derive(Debug, Clone, PartialEq)]
pub enum ListRow {
    /// Something wrong with the project, a model or a step.
    Problem(Problem),
    /// Something that can spoil the print.
    Issue(Issue),
    /// The overhangs too small to each have a row.
    Small(Vec<Issue>),
}

/// Whether `issue` has no row of its own where the list is shown as `view` says.
pub(super) fn folded(issue: &Issue, view: IssueView) -> bool {
    !view.show_small
        && view.kind != Some(IssueKind::Overhang)
        && issue.kind == IssueKind::Overhang
        && matches!(issue.size, IssueSize::AreaMm2(area) if area < SMALL_MM2)
}

impl IssueList {
    /// The issues that have a row of their own, as they stand in the list: the strong ones, then
    /// the others in the order `view` has. Where problems are listed, the issues of `told`, each a
    /// model and a kind, are left out: a problem of the model tells of them.
    pub(super) fn stepped(
        &self,
        view: IssueView,
        told: &BTreeSet<(ObjectId, IssueKind)>,
    ) -> Vec<&Issue> {
        let is_told = |issue: &Issue| {
            view.kind.is_none()
                && issue
                    .model
                    .is_some_and(|model| told.contains(&(model, issue.kind)))
        };
        let mut rows = self.rows(view);
        rows.retain(|issue| !is_told(issue) && !folded(issue, view));
        rows.sort_by_key(|issue| !issue.strong);
        rows
    }
}

impl Engine {
    /// The list of what is wrong with the project and `plate`, as it is shown: the problems, those
    /// that keep a step or the slice from working first, then the issues, and last the small
    /// overhangs as one row. A list of one kind of issue holds no problems.
    pub fn list_rows(&self, plate: ObjectId) -> Vec<ListRow> {
        vulcan_prof::scope!(crate::CMD, "issues.rows");
        let view = self.session().issue_view();
        let list = self.issues(plate);
        let mut problems = match view.kind {
            None => self.problems(),
            Some(_) => Vec::new(),
        };
        problems.sort_by_key(|problem| !self.blocks(problem));
        let mut rows: Vec<ListRow> = problems.into_iter().map(ListRow::Problem).collect();
        let told = self.told(plate, &list);
        let issues = list.stepped(view, &told).into_iter().cloned();
        rows.extend(issues.map(ListRow::Issue));
        let small: BTreeSet<&str> = list
            .rows(view)
            .into_iter()
            .filter(|issue| folded(issue, view))
            .map(|issue| issue.key.as_str())
            .collect();
        if !small.is_empty() {
            let small = list
                .issues
                .iter()
                .filter(|issue| small.contains(issue.key.as_str()));
            rows.push(ListRow::Small(small.cloned().collect()));
        }
        rows
    }

    /// The issues of `list` that a problem of their model tells of, with what mends them. A model
    /// that reaches out of the build volume of `plate` and cannot fit it is told of whole: its
    /// Bounds and Height issues. One that can fit and reaches over a side has its Bounds issue
    /// told of.
    pub(super) fn told(
        &self,
        plate: ObjectId,
        list: &IssueList,
    ) -> BTreeSet<(ObjectId, IssueKind)> {
        let document = self.session().editor().document();
        let Some(machine) = plate::machine(document, plate) else {
            return BTreeSet::new();
        };
        let machine = MachineValues::of(&machine);
        let out_of_room: BTreeSet<ObjectId> = list
            .issues
            .iter()
            .filter(|issue| matches!(issue.kind, IssueKind::Bounds | IssueKind::Height))
            .filter_map(|issue| issue.model)
            .collect();
        let mut told = BTreeSet::new();
        for model in out_of_room {
            let Some(bounds) = self.world_box(model) else {
                continue;
            };
            let Some(Stray::Past(side, _)) = strays(bounds, machine.size_mm)[1] else {
                continue;
            };
            if !fits(bounds, &machine) {
                told.extend([(model, IssueKind::Bounds), (model, IssueKind::Height)]);
            } else if side != Side::Top {
                told.insert((model, IssueKind::Bounds));
            }
        }
        told
    }

    /// Whether `problem` keeps a step or the slice from working.
    fn blocks(&self, problem: &Problem) -> bool {
        let failed = problem
            .model
            .zip(problem.step)
            .is_some_and(|(model, step)| {
                let state = self.evaluator.state(model, step).state;
                matches!(state, StepState::Failed(_) | StepState::Unknown)
            });
        failed || problems::is_outside(&problem.text)
    }

    /// Fits the buttons of each problem of a model out of its room to its size. One that cannot
    /// fit the printer gets "Scale to fit" in place of "Arrange", and one that can and reaches
    /// past a side of the plate gets the button that moves it inside before the others.
    pub(crate) fn offer_move_in(&self, problems: &mut [Problem]) {
        let document = self.session().editor().document();
        let arrange = problems::message(problems::ARRANGE);
        for problem in problems {
            let Some(model) = problem
                .model
                .filter(|_| problem.fixes.iter().any(|fix| fix.label == arrange))
            else {
                continue;
            };
            let on = document
                .object(model)
                .and_then(|object| object.value(&name("plate")));
            let Some(&Value::Ref(Some(plate))) = on else {
                continue;
            };
            let Some((machine, bounds)) =
                plate::machine(document, plate).zip(self.world_box(model))
            else {
                continue;
            };
            if !fits(bounds, &MachineValues::of(&machine)) {
                problem.fixes = vec![fixes::scale_to_fit(model)];
            } else if problems::past(&problem.text).is_some_and(|side| side != Side::Top) {
                problem.fixes.insert(0, fixes::move_in(model));
            }
        }
    }
}

/// Whether the box `bounds` can print on `machine` as large as it is.
fn fits(bounds: Box3, machine: &MachineValues) -> bool {
    level_fits(bounds, machine) && low_enough(bounds, machine)
}
