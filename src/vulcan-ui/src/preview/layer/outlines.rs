// SPDX-License-Identifier: AGPL-3.0-only
//! The outlines of the layer picture: the menu and command that choose them, what is worked out
//! on a worker for them and how they are drawn.

use std::sync::Arc;

use egui::containers::menu::MenuButton;
use egui::{Painter, Stroke, Ui};
use vulcan_cmd::slice::{PieceOutline, SeenLayer, borders, cure, outlines, triangles};
use vulcan_cmd::{CommandDef, LayerOutline, Registrar, RegistryError};
use vulcan_graph::{ChoiceOption, ParamDef, ParamSchema, ParamType, Value, built_in_name as name};

use super::{Frame, Part, filters, scales};
use crate::PanelContext;
use crate::shell_mod::command_id;
use crate::strings::define_texts;
use crate::theme::{self, Role};

define_texts! {
    enum OutlineText {
        Outlines => "preview.outlines" = "Outlines",
        OutlinesHelp => "preview.outlines_help"
            = "Draws lines, boxes or circles over this picture to show where the hardened parts and hollows are.",
        Bounds => "preview.outline_box" = "Outline box",
        BoundsHelp => "preview.outline_box_help" = "A box round each piece and hollow.",
        LayerBox => "preview.outline_layer_box" = "Layer box",
        LayerBoxHelp => "preview.outline_layer_box_help" = "One box round all of this layer.",
        PrintBox => "preview.outline_print_box" = "Print box",
        PrintBoxHelp => "preview.outline_print_box_help"
            = "One box round all layers of the sliced print.",
        Pieces => "preview.outline_pieces" = "Pieces",
        PiecesHelp => "preview.outline_pieces_help" = "The border of each piece.",
        Hollows => "preview.outline_hollows" = "Hollows",
        HollowsHelp => "preview.outline_hollows_help" = "The border of each hollow.",
        Middles => "preview.outline_centres" = "Centres",
        MiddlesHelp => "preview.outline_centres_help" = "The middle of each piece.",
        Circles => "preview.outline_circles" = "Circles",
        CirclesHelp => "preview.outline_circles_help" = "The smallest circle round each piece.",
        Triangles => "preview.outline_triangles" = "Triangles",
        TrianglesHelp => "preview.outline_triangles_help" = "Triangles that fill each piece.",
    }
}

/// Each outline with its name, hover text and the role whose colour it is drawn in.
const ENTRIES: [(LayerOutline, OutlineText, OutlineText, Role); 8] = [
    (
        LayerOutline::Bounds,
        OutlineText::Bounds,
        OutlineText::BoundsHelp,
        Role::Bottom,
    ),
    (
        LayerOutline::LayerBox,
        OutlineText::LayerBox,
        OutlineText::LayerBoxHelp,
        Role::Focus,
    ),
    (
        LayerOutline::PrintBox,
        OutlineText::PrintBox,
        OutlineText::PrintBoxHelp,
        Role::Warning,
    ),
    (
        LayerOutline::Pieces,
        OutlineText::Pieces,
        OutlineText::PiecesHelp,
        Role::Face,
    ),
    (
        LayerOutline::Hollows,
        OutlineText::Hollows,
        OutlineText::HollowsHelp,
        Role::Overhang,
    ),
    (
        LayerOutline::Middles,
        OutlineText::Middles,
        OutlineText::MiddlesHelp,
        Role::Island,
    ),
    (
        LayerOutline::Circles,
        OutlineText::Circles,
        OutlineText::CirclesHelp,
        Role::Above,
    ),
    (
        LayerOutline::Triangles,
        OutlineText::Triangles,
        OutlineText::TrianglesHelp,
        Role::Shared,
    ),
];

/// How far the arms of a middle's cross reach, points.
const CROSS: f32 = 5.0;

/// Registers `preview.outlines`.
pub(super) fn register(registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
    let options = LayerOutline::ALL.map(|outline| ChoiceOption {
        id: outline.choice_id().to_owned(),
        label: match outline {
            LayerOutline::Bounds => "Outline box",
            LayerOutline::LayerBox => "Layer box",
            LayerOutline::PrintBox => "Print box",
            LayerOutline::Pieces => "Pieces",
            LayerOutline::Hollows => "Hollows",
            LayerOutline::Middles => "Centres",
            LayerOutline::Circles => "Circles",
            LayerOutline::Triangles => "Triangles",
        }
        .to_owned(),
    });
    let what = ParamDef {
        name: name("what"),
        label: "Outline".to_owned(),
        help: "Which outline to draw or leave.".to_owned(),
        ty: ParamType::Choice {
            options: options.to_vec(),
        },
        default: None,
    };
    let on = ParamDef {
        name: name("on"),
        label: "Draw".to_owned(),
        help: "Whether it is drawn.".to_owned(),
        ty: ParamType::Bool,
        default: Some(Value::Bool(true)),
    };
    let params = ParamSchema::new(vec![what, on])
        .expect("the outline's settings are valid")
        .grouped_as_options();
    let command = CommandDef::new(
        command_id("preview.outlines"),
        "Outline layer picture",
        |context, params| {
            let what = LayerOutline::ALL.into_iter().find(|outline| {
                matches!(params.get(&name("what")), Some(Value::Choice(id)) if id == outline.choice_id())
            });
            let on = !matches!(params.get(&name("on")), Some(Value::Bool(false)));
            if let Some(what) = what {
                filters::change(context.session(), |view| view.outlines[what as usize] = on);
            }
            Ok(())
        },
    );
    registrar.command(command.with_params(params).internal())
}

/// The "Outlines" button with its menu. It is lit while an outline is drawn.
pub(super) fn menu(ui: &mut Ui, cx: &mut PanelContext<'_>) {
    let view = cx.session().layer_view();
    let button = egui::Button::new(cx.strings().text(OutlineText::Outlines))
        .selected(view.outlines.contains(&true));
    let help = cx.strings().text(OutlineText::OutlinesHelp);
    let (response, _) = MenuButton::from_button(button).ui(ui, |ui| {
        for (outline, label, help, _) in ENTRIES {
            let mut on = view.shows(outline);
            let response = ui
                .checkbox(&mut on, cx.strings().text(label))
                .on_hover_text(cx.strings().text(help));
            if response.clicked() {
                let values = [
                    (name("what"), Value::Choice(outline.choice_id().to_owned())),
                    (name("on"), Value::Bool(on)),
                ];
                cx.run_command(command_id("preview.outlines"), values.into(), None);
            }
        }
    });
    response.on_hover_text(help);
}

/// Draws the boxes that `on` names round all that the layer cures, whose box is `layer`, and round
/// all that the print cures, whose box is `print`, each as the plate is seen from above.
pub(super) fn boxes(
    painter: &Painter,
    frame: Frame,
    on: [bool; 8],
    layer: Option<[[u32; 2]; 2]>,
    print: Option<[[u32; 2]; 2]>,
) {
    for (outline, around) in [
        (LayerOutline::PrintBox, print),
        (LayerOutline::LayerBox, layer),
    ] {
        let Some(around) = around.filter(|_| on[outline as usize]) else {
            continue;
        };
        let [first, past] = around.map(|corner| frame.at(corner.map(f64::from)));
        let colour = theme::colour(painter.ctx(), ENTRIES[outline as usize].3);
        let around = egui::Rect::from_two_pos(first, past);
        let stroke = Stroke::new(1.0, colour);
        painter.rect_stroke(around, 0.0, stroke, egui::StrokeKind::Outside);
    }
}

/// The borders of a layer and what is told of them, as the plate is seen from above.
pub(super) struct Traced {
    pub(super) of: Arc<SeenLayer>,
    rings: Vec<Vec<[f64; 2]>>,
    outlines: Vec<PieceOutline>,
}

impl Traced {
    /// Reads the borders of `of`, on a screen of pixels of `pixel_mm` that `mirrored` flips.
    pub(super) fn new(of: Arc<SeenLayer>, mirrored: bool, pixel_mm: [f64; 2]) -> Traced {
        vulcan_prof::scope!(crate::prof::UI, "layer_outlines");
        let size = [of.runs.width(), of.runs.height()];
        let cured = cure(&of.runs, size, pixel_mm);
        let (mut rings, mut outlines) = (borders(&cured), outlines(&cured));
        if mirrored {
            let width = size[0];
            let over = |x: f64| f64::from(width) - x;
            // Flipping turns a ring round, so its corners are read from the other end.
            for ring in &mut rings {
                ring.reverse();
                for point in ring {
                    point[0] = over(point[0]);
                }
            }
            for outline in &mut outlines {
                let [[x0, y0], [x1, y1]] = outline.around_px;
                outline.around_px = [[width - x1, y0], [width - x0, y1]];
                outline.middle_px[0] = over(outline.middle_px[0]);
                outline.circle_px.0[0] = over(outline.circle_px.0[0]);
            }
        }
        Traced {
            of,
            rings,
            outlines,
        }
    }

    /// The triangles that fill the pieces in `part`.
    pub(super) fn triangles(&self, part: Part) -> Vec<[[f64; 2]; 3]> {
        vulcan_prof::scope!(crate::prof::UI, "layer_triangles");
        let mut shown = false;
        let rings: Vec<Vec<[f64; 2]>> = self
            .rings
            .iter()
            .zip(&self.outlines)
            .filter(|(_, outline)| {
                // A hollow goes with the piece round it, which comes before it.
                if !outline.hollow {
                    shown = in_view(outline, part);
                }
                shown
            })
            .map(|(ring, _)| ring.clone())
            .collect();
        triangles(&rings)
    }

    /// Draws the outlines that `on` names, of the pieces in view.
    pub(super) fn paint(
        &self,
        painter: &Painter,
        frame: Frame,
        on: [bool; 8],
        triangles: &[[[f64; 2]; 3]],
    ) {
        let shows = |outline: LayerOutline| on[outline as usize];
        let stroke = |outline: LayerOutline| {
            let colour = theme::colour(painter.ctx(), ENTRIES[outline as usize].3);
            Stroke::new(1.0, colour)
        };
        if shows(LayerOutline::Triangles) {
            for corners in triangles {
                // Side by side and not as one line, whose corners would run far past a thin
                // triangle.
                let [a, b, c] = corners.map(|corner| frame.at(corner));
                for side in [[a, b], [b, c], [c, a]] {
                    painter.line_segment(side, stroke(LayerOutline::Triangles));
                }
            }
        }
        for (ring, outline) in self.rings.iter().zip(&self.outlines) {
            if !in_view(outline, frame.part) {
                continue;
            }
            let border = if outline.hollow {
                LayerOutline::Hollows
            } else {
                LayerOutline::Pieces
            };
            if shows(border) {
                let points = ring.iter().map(|&corner| frame.at(corner)).collect();
                painter.add(egui::Shape::closed_line(points, stroke(border)));
            }
            if shows(LayerOutline::Bounds) {
                let [first, past] = outline
                    .around_px
                    .map(|corner| frame.at(corner.map(f64::from)));
                let around = egui::Rect::from_two_pos(first, past);
                let stroke = stroke(LayerOutline::Bounds);
                painter.rect_stroke(around, 0.0, stroke, egui::StrokeKind::Middle);
            }
            if outline.hollow {
                continue;
            }
            if shows(LayerOutline::Middles) {
                let middle = frame.at(outline.middle_px);
                let stroke = stroke(LayerOutline::Middles);
                for arm in [egui::vec2(CROSS, 0.0), egui::vec2(0.0, CROSS)] {
                    painter.line_segment([middle - arm, middle + arm], stroke);
                }
            }
            if shows(LayerOutline::Circles) {
                let (centre, radius) = outline.circle_px;
                let across = scales(frame.part.zoom, frame.part.tall)[0];
                let radius = (radius * across / frame.ppp) as f32;
                painter.circle_stroke(frame.at(centre), radius, stroke(LayerOutline::Circles));
            }
        }
    }
}

/// Whether the box of `outline` reaches into `part`.
fn in_view(outline: &PieceOutline, part: Part) -> bool {
    let scale = scales(part.zoom, part.tall);
    [0, 1].into_iter().all(|axis| {
        let past = part.from[axis] + f64::from(part.size[axis]) / scale[axis];
        f64::from(outline.around_px[1][axis]) > part.from[axis]
            && f64::from(outline.around_px[0][axis]) < past
    })
}
