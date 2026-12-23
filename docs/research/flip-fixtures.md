# Print fixtures (flip-and-continue printing)

Source: "How do you 3D print a part with lots of undercuts..." by Elevator Studios, https://youtu.be/alaFcf0aiNs. Read: the automatic English transcript and the video description, fetched with yt-dlp. The pictures were not watched, so fixture shapes shown only on screen are not covered.

## What it is (read)

A fixture is a printed holder borrowed from machining. It is not a support under an overhang.

1. The part is cut in two at a flat plane.
2. The first half and a custom fixture print on the same build plate.
3. The printer pauses.
4. The person turns the first half over and drops it into the fixture, flat side up.
5. The printer builds the second half directly on that flat face. The halves fuse, with no glue and no supports.

Stated benefits: less waste, clean surfaces where supports would have touched, a fixture that can be reused, a free choice of layer direction for strength, and parts with no flat side. Stated tip: put the file name on the bottom of the fixture. Stated limit: it takes trial and error, and is sometimes more trouble than it is worth.

Their unreleased Blender add-on does four things: analyse the mesh, find the best place to cut, split the part, and build a fixture with no undercuts. No code is public, so there is nothing to copy.

## What it means for Vulcan Slicer (all inferred)

Operations:

- **Find cut plane.** Score candidate planes: least overhang area in each half once the first is turned over, a large flat joint, and a first half that can lift straight out of the fixture.
- **Split.** A plane cut that gives two closed solids. Shared with the ordinary cut tool.
- **Make fixture.** Take the space the turned-over first half sweeps as it is lowered, grow it by a clearance, and subtract it from a block. The sweep is what removes undercuts. Use a height-field from above, then the boolean-with-tolerance operation.
- **Print job.** Two stages in one G-code file: stage one prints the half and the fixture; then a park, a pause and a message; stage two starts at the height of the joint and prints the second half.

Points to settle by test:

- The joint face must sit at a known height. The fixture must hold the half so its joint face is level and no fixture part stands above it, because the nozzle would hit it.
- The first layer on the joint face needs its own settings (temperature, flow, gap).
- Bed adhesion of the fixture must survive someone pressing a part into it.
- The nozzle and gantry must clear everything already on the plate when stage two starts. The clearance check for non-planar printing answers the same question.
- X, Y and turn accuracy: the fixture needs a key or asymmetric outline so the half fits one way only.

This is FDM only: a resin part hangs from the plate in a vat and cannot be set in a holder part way. The user listed it as FDM only as well.

Verification without an FDM printer: geometry checks (the half fits, lifts out, joint face level) and G-code simulation. A real print is needed before it is called finished.
