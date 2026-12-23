// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the recent-files list and the recovery dialog.

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::*;
use crate::fixtures::strings;

/// The list is newest first, holds each path once and keeps at most `MAX_RECENT` paths.
#[test]
fn recent_files_are_newest_first_without_duplicates_and_capped() {
    let mut recent = RecentFiles::from_paths(Vec::new());
    for i in 0..12 {
        recent.add(PathBuf::from(format!("f{i}.vulcan")));
    }
    assert_eq!(recent.paths().len(), MAX_RECENT);
    assert_eq!(recent.paths()[0], PathBuf::from("f11.vulcan"));
    recent.add(PathBuf::from("f5.vulcan"));
    assert_eq!(recent.paths()[0], PathBuf::from("f5.vulcan"));
    let same = |p: &&PathBuf| p.as_path() == Path::new("f5.vulcan");
    assert_eq!(recent.paths().iter().filter(same).count(), 1);
    recent.remove(Path::new("f5.vulcan"));
    assert_eq!(recent.paths()[0], PathBuf::from("f11.vulcan"));
}

#[test]
fn recover_runs_the_command_for_the_crashed_run() {
    let time_ms = (9 * 60 + 41) * 60_000;
    let offer = Offer {
        run: "run-1".to_owned(),
        project: "Kit".to_owned(),
        time_ms,
    };
    let time = jiff::Timestamp::from_millisecond(i64::try_from(time_ms).unwrap()).unwrap();
    let time = jiff::tz::TimeZone::system().to_datetime(time);
    let lead = format!(
        "Vulcan did not close properly. 'Kit' has unsaved changes from {:02}:{:02}.",
        time.hour(),
        time.minute()
    );
    let strings = strings();
    let state = (RecoveryDialog::new(vec![offer]), None);
    let mut harness = Harness::new_ui_state(
        move |ui, (dialog, chosen): &mut (RecoveryDialog, Option<(CommandId, ParamValues)>)| {
            if let Some(answer) = dialog.show(ui.ctx(), &strings) {
                *chosen = Some(answer);
            }
        },
        state,
    );
    harness.run();
    harness.get_by_label(&lead);
    harness.get_by_label("Recover").click();
    harness.run();
    let (command, params) = harness.state().1.clone().unwrap();
    assert_eq!(command.to_string(), "file.recover");
    assert_eq!(
        params.values().next(),
        Some(&Value::Text("run-1".to_owned()))
    );
}
