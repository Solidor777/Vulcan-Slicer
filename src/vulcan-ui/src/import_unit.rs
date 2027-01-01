// SPDX-License-Identifier: AGPL-3.0-only
//! The question which unit model files are in that state none, asked before they are read.

use std::path::{Path, PathBuf};

use vulcan_cmd::{CommandId, Format};
use vulcan_graph::{ParamValues, Value, built_in_name};

use crate::Strings;
use crate::strings::define_texts;

define_texts! {
    enum UnitText {
        /// Placeholders: `name`.
        OfFile => "unit.of_file" = "Unit of {name}",
        /// Placeholders: `count`.
        OfFiles => "unit.of_files" = "Unit of {count} files",
        Millimetres => "unit.millimetres" = "Millimetres",
        Centimetres => "unit.centimetres" = "Centimetres",
        Inches => "unit.inches" = "Inches",
        Import => "unit.import" = "Import",
        Cancel => "unit.cancel" = "Cancel",
    }
}

/// The choices of the `unit` setting of a command that reads model files, with their texts.
const UNITS: [(&str, UnitText); 3] = [
    ("mm", UnitText::Millimetres),
    ("cm", UnitText::Centimetres),
    ("inch", UnitText::Inches),
];

/// What the person decided in one frame of the question.
pub(crate) enum UnitAnswer {
    /// The question stays open.
    Open,
    /// The person wants nothing read.
    Cancel,
    /// The command to run, with the unit among its settings.
    Run(CommandId, ParamValues),
}

/// The question, which holds the command that waits for its answer.
pub(crate) struct UnitAsk {
    /// The command that reads the files.
    pub(crate) command: CommandId,
    /// Its settings but the unit.
    params: ParamValues,
    /// The files the command reads.
    pub(crate) paths: Vec<PathBuf>,
    /// The id of the chosen unit.
    pub(crate) unit: &'static str,
}

/// Whether the file at `path` is a model file that states no unit.
fn lacks_unit(path: &Path) -> bool {
    Format::of(path).is_some_and(|format| !format.states_unit())
}

impl UnitAsk {
    /// The question `command` needs before it reads `paths`, or its settings back when every
    /// file states its unit.
    pub(crate) fn new(
        command: CommandId,
        params: ParamValues,
        paths: Vec<PathBuf>,
    ) -> Result<UnitAsk, (CommandId, ParamValues)> {
        if !paths.iter().any(|path| lacks_unit(path)) {
            return Err((command, params));
        }
        Ok(UnitAsk {
            command,
            params,
            paths,
            unit: UNITS[0].0,
        })
    }

    /// Draws the question as a modal window over `ctx` and returns what the person decided.
    /// Enter imports while no widget has the keyboard, and Escape cancels.
    pub(crate) fn show(&mut self, ctx: &egui::Context, strings: &Strings) -> UnitAnswer {
        let mut unstated = self.paths.iter().filter(|path| lacks_unit(path));
        let title = match (unstated.next(), unstated.count()) {
            (Some(path), 0) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                strings.format(UnitText::OfFile, &[("name", &name)])
            }
            (_, more) => {
                let count = (more + 1).to_string();
                strings.format(UnitText::OfFiles, &[("count", &count)])
            }
        };
        let (mut import, mut cancel) = (false, false);
        let modal = egui::Modal::new(egui::Id::unique("import_unit")).show(ctx, |ui| {
            ui.heading(title);
            for (id, text) in UNITS {
                ui.radio_value(&mut self.unit, id, strings.text(text));
            }
            ui.horizontal(|ui| {
                import = ui.button(strings.text(UnitText::Import)).clicked();
                cancel = ui.button(strings.text(UnitText::Cancel)).clicked();
            });
        });
        let closed = modal.should_close() && !modal.backdrop_response.clicked();
        let enter = ctx.input(|input| input.key_pressed(egui::Key::Enter))
            && ctx.memory(|memory| memory.focused().is_none());
        if cancel || closed {
            return UnitAnswer::Cancel;
        }
        if !(import || enter) {
            return UnitAnswer::Open;
        }
        let mut params = self.params.clone();
        let unit = Value::Choice(self.unit.to_owned());
        params.insert(built_in_name("unit"), unit);
        UnitAnswer::Run(self.command.clone(), params)
    }
}
