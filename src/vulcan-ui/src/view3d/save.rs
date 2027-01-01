// SPDX-License-Identifier: AGPL-3.0-only
//! Pictures of a part of the window, at the screen's own size: saving the view's as a PNG file or
//! copying it, and what the layer picture needs to copy its own.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui::{ColorImage, Context, Rect, Ui};
use egui_inspection::EncodedPng;
use vulcan_cmd::{
    CommandDef, CommandError, JobKind, JobWork, MessageDef, ParamValues, Registrar, RegistryError,
    Value, write_beside,
};
use vulcan_graph::{Message, ParamDef, ParamType, QualifiedName};
use vulcan_task::Queue;

use super::bars::View3dText;
use super::section::schema;
use super::{Shared, command_id, lock, name};
use crate::control::{crop, input_unanswered};
use crate::{PanelContext, TextKey};

#[cfg(test)]
mod tests;

/// The key of the message of a write without a picture.
const NO_PICTURE: &str = "view.no_picture";

/// A picture of a part of the window, not yet delivered.
pub(crate) struct Shot {
    /// The frame the request was first seen in. The picture is asked of the toolkit in a later
    /// one, so that the menu that asked for it has closed.
    seen: u64,
    asked: bool,
    /// The window's picture, once the toolkit has delivered it.
    shot: Arc<Mutex<Option<Arc<ColorImage>>>>,
}

impl Shot {
    /// A picture asked for in the frame that is being drawn.
    pub(crate) fn new(ctx: &Context) -> Shot {
        Shot {
            seen: ctx.cumulative_pass_nr(),
            asked: false,
            shot: Arc::default(),
        }
    }

    /// Carries the picture on in this frame; gives the part `rect` of the window once it is there.
    pub(crate) fn take(&mut self, ctx: &Context, rect: Rect) -> Option<ColorImage> {
        if let Some(image) = lock(&self.shot).take() {
            return Some(crop(&image, rect, ctx.pixels_per_point()));
        }
        if !self.asked && ctx.cumulative_pass_nr() > self.seen {
            self.asked = true;
            let put = Arc::clone(&self.shot);
            ctx.request_screenshot(move |image| *lock(&put) = Some(image));
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
        input_unanswered(ctx);
        None
    }
}

/// Where a picture of the view goes.
#[derive(Debug)]
pub(super) enum PictureTo {
    /// Into a PNG file.
    File(PathBuf),
    /// Onto the clipboard.
    Clipboard,
}

/// A picture of the view that is wanted and not yet taken.
pub(super) struct Saving {
    to: PictureTo,
    shot: Shot,
}

impl Saving {
    pub(super) fn new(to: PictureTo, ctx: &Context) -> Saving {
        Saving {
            to,
            shot: Shot::new(ctx),
        }
    }

    /// Carries the picture of the view `rect` on. Once it is there, the part of the view goes to
    /// the clipboard or to `view.write_picture`; `false` then.
    pub(super) fn step(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        rect: Rect,
        shared: &Mutex<Shared>,
    ) -> bool {
        let Some(image) = self.shot.take(ui.ctx(), rect) else {
            return true;
        };
        match &self.to {
            PictureTo::Clipboard => ui.ctx().copy_image(image),
            PictureTo::File(path) => {
                lock(shared).picture = Some(image);
                let values = ParamValues::from([(name("path"), Value::Path(path.clone()))]);
                cx.run_command(command_id("view.write_picture"), values, None);
            }
        }
        false
    }
}

/// Writes `image` to `path` as a PNG file.
fn write(image: &ColorImage, path: &Path) -> Result<(), CommandError> {
    let failed = |message: String| CommandError::Io {
        path: path.to_owned(),
        message,
    };
    let png = EncodedPng::from_color_image_scaled(image, 1.0)
        .map_err(|error| failed(error.to_string()))?;
    let refused = |error: io::Error| failed(error.to_string());
    write_beside(path, refused, |out| {
        out.write_all(&png.bytes).map_err(refused)
    })
}

/// The setting that names the file.
fn path_param() -> ParamDef {
    ParamDef {
        name: name("path"),
        label: "File".to_owned(),
        help: "The file.".to_owned(),
        ty: ParamType::FilePath {
            save: true,
            extensions: vec!["png".to_owned()],
        },
        default: None,
    }
}

/// The full path that the settings name.
fn path_of(params: &ParamValues) -> PathBuf {
    match params.get(&name("path")) {
        // Only an empty path, or a lost current folder, has no full form.
        Some(Value::Path(path)) => std::path::absolute(path).unwrap_or_else(|_| path.clone()),
        _ => PathBuf::new(),
    }
}

/// Registers `view.save_picture`, `view.copy_picture` and the job that writes the file,
/// `view.write_picture`.
pub(super) fn register(
    registrar: &mut Registrar<'_>,
    shared: &Arc<Mutex<Shared>>,
) -> Result<(), RegistryError> {
    let key = QualifiedName::parse(NO_PICTURE).expect("a built-in message key is valid");
    registrar.message(MessageDef::new(key.clone(), "No picture was taken."))?;

    let held = Arc::clone(shared);
    let id = command_id("view.save_picture");
    let label = View3dText::SavePicture.english();
    let save = CommandDef::new(id, label, move |_, params| {
        lock(&held).save = Some(PictureTo::File(path_of(params)));
        Ok(())
    });
    registrar.command(save.with_params(schema(vec![path_param()])))?;

    let held = Arc::clone(shared);
    let id = command_id("view.copy_picture");
    let copy = CommandDef::new(id, View3dText::CopyPicture.english(), move |_, _| {
        lock(&held).save = Some(PictureTo::Clipboard);
        Ok(())
    });
    registrar.command(copy)?;

    let held = Arc::clone(shared);
    let id = command_id("view.write_picture");
    let write_picture = CommandDef::job(id, label, move |_, params| {
        let path = path_of(params);
        let Some(image) = lock(&held).picture.take() else {
            return Err(CommandError::Failed(Message::new(key.clone())));
        };
        Ok(JobWork {
            kind: JobKind::Export,
            queue: Queue::Background,
            parts: Vec::new(),
            work: Box::new(move |_, _| {
                vulcan_prof::scope!(crate::prof::UI, "view.write_picture");
                write(&image, &path)?;
                Ok(Box::new(|_| Ok(())))
            }),
        })
    });
    registrar.command(
        write_picture
            .with_params(schema(vec![path_param()]))
            .internal(),
    )
}
