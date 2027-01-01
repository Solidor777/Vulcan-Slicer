// SPDX-License-Identifier: AGPL-3.0-only
//! What stands around the picture: the tool rail, the number bar, the "Showing step" bar and the
//! empty view.

#[cfg(test)]
mod tests;

use std::path::Path;

use eframe::egui::containers::menu::{MenuButton, MenuConfig};
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, Id, InnerResponse, Rect, Ui};
use glam::DVec3;
use vulcan_cmd::{Action, ParamValues, Value};
use vulcan_graph::frames::{turn_angles, turn_matrix};
use vulcan_graph::{GestureId, ObjectId, ParamDef, ParamType, Unit, scene};
use vulcan_render::{GizmoDrawing, GizmoLine};

use super::drag::{cancel_drag, centre_value, scale_settings, settings, shown_steps};
use super::scene::{Target, selected_nodes, text};
use super::{Tool, command_id, name};
use crate::editors::{show_field, take_cancelled_gestures, taken_back, with_help};
use crate::invoke::select_all;
use crate::labels::shortcut_text;
use crate::lists::kind_is;
use crate::palette::PaletteText;
use crate::shortcuts::claim_escape;
use crate::strings::{Text, define_texts};
use crate::theme::{self, Role};
use crate::{EditorEnv, FieldValue, PanelContext, ParamEdit};

define_texts! {
    pub enum View3dText {
        /// Placeholders: `model`, `step`, `count`.
        ShowingStep => "view3d.showing_step" = "{model}: step {step} of {count}",
        ShowingStepHelp => "view3d.showing_step_help" = "New steps are added after this one.",
        Select => "view3d.select" = "Select",
        Move => "view3d.move" = "Move",
        Turn => "view3d.turn" = "Rotate",
        Scale => "view3d.scale" = "Scale",
        Free => "view3d.free" = "Free",
        Top => "view3d.top" = "Top",
        Bottom => "view3d.bottom" = "Bottom",
        Front => "view3d.front" = "Front",
        Back => "view3d.back" = "Back",
        Left => "view3d.left" = "Left",
        Right => "view3d.right" = "Right",
        ShowFinal => "view3d.show_final" = "Show final",
        DropFiles => "view3d.drop_files" = "Drop model files here",
        Import => "view3d.import" = "Import…",
        OpenProject => "view3d.open_project" = "Open project…",
        RecentProjects => "view3d.recent_projects" = "Recent projects",
        NoGraphics => "view3d.no_graphics" = "The 3D view needs a graphics card.",
        /// Placeholders: `help`, `key`.
        ToolHint => "view3d.tool_hint" = "{help} ({key})",
        SelectHelp => "view3d.select_help" = "Click a model to select it.",
        MoveHelp => "view3d.move_help" = "Drag a model across the plate.",
        TurnHelp => "view3d.turn_help" = "Drag a ring to rotate a model.",
        ScaleHelp => "view3d.scale_help" = "Drag a handle to resize a model.",
        LayOnFaceHelp => "view3d.lay_on_face_help" = "Click a flat area to put it on the plate.",
        CutHelp => "view3d.cut_help" = "Parts a model along a plane.",
        AttachHelp => "view3d.attach_help"
            = "Fix one model to a place on another. Drag the mark to adjust; Esc cancels.",
        DrainHoleHelp => "view3d.drain_hole_help"
            = "Add holes that let resin out. Drag a hole to move it, Delete removes it.",
        PaintHelp => "view3d.paint_help"
            = "Paint where a rough surface or supports go. [ and ] change the brush size.",
        PickSupportHelp => "view3d.pick_support_help" = "Click a support to select it.",
        AddSupportHelp => "view3d.add_support_help" = "Click a model to add a support.",
        BraceHelp => "view3d.brace_help" = "Click two supports to brace them.",
        Hide => "view3d.hide" = "Hide",
        FrameAll => "view3d.frame_all" = "Frame all",
        LookFrom => "view3d.look_from" = "Look from",
        LayOnFace => "view3d.lay_on_face" = "Lay on face",
        AddSupport => "view3d.add_support" = "Add",
        Brace => "view3d.brace" = "Brace",
        SupportType => "view3d.support_type" = "Type",
        SupportShape => "view3d.support_shape" = "Shape",
        Tree => "view3d.tree" = "Tree",
        Vertical => "view3d.vertical" = "Vertical",
        Angled => "view3d.angled" = "Angled",
        Fin => "view3d.fin" = "Fin",
        OneChosen => "view3d.one_chosen" = "1 support chosen",
        Chosen => "view3d.supports_chosen" = "{count} supports chosen",
        OneFinChosen => "view3d.one_fin_chosen" = "1 fin chosen",
        FinsChosen => "view3d.fins_chosen" = "{count} fins chosen",
        ClickFinStart => "view3d.click_fin_start" = "Click where the fin begins",
        ClickFinEnd => "view3d.click_fin_end" = "Click where it ends",
        ClickFinMoved => "view3d.click_fin_moved" = "Click the new place of the fin's end",
        Layer => "view3d.layer" = "Layer",
        Duplicate => "view3d.duplicate" = "Duplicate",
        HowMany => "view3d.how_many" = "How many?",
        Arrange => "view3d.arrange" = "Arrange",
        Turns => "view3d.turns" = "Rotate models",
        ArrangeHelp => "view3d.arrange_help" = "Places the models on the plate, apart from each other.",
        ArrangeMore => "view3d.arrange_more" = "Arrange options",
        ArrangeMoreHelp => "view3d.arrange_more_help" = "Sets how Arrange places the models.",
        KeepOnPlate => "view3d.keep_on_plate" = "Keep on plate",
        KeepOnPlateHelp => "view3d.keep_on_plate_help"
            = "A turned or scaled model that stood on the plate stands on it again.",
        Width => "view3d.width" = "Width",
        Depth => "view3d.depth" = "Depth",
        Height => "view3d.height" = "Height",
        PaintSkin => "view3d.paint_skin" = "Skin",
        PaintSkinHelp => "view3d.paint_skin_help" = "Paints where the rough surface (skin) goes.",
        PaintSupports => "view3d.paint_supports" = "Supports",
        PaintSupportsHelp => "view3d.paint_supports_help" = "Paints where supports (thin struts that hold the model up) go.",
        ChooseToPaint => "view3d.choose_to_paint" = "Choose what to paint.",
        AddSupportsFirst => "view3d.add_supports_first" = "Add supports first.",
        NothingHollow => "view3d.nothing_hollow" = "Nothing hollow here yet.",
        Section => "view3d.section" = "Cross-section",
        SectionHelp => "view3d.section_help"
            = "Cuts the picture open so you can see inside. The models do not change.",
        LayersHelp => "view3d.layers_help" = "Cuts level, the way the layers lie.",
        AxisXHelp => "view3d.axis_x_help" = "Cuts upright, across the width of the plate.",
        AxisYHelp => "view3d.axis_y_help" = "Cuts upright, across the depth of the plate.",
        Flip => "view3d.flip" = "Flip",
        FlipHelp => "view3d.flip_help" = "Keeps the other side of the cut.",
        Slab => "view3d.slab" = "Slab",
        SlabHelp => "view3d.slab_help" = "Shows only a slice of the models at the cut.",
        Thickness => "view3d.thickness" = "Thickness",
        ThicknessHelp => "view3d.thickness_help" = "How thick the slice is.",
        Look => "view3d.look" = "Look",
        LookHelp => "view3d.look_help"
            = "How the models are drawn: solid, see-through or only their edges. Also switches between the models and the sliced layers.",
        Solid => "view3d.solid" = "Solid",
        SolidHelp => "view3d.solid_help" = "Shaded surfaces that hide what is behind them.",
        Xray => "view3d.xray" = "X-ray",
        XrayHelp => "view3d.xray_help"
            = "See-through surfaces, so that what is inside shows. Shift+X switches it.",
        Wireframe => "view3d.wireframe" = "Wireframe",
        WireframeHelp => "view3d.wireframe_help" = "Only the edges of the triangles.",
        Colours => "view3d.colours" = "Colours",
        ColoursHelp => "view3d.colours_help"
            = "What the colours on the models show: their own colour, faces that may need supports, how hard layers pull and more.",
        OwnColour => "view3d.own_colour" = "Model",
        OwnColourHelp => "view3d.own_colour_help" = "Each model in its own colour.",
        Peel => "view3d.peel" = "Peel",
        PeelHelp => "view3d.peel_help" = "Each layer in the colour of the value the Peel panel shows.",
        SliceFirst => "view3d.slice_first" = "Slice first.",
        SliceAgain => "view3d.slice_again" = "The slice is old. Slice again.",
        Body => "view3d.body" = "Models or layers",
        Models => "view3d.models" = "Models",
        ModelsHelp => "view3d.models_help" = "Shows the models and supports as you made them.",
        SlicedLayers => "view3d.sliced_layers" = "Sliced layers",
        SlicedLayersHelp => "view3d.sliced_layers_help"
            = "Shows what the printer will harden, layer by layer. Very fine detail shows only in the layer picture.",
        LayersNotInSupport => "view3d.layers_not_in_support" = "Supports are changed on the models.",
        LayersNoWire => "view3d.layers_no_wire"
            = "Sliced layers have no edges of their own to draw.",
        LayersNoOverhang => "view3d.layers_no_overhang"
            = "Layer steps face only up, down or sideways, so slopes cannot be read.",
        LayersRemoved => "view3d.layers_removed" = "Not printed",
        LayersRemovedHelp => "view3d.layers_removed_help"
            = "Tiny loose bits that are left out of the print.",
        LayersAdded => "view3d.layers_added" = "Added",
        LayersAddedHelp => "view3d.layers_added_help"
            = "Material added to hold loose pieces.",
        LayersBuilding => "view3d.layers_building" = "Building sliced layers",
        /// Placeholder: `share`.
        LayersBuildingShare => "view3d.layers_building_share"
            = "Building sliced layers: {share} %",
        LayersFailed => "view3d.layers_failed"
            = "Sliced layers cannot be built. The models are shown.",
        /// Placeholder: `size`.
        LayersGaps => "view3d.layers_gaps" = "Gaps under {size} mm may look closed",
        LayersGapsHelp => "view3d.layers_gaps_help"
            = "This view draws the print in blocks larger than the printer's dots. The layer picture shows every dot.",
        Old => "view3d.old" = "Old",
        OldHelp => "view3d.old_help" = "The plate has changed since it was sliced.",
        /// Placeholder: `value`.
        OldValue => "view3d.old_value" = "{value}, old",
        OfModel => "view3d.of_model" = "{model}: {words}",
        /// Placeholder: `value`.
        Under => "view3d.under" = "Under {value}",
        /// Placeholders: `low`, `high`.
        Between => "view3d.between" = "{low} to {high}",
        /// Placeholder: `value`.
        Over => "view3d.over" = "Over {value}",
        SuddenGrowth => "view3d.sudden_growth" = "Sudden growth",
        SuddenGrowthHelp => "view3d.sudden_growth_help"
            = "A layer much larger than the one below it.",
        BottomLayers => "view3d.bottom_layers" = "Bottom layers",
        TransitionLayers => "view3d.transition_layers" = "Transition layers",
        Overhang => "view3d.overhang" = "Overhang",
        OverhangHelp => "view3d.overhang_help"
            = "Marks faces that look down, the flatter ones more strongly. They may need supports.",
        Zones => "view3d.zones" = "Exposure zones",
        ZonesHelp => "view3d.zones_help"
            = "Marks the bottom layers and the transition layers after them. Needs a printer and a resin.",
        Contact => "view3d.contact" = "Plate contact",
        ContactHelp => "view3d.contact_help"
            = "Whether the print will stay on the build plate: the more of it that lies on the plate, the better. Needs a printer and a resin.",
        OnPlate => "view3d.on_plate" = "On the plate",
        OnPlateHelp => "view3d.on_plate_help" = "Faces that stick to the build plate.",
        LowUnderside => "view3d.low_underside" = "Low underside",
        LowUndersideHelp => "view3d.low_underside_help"
            = "Faces that look down just above the plate, on a model without supports. They may print badly; add supports under them.",
        ContactArea => "view3d.contact_area" = "Contact: {area} mm²",
        ContactShare => "view3d.contact_share" = "{share} % of largest layer",
        NoContact => "view3d.no_contact" = "Not on plate",
        Excellent => "view3d.excellent" = "Excellent",
        Good => "view3d.good" = "Good",
        Weak => "view3d.weak" = "Weak",
        Poor => "view3d.poor" = "Poor",
        SliceForContact => "view3d.slice_for_contact" = "Slice for area",
        PullHelp => "view3d.pull_help"
            = "Peel force: how hard the printer pulls when it lifts a layer off the clear film. Each part has the colour of its own pull. A suction cup, a hollow that sticks to the film, adds its pull to the walls round it.",
        Largest => "view3d.largest_pull" = "Largest: {value}",
        /// Placeholders: `value`, `limit`.
        LargestOfLimit => "view3d.largest_pull_of_limit" = "Largest: {value} of {limit}",
        LargestHelp => "view3d.largest_pull_help" = "The strongest pull on any one part.",
        Stable => "view3d.stable" = "Stable",
        Tipping => "view3d.tipping" = "Likely to tip",
        /// Placeholders: `verdict`, `area`.
        VerdictArea => "view3d.verdict_area" = "{verdict}, {area} mm² on plate",
        Show => "view3d.show" = "Show",
        ShowHelp => "view3d.show_help" = "What shows besides the models, and the light on them.",
        Issues => "view3d.issues" = "Issues",
        IssuesHelp => "view3d.issues_help" = "Shows the issues on the models.",
        SizeBox => "view3d.size_box" = "Size box",
        SizeBoxHelp => "view3d.size_box_help" = "A box round the model with its sizes.",
        /// Placeholders: `length`.
        Length => "view3d.length" = "{length} mm",
        Balance => "view3d.balance" = "Balance",
        BalanceHelp => "view3d.balance_help"
            = "Shows where the weight falls. Stable: the weight is over the part that sticks to the plate. Likely to tip: it is beside it, so widen the foot or add supports.",
        CutPart => "view3d.cut_part" = "Cut part",
        CutPartHelp => "view3d.cut_part_help" = "Draws what is cut away faintly.",
        CutPartNeedsCut => "view3d.cut_part_needs_cut" = "Turn on Cross-section first.",
        Light => "view3d.light" = "Light",
        LightHelp => "view3d.light_help" = "Where the light comes from.",
        Headlight => "view3d.headlight" = "Headlight",
        HeadlightHelp => "view3d.headlight_help" = "Lit from where you look.",
        Studio => "view3d.studio" = "Studio",
        StudioHelp => "view3d.studio_help"
            = "Lit from the upper left front and weakly from behind.",
        Flat => "view3d.flat" = "Flat",
        FlatHelp => "view3d.flat_help" = "No shading: every face shows its colour as it is.",
        Layers => "view3d.layers" = "Layers",
        AxisX => "view3d.axis_x" = "X",
        AxisY => "view3d.axis_y" = "Y",
        AxisZ => "view3d.axis_z" = "Z",
        Cut => "view3d.cut" = "Cut model",
        ChooseModel => "view3d.choose_model" = "Choose a model first.",
        PlaneXHelp => "view3d.plane_x_help" = "Cuts upright, across the width.",
        PlaneYHelp => "view3d.plane_y_help" = "Cuts upright, across the depth.",
        PlaneZHelp => "view3d.plane_z_help" = "Cuts level.",
        SideA => "view3d.side_a" = "A",
        SideB => "view3d.side_b" = "B",
        Attach => "view3d.attach" = "Attach",
        DrainHole => "view3d.drain_hole" = "Drain hole",
        Paint => "view3d.paint" = "Paint",
        KeepThis => "view3d.keep_this" = "Keep A",
        KeepThisHelp => "view3d.keep_this_help" = "Keeps the side marked A.",
        KeepOther => "view3d.keep_other" = "Keep B",
        KeepOtherHelp => "view3d.keep_other_help" = "Keeps the side marked B.",
        KeepBoth => "view3d.keep_both" = "Keep both",
        KeepBothHelp => "view3d.keep_both_help" = "Keeps both sides.",
        CutNow => "view3d.cut_now" = "Cut now",
        CutNowHelp => "view3d.cut_now_help" = "Cuts the model at the plane.",
        NoCavity => "view3d.no_cavity" = "No cavity here",
        OpenModel => "view3d.open_model" = "This model is not closed.",
        SupportsApart => "view3d.supports_apart"
            = "Supports may cross each other.",
        SupportsApartHelp => "view3d.supports_apart_help" = "Join the two models to support them as one.",
        Join => "view3d.join" = "Join",
        Fill => "view3d.fill" = "Fill",
        MoveFieldHelp => "view3d.move_field_help"
            = "Where the model is. X goes left to right, Y front to back, Z up.",
        TurnFieldHelp => "view3d.turn_field_help"
            = "Turns the model around a line. X goes left to right, Y front to back, Z up.",
        ScaleFieldHelp => "view3d.scale_field_help"
            = "How big the model is compared with its file. 100 % is unchanged.",
        WidthHelp => "view3d.width_help"
            = "How wide the model is along its own sides, also when it lies turned.",
        DepthHelp => "view3d.depth_help"
            = "How deep the model is along its own sides, also when it lies turned.",
        HeightHelp => "view3d.height_help"
            = "How tall the model is along its own sides, also when it lies turned.",
        MoveManyHelp => "view3d.move_many_help"
            = "Moves all the chosen models together. X goes left to right, Y front to back, Z up.",
        TurnManyHelp => "view3d.turn_many_help"
            = "Turns all the chosen models together around one line. X goes left to right, Y front to back, Z up.",
        ScaleManyHelp => "view3d.scale_many_help"
            = "Makes all the chosen models larger or smaller together.",
        WidthManyHelp => "view3d.width_many_help"
            = "How wide the chosen models are together, left to right on the plate.",
        DepthManyHelp => "view3d.depth_many_help"
            = "How deep the chosen models are together, front to back on the plate.",
        HeightManyHelp => "view3d.height_many_help"
            = "How tall the chosen models are together.",
        FillHelp => "view3d.fill_help"
            = "One click paints a whole area, up to where the surface bends sharply.",
        Erase => "view3d.erase" = "Erase",
        EraseHelp => "view3d.erase_help" = "Takes paint away instead of adding it.",
        Clear => "view3d.clear" = "Clear",
        ClearHelp => "view3d.clear_help" = "Removes all the paint of this step.",
        /// Placeholder: `step`.
        PaintingStep => "view3d.painting_step" = "Painting: {step}",
        PaintingNewSkin => "view3d.painting_new_skin" = "Painting a new skin",
        DeleteModel => "view3d.delete_model" = "Delete model",
        ClickToCut => "view3d.click_to_cut" = "Click the model to cut with. {model} is kept.",
        ClickToJoin => "view3d.click_to_join" = "Click the model to join. {model} is kept.",
        ClickToIntersect => "view3d.click_to_intersect" = "Click the model to intersect. {model} is kept.",
        Measure => "view3d.measure" = "Measure",
        MeasureHelp => "view3d.measure_help" = "Click twice for a distance. Escape ends.",
        /// Placeholders: `length`, `x`, `y`, `z`.
        Measured => "view3d.measured" = "{length} mm (across {x}, deep {y}, up {z})",
        Play => "view3d.play" = "Play",
        PlayHelp => "view3d.play_help" = "Moves up through the layers. A key stops it.",
        SpeedHelp => "view3d.speed_help" = "How fast to play; 1× is 10 layers a second.",
        Turntable => "view3d.turntable" = "Turntable",
        SavePicture => "view3d.save_picture" = "Save picture",
        CopyPicture => "view3d.copy_picture" = "Copy picture",
        /// Placeholder: `side`.
        CubeHelp => "view3d.cube_help" = "Look from: {side}",
        /// Placeholder: `percent`.
        Zoom => "view3d.zoom" = "{percent} %",
        ZoomHelp => "view3d.zoom_help"
            = "Approximate: at 100 % one millimetre of the model is one on the screen.",
    }
}

/// The width of the box for the number of copies, in logical pixels.
const COUNT_WIDTH: f32 = 48.0;

/// The width of the column of tool buttons, in logical pixels.
const RAIL_WIDTH: f32 = 64.0;

/// A control of a wrapping bar with the names before it, which go to the next row together.
pub(super) fn named<R>(
    ui: &mut Ui,
    names: &[&str],
    control: impl FnOnce(&mut Ui) -> InnerResponse<R>,
) -> R {
    // The control's width is known once it has been drawn.
    let id = ui.scope_id().with(("named", names));
    let drawn = ui.data(|data| data.get_temp::<f32>(id));
    let font = egui::TextStyle::Body.resolve(ui.style());
    let gap = ui.spacing().item_spacing.x;
    let mut width = drawn.unwrap_or(ui.spacing().interact_size.x);
    for name in names {
        let ink = ui.visuals().text_color();
        let galley = ui
            .painter()
            .layout_no_wrap((*name).to_owned(), font.clone(), ink);
        width += galley.size().x + gap;
    }
    if width > ui.available_size_before_wrap().x && ui.cursor().left() > ui.max_rect().left() {
        ui.end_row();
    }
    for name in names {
        ui.label(*name);
    }
    let InnerResponse { inner, response } = control(ui);
    let width = response.rect.width();
    ui.data_mut(|data| data.insert_temp(id, width));
    inner
}

/// The hover text `help` of a control that does `action`, with the key of the action where it has
/// one.
pub(super) fn hint(cx: &PanelContext<'_>, action: &Action, help: &str) -> String {
    match shortcut_text(cx.session(), action, cx.platform()) {
        Some(key) => cx
            .strings()
            .format(View3dText::ToolHint, &[("help", help), ("key", &key)]),
        None => help.to_owned(),
    }
}

/// The column of tool buttons, all as wide as the column.
pub(super) fn tool_rail(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    command: &str,
    tools: &[(&str, View3dText, View3dText)],
    active: &str,
) {
    let size = egui::vec2(RAIL_WIDTH, ui.available_height());
    let justified = egui::Layout::top_down(egui::Align::Min).with_cross_justify(true);
    ui.allocate_ui_with_layout(size, justified, |ui| {
        ui.set_width(RAIL_WIDTH);
        for &(id, label, help) in tools {
            let label = cx.strings().text(label).to_owned();
            let action = Action::Choice {
                command: command_id(command),
                option: id.to_owned(),
            };
            let help = hint(cx, &action, cx.strings().text(help));
            if ui
                .selectable_label(id == active, label)
                .on_hover_text(help)
                .clicked()
            {
                let settings = ParamValues::from([(name("tool"), Value::Choice(id.to_owned()))]);
                cx.run_command(command_id(command), settings, None);
            }
        }
    });
}

/// The blue bar naming the shown step, while the selected model, else any, shows one. It lies over
/// the top of the picture in `rect`, so that the picture keeps its size and stays still while the
/// person goes from step to step.
pub(super) fn step_bar(ui: &mut Ui, cx: &mut PanelContext<'_>, rect: Rect) -> f32 {
    let session = cx.session();
    let shown = session.shown();
    let selected = session.selection().primary();
    let Some((model, step)) = selected
        .and_then(|model| shown.get_key_value(&model))
        .or_else(|| shown.iter().next())
    else {
        return 0.0;
    };
    let steps = scene::steps_of(session.editor().document(), *model);
    let Some(index) = steps.iter().position(|known| known == step) else {
        return 0.0;
    };
    let model_name = session
        .editor()
        .document()
        .object(*model)
        .map_or("", |object| text(object, "name"));
    let words = cx.strings().format(
        View3dText::ShowingStep,
        &[
            ("model", model_name),
            ("step", &(index + 1).to_string()),
            ("count", &steps.len().to_string()),
        ],
    );
    // The bar takes the clicks on it, which would else select the model behind it.
    let builder = egui::UiBuilder::new()
        .max_rect(rect)
        .sense(egui::Sense::click_and_drag());
    let drawn = ui.scope_builder(builder, |ui| {
        let fill = theme::colour(ui.ctx(), Role::StepBar);
        let frame = egui::Frame::new()
            .fill(fill)
            .inner_margin(4)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let help = cx.strings().text(View3dText::ShowingStepHelp);
                    ui.colored_label(theme::readable_on(fill), words)
                        .on_hover_text(help);
                    if ui
                        .button(cx.strings().text(View3dText::ShowFinal))
                        .clicked()
                    {
                        let settings = ParamValues::from([
                            (name("model"), Value::Ref(Some(*model))),
                            (name("step"), Value::Ref(None)),
                        ]);
                        cx.run_command(command_id("step.show"), settings, None);
                    }
                    ui.allocate_space(egui::vec2(ui.available_width(), 0.0));
                });
            });
        frame.response.rect.height()
    });
    drawn.inner
}

/// A drag of a number that is under way.
pub(super) struct NumberDrag {
    gesture: GestureId,
    /// The numbers the drag has sent so far.
    sent: DVec3,
    /// The size at a factor of one when the drag began, millimetres along the axes of the scale.
    per_mm: Option<DVec3>,
    /// Where the handles stood when the drag began, in world millimetres: the point a turn or a
    /// scale of several models keeps still for the whole drag.
    centre: DVec3,
    /// The shown step of each model when the drag began, which a cancel puts back.
    shown: Vec<(ObjectId, ObjectId)>,
}

/// The three numbers of the active tool, or an empty field's height while nothing that shows is
/// selected, so that selecting does not move the picture. A typed or dragged number changes the selection;
/// one drag of a number is one history entry.
pub(super) fn number_bar(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    tool: Tool,
    target: Option<(&Target, Option<DVec3>)>,
    keep_on_plate: bool,
    drag: &mut Option<NumberDrag>,
) {
    match target {
        Some(target) => numbers(ui, cx, tool, target, keep_on_plate, drag),
        // A field that does not show gives the empty row the height of one with fields.
        None => {
            ui.add_visible(false, egui::DragValue::new(&mut 0.0));
        }
    }
    for gesture in take_cancelled_gestures(ui.ctx()) {
        let shown = drag.take().filter(|drag| drag.gesture == gesture);
        cancel_drag(cx, gesture, shown.map_or_else(Vec::new, |drag| drag.shown));
    }
}

/// The distance and the turn switch that the Arrange button of the bar sends; each is the
/// command's own default until changed.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ArrangeBar {
    gap_mm: Option<f64>,
    fixed: bool,
}

impl ArrangeBar {
    /// The settings `plate.arrange` runs with.
    pub(super) fn settings(&self) -> ParamValues {
        let mut values = ParamValues::from([(name("turns"), Value::Bool(!self.fixed))]);
        if let Some(value) = self.gap_mm {
            let unit = Unit::Millimetre;
            values.insert(name("gap"), Value::Number { value, unit });
        }
        values
    }

    /// The buttons of the bar while no tool shows numbers: Duplicate, and Arrange with an arrow
    /// that opens its settings. Says whether Duplicate was chosen.
    pub(super) fn show(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, models: bool) -> bool {
        let selected = !selected_nodes(cx.session()).is_empty();
        let copy = egui::Button::new(cx.strings().text(View3dText::Duplicate));
        let copy = ui
            .add_enabled(selected, copy)
            .on_hover_text(cx.strings().text(PaletteText::DuplicateHelp))
            .on_disabled_hover_text(cx.strings().text(View3dText::ChooseModel))
            .clicked();
        let help = cx.strings().text(View3dText::ArrangeHelp);
        let arrange = egui::Button::new(cx.strings().text(View3dText::Arrange));
        let arrange = ui
            .add_enabled(models, arrange)
            .on_hover_text(help)
            .on_disabled_hover_text(help)
            .clicked();
        let config =
            MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let (more, _) = MenuButton::new("⏷")
            .config(config)
            .ui(ui, |ui| self.settings_menu(ui, cx, models));
        more.accessible_name(cx.strings().text(View3dText::ArrangeMore))
            .on_hover_text(cx.strings().text(View3dText::ArrangeMoreHelp));
        if arrange {
            cx.run_command(command_id("plate.arrange"), self.settings(), None);
        }
        copy
    }

    /// The settings of Arrange.
    fn settings_menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, models: bool) {
        let registry = cx.session().registry();
        let Some(params) = registry
            .command(&command_id("plate.arrange"))
            .map(|def| &def.params)
        else {
            return;
        };
        if let Some(gap) = params.get(&name("gap")) {
            let unit = Unit::Millimetre;
            let default = match gap.default {
                Some(Value::Number { value, .. }) => value,
                _ => 0.0,
            };
            let value = self.gap_mm.unwrap_or(default);
            let env = EditorEnv {
                strings: cx.strings(),
                enabled: models,
            };
            ui.horizontal(|ui| {
                ui.label(&gap.label).on_hover_text(&gap.help);
                let held = FieldValue::Single(Value::Number { value, unit });
                let (typed, field) = show_field(ui, gap, &held, &env);
                field
                    .on_hover_text(&gap.help)
                    .on_disabled_hover_text(&gap.help);
                let gesture = typed.as_ref().and_then(|typed| typed.gesture);
                let id = Id::unique("arrange_gap");
                if let Some(before) = taken_back(ui.ctx(), id, self.gap_mm, gesture) {
                    self.gap_mm = before;
                } else if let Some(typed) = typed
                    && let ParamEdit::Set(Value::Number { value, .. }) = typed.edit
                {
                    self.gap_mm = Some(value);
                }
            });
        }
        let help = params.get(&name("turns")).map_or("", |def| &def.help);
        let mut turns = !self.fixed;
        let label = cx.strings().text(View3dText::Turns);
        ui.add_enabled(models, egui::Checkbox::new(&mut turns, label))
            .on_hover_text(help)
            .on_disabled_hover_text(help);
        self.fixed = !turns;
    }
}

/// The question of Duplicate in the bar, with the number typed so far. Enter makes the copies.
/// Says whether the question stays.
pub(super) fn how_many(ui: &mut Ui, cx: &mut PanelContext<'_>, text: &mut String) -> bool {
    let question = cx.strings().text(View3dText::HowMany).to_owned();
    let response = named(ui, &[&question], |ui| {
        let edit = egui::TextEdit::singleline(text).desired_width(COUNT_WIDTH);
        let response = ui.add(edit).accessible_name(&question);
        InnerResponse::new(response.clone(), response)
    });
    if response.has_focus() {
        claim_escape(ui.ctx());
    }
    if !response.lost_focus() {
        // Typing replaces the number the box starts with.
        if !response.has_focus() {
            select_all(ui.ctx(), response.id, text);
            response.request_focus();
        }
        return true;
    }
    if ui.input(|input| input.key_pressed(egui::Key::Enter))
        && let Ok(count) = text.trim().parse()
    {
        let values = ParamValues::from([(name("count"), Value::Int(count))]);
        cx.run_command(command_id("object.copy"), values, None);
    }
    false
}

/// The lines that show where the selected step failed, drawn over the models.
pub(super) fn step_marks(ctx: &egui::Context, cx: &PanelContext<'_>, drawing: &mut GizmoDrawing) {
    let session = cx.session();
    let Some(step) = session.selected_step() else {
        return;
    };
    let document = session.editor().document();
    let model = session.selection().ids().iter().rev().copied();
    let Some(model) = model
        .into_iter()
        .find(|&model| scene::steps_of(document, model).contains(&step))
    else {
        return;
    };
    let marks = cx.evaluator().state(model, step).marks;
    let colour = theme::line_colour(ctx, Role::Failed);
    drawing.lines.extend(
        marks
            .iter()
            .map(|&[from, to]| GizmoLine { from, to, colour }),
    );
}

/// The number fields, the editors of the settings panel: those of the tool, and with Scale the
/// size in millimetres, with "Keep on plate" for Rotate and Scale.
fn numbers(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    tool: Tool,
    (target, size_mm): (&Target, Option<DVec3>),
    keep_on_plate: bool,
    drag: &mut Option<NumberDrag>,
) {
    // Several models, or a group, are sized along the plate and not along a model's own sides.
    let many = match target.nodes[..] {
        [only] => (cx.session().editor().document().object(only))
            .is_some_and(|object| kind_is(object, scene::GROUP)),
        _ => true,
    };
    let pick = |one, several| if many { several } else { one };
    let (label, help, unit, held) = match tool {
        Tool::Select
        | Tool::LayOnFace
        | Tool::Cut
        | Tool::Attach
        | Tool::DrainHole
        | Tool::Paint
        | Tool::Measure => return,
        Tool::Move => (
            View3dText::Move,
            pick(View3dText::MoveFieldHelp, View3dText::MoveManyHelp),
            Unit::Millimetre,
            target.moved,
        ),
        Tool::Turn => (
            View3dText::Turn,
            pick(View3dText::TurnFieldHelp, View3dText::TurnManyHelp),
            Unit::Radian,
            target.turn,
        ),
        Tool::Scale => (
            View3dText::Scale,
            pick(View3dText::ScaleFieldHelp, View3dText::ScaleManyHelp),
            Unit::Dimensionless,
            target.scale,
        ),
    };
    let help = cx.strings().text(help);
    if !ui.input(|input| input.pointer.any_down() || input.pointer.any_released()) {
        *drag = None;
    }
    // The selection of several objects holds no numbers of its own, so during a drag the fields
    // start from what the drag has sent.
    let now = drag.as_ref().map_or(held, |drag| drag.sent);
    let centre = drag.as_ref().map_or(target.centre, |drag| drag.centre);
    let per_mm = match drag {
        Some(drag) => drag.per_mm,
        None => size_mm
            .filter(|_| tool == Tool::Scale)
            .map(|size| size / held),
    };
    let (min, max) = if tool == Tool::Scale {
        (0.0001, 10000.0)
    } else {
        (f64::MIN, f64::MAX)
    };
    let label = cx.strings().text(label).to_owned();
    let mut wanted = now;
    let mut change = None;
    // The factor or number typed for one axis, which a linked scale gives to all three.
    let mut set = |axis: usize, value: f64, gesture: Option<GestureId>| {
        wanted[axis] = value;
        if tool == Tool::Scale && target.linked {
            wanted = now * (value / now[axis]);
        }
        change = Some(gesture);
    };
    for (axis, (axis_name, full_name)) in [
        ("X", Text::FieldPointX),
        ("Y", Text::FieldPointY),
        ("Z", Text::FieldPointZ),
    ]
    .into_iter()
    .enumerate()
    {
        let names = [label.as_str(), axis_name];
        let names = if axis == 0 { &names[..] } else { &names[1..] };
        let full = cx.strings().format(full_name, &[("param", &label)]);
        let ty = ParamType::Number { unit, min, max };
        // Each field of a tool and selection keeps an id of its own, under which refused text
        // stays.
        let salt = (tool.id(), &target.nodes, axis);
        let value = (now[axis], unit);
        if let Some((value, gesture)) = number(ui, cx, names, (full, ty, help), value, salt) {
            set(axis, value, gesture);
        }
    }
    if tool != Tool::Move {
        let mut on = keep_on_plate;
        let label = cx.strings().text(View3dText::KeepOnPlate);
        let help = cx.strings().text(View3dText::KeepOnPlateHelp);
        if ui.checkbox(&mut on, label).on_hover_text(help).changed() {
            let values = ParamValues::from([(name("on"), Value::Bool(on))]);
            cx.run_command(command_id("view.keep_on_plate"), values, None);
        }
    }
    if let Some(per_mm) = per_mm {
        // Percentages and sizes do not fit one row of a panel beside each other.
        ui.end_row();
        let unit = Unit::Millimetre;
        let sides = [
            (
                View3dText::Width,
                pick(View3dText::WidthHelp, View3dText::WidthManyHelp),
            ),
            (
                View3dText::Depth,
                pick(View3dText::DepthHelp, View3dText::DepthManyHelp),
            ),
            (
                View3dText::Height,
                pick(View3dText::HeightHelp, View3dText::HeightManyHelp),
            ),
        ];
        for (axis, (side, help)) in sides.into_iter().enumerate() {
            let help = cx.strings().text(help);
            let side = cx.strings().text(side).to_owned();
            let ty = ParamType::Number {
                unit,
                min: per_mm[axis] * min,
                max: per_mm[axis] * max,
            };
            let salt = ("size", &target.nodes, axis);
            let value = (per_mm[axis] * now[axis], unit);
            let full = (side.clone(), ty, help);
            if let Some((value, gesture)) = number(ui, cx, &[&side], full, value, salt) {
                set(axis, value / per_mm[axis], gesture);
            }
        }
    }
    let Some(gesture) = change else {
        return;
    };
    if wanted == now {
        return;
    }
    let nodes = &target.nodes;
    let (command, values) = match tool {
        Tool::Select
        | Tool::LayOnFace
        | Tool::Cut
        | Tool::Attach
        | Tool::DrainHole
        | Tool::Paint
        | Tool::Measure => return,
        Tool::Move => (
            "object.move",
            settings(nodes, vec![("by", Value::Point3(wanted - now))]),
        ),
        Tool::Turn => {
            // A drag of several models that drop back to the plate turns them anew from where it
            // began, as the ring does.
            let anew = gesture.filter(|_| keep_on_plate && nodes.len() > 1);
            let from = if let Some(gesture) = anew {
                cx.cancel_gesture(gesture);
                held
            } else {
                now
            };
            let turned = turn_matrix(wanted) * turn_matrix(from).transpose();
            let values = vec![
                ("by", Value::Rotation(turn_angles(turned, DVec3::ZERO))),
                ("centre", centre_value(nodes, centre)),
                ("keep_on_plate", Value::Bool(keep_on_plate)),
            ];
            ("object.turn", settings(nodes, values))
        }
        Tool::Scale => (
            "object.scale",
            scale_settings(nodes, wanted / now, centre, keep_on_plate),
        ),
    };
    if let Some(gesture) = gesture {
        let shown = match drag.take().filter(|drag| drag.gesture == gesture) {
            Some(drag) => drag.shown,
            None => shown_steps(cx, nodes),
        };
        *drag = Some(NumberDrag {
            gesture,
            sent: wanted,
            per_mm,
            centre,
            shown,
        });
    }
    cx.run_command(command_id(command), values, gesture);
}

/// One number field of the bar behind its names, called `full` to accessibility; the number typed
/// or dragged and the gesture of the drag, when there is one.
fn number(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    names: &[&str],
    (full, ty, help): (String, ParamType, &str),
    (value, unit): (f64, Unit),
    salt: impl std::hash::Hash + std::fmt::Debug,
) -> Option<(f64, Option<GestureId>)> {
    let def = ParamDef {
        name: name("value"),
        label: full,
        help: help.to_owned(),
        ty,
        default: None,
    };
    let value = FieldValue::Single(Value::Number { value, unit });
    let env = EditorEnv {
        strings: cx.strings(),
        enabled: true,
    };
    let typed = named(ui, names, |ui| {
        ui.push_id(salt, |ui| {
            let (typed, field) = show_field(ui, &def, &value, &env);
            with_help(field, &def.help);
            typed
        })
    });
    let typed = typed?;
    match typed.edit {
        ParamEdit::Set(Value::Number { value, .. }) => Some((value, typed.gesture)),
        _ => None,
    }
}

/// The width and the heights, in logical pixels, of the card of an empty view: the card, its
/// part without recent projects, the heading of the recent projects and one of them.
const CARD_WIDTH: f32 = 380.0;
const CARD_MARGIN: i8 = 20;
const CARD_HEIGHT: f32 = 110.0;
const RECENT_HEADING: f32 = 30.0;
const RECENT_ROW: f32 = 44.0;

/// The height of the card's two main buttons, in logical pixels.
const BUTTON_HEIGHT: f32 = 32.0;

/// What a view with no model says and offers, on a card in the middle of `rect`. The recent
/// projects that fit the view are listed, newest first.
pub(super) fn empty_view(ui: &mut Ui, cx: &mut PanelContext<'_>, rect: Rect) {
    let recent = cx.recent();
    let spare = (rect.height() - CARD_HEIGHT - RECENT_HEADING).max(0.0);
    let shown = recent.len().min((spare / RECENT_ROW) as usize);
    let list = if shown == 0 {
        0.0
    } else {
        RECENT_HEADING + RECENT_ROW * shown as f32
    };
    let size = egui::vec2(CARD_WIDTH.min(rect.width()), CARD_HEIGHT + list);
    let builder = egui::UiBuilder::new()
        .max_rect(Rect::from_center_size(rect.center(), size))
        .layout(egui::Layout::top_down(egui::Align::Min));
    ui.scope_builder(builder, |ui| {
        egui::Frame::popup(ui.style())
            .inner_margin(CARD_MARGIN)
            .show(ui, |ui| {
                ui.set_width(size.x - 2.0 * f32::from(CARD_MARGIN));
                ui.vertical_centered(|ui| {
                    ui.heading(cx.strings().text(View3dText::DropFiles));
                });
                ui.add_space(f32::from(CARD_MARGIN) / 2.0);
                start_buttons(ui, cx);
                if shown > 0 {
                    ui.add_space(f32::from(CARD_MARGIN) / 2.0);
                    ui.weak(cx.strings().text(View3dText::RecentProjects));
                    for path in &recent[..shown] {
                        recent_row(ui, cx, path);
                    }
                }
            });
    });
}

/// The two buttons of an empty view, side by side: import, which stands out, and open.
fn start_buttons(ui: &mut Ui, cx: &mut PanelContext<'_>) {
    ui.columns(2, |columns| {
        let buttons = [
            (View3dText::Import, "file.import"),
            (View3dText::OpenProject, "file.open"),
        ];
        for (ui, (text, command)) in columns.iter_mut().zip(buttons) {
            let mut button = egui::Button::new(cx.strings().text(text));
            if text == View3dText::Import {
                button = button.fill(ui.visuals().selection.bg_fill);
            }
            let size = egui::vec2(ui.available_width(), BUTTON_HEIGHT);
            if ui.add_sized(size, button).clicked() {
                cx.invoke(command_id(command));
            }
        }
    });
}

/// A recent project: its name, and its folder below in quieter text.
fn recent_row(ui: &mut Ui, cx: &mut PanelContext<'_>, path: &Path) {
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    let folder = path.parent().unwrap_or(path).display().to_string();
    let font = egui::TextStyle::Button.resolve(ui.style());
    let mut words = LayoutJob::default();
    let strong = ui.visuals().strong_text_color();
    let weak = ui.visuals().weak_text_color();
    words.append(&file, 0.0, TextFormat::simple(font.clone(), strong));
    words.append(&format!("\n{folder}"), 0.0, TextFormat::simple(font, weak));
    // Each of the two lines is cut where the card ends.
    words.wrap.max_width = ui.available_width() - 2.0 * ui.spacing().button_padding.x;
    words.wrap.max_rows = 2;
    words.wrap.break_anywhere = true;
    let words = ui.painter().layout_job(words);
    let args = [("name", file.as_ref()), ("folder", folder.as_str())];
    let name_of_row = cx.strings().format(Text::MenuRecentEntry, &args);
    let justified = egui::Layout::top_down(egui::Align::Min).with_cross_justify(true);
    let response = ui
        .with_layout(justified, |ui| {
            ui.add(
                egui::Button::new(words)
                    .frame_when_inactive(false)
                    .truncate(),
            )
        })
        .inner
        .accessible_name(&name_of_row)
        .on_hover_text(path.display().to_string());
    if response.clicked() {
        let settings = ParamValues::from([(name("path"), Value::Path(path.to_path_buf()))]);
        cx.run_command(command_id("file.open"), settings, None);
    }
}
