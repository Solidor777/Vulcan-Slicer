# Resin printers that read G-code in a ZIP

## Summary

- Gained: 25 printer definitions under the endings `.zip`, `.cws`, `.jxs`, `.zcode`; 26 with Zortrax `.zcodex`. Nova3D 10, Phrozen 7, Wanhao 4, IBEE 2, Kelant 1, GKone 1.
- Two `.nanodlp` printers are also ZIPs of pictures, but the file holds no G-code.
- Two writers reach 22 of the 26: Chitubox Zip (11, simplest) and CWS (11). ZCode, JXS, Klipper, ZCodex are one printer each.
- Shared with Vulcan: ZIP writing, grey PNG, the `Form` trait, the rows-of-one-height reader. New: a G-code writer and parser, packed RGB PNG, a flip in y.
- Lighting a height twice without moving is writable in CWS, Chitubox Zip, ZCode, JXS and Klipper. Not as per-layer times in ZCodex or NanoDLP.
- Uncertain: nothing was run or printed. ZCode needs a private RSA key that UVtools carries. UVtools' JXS writer looks broken, and its parser cannot read its own CWS times.

## Scope

Which UVtools archive forms carry pictures and G-code, how to write and read them, which printers use them, and what Vulcan can share. Source: UVtools at commit 7793720ba646e36269a8b441dc0f35333fac9e69, read only. The `.sl1` family is left out.

Marks: **[R]** read in the named source, **[I]** inferred from reading. Nothing here was run. UVtools citations are `File#symbol` under `UVtools.Core/`.

## 1. Which files are such archives

| Form (UVtools file) | Ending | G-code | Pictures |
|---|---|---|---|
| CWSFile | `cws`, `rgb.cws`, `xml.cws` | `{Software}.gcode` | PNG, 8-bit grey, packed RGB, or RGBA |
| ChituboxZipFile | `zip` | `run.gcode` | PNG 8-bit grey |
| ZCodeFile | `zcode` | `lcd.gcode`, encrypted | PNG 8-bit grey |
| ZCodexFile | `zcodex` | `ResinGCodeData` | PNG 8-bit grey |
| JXSFile | `jxs` | none as text; G-code lines inside `control.json` | PNG packed RGB |
| KlipperFile | `zip`, `rgb.zip` | `{name}.gcode` | PNG grey or RGB |
| NanoDLPFile | `nanodlp`, `rgb.nanodlp` | **none** | PNG RGB |
| GenericZIPFile | `zip` | **none** | PNG |
| UVJFile (`uvj`), VDAFile (`zip`), VDTFile (`vdt`), AnycubicZipFile (`pwsz` and kin) | | **none** | PNG or own code |

[R: each file's encode method; "none" means no GCodeBuilder use was found]. OSLAFile uses the G-code builder but is not a ZIP; OSFFile, FlashForgeSVGXFile, LGSFile, CXDLPFile are not ZIPs [I: from a search for `ZipFile`]. None of these ZIPs is encrypted as an archive; only ZCode encrypts, and only its G-code [R].

**Which `.zip`.** `FileFormat#AvailableFormats` lists ChituboxZip before Klipper and GenericZIP, so converting to the bare ending `zip` gives Chitubox Zip [I]; PrusaSlicer definitions with `FILEFORMAT_ZIP` therefore mean that form [I]. On opening, `ChituboxZipFile#CanProcess` wants a `.gcode` and no `.klipper` entry; `KlipperFile#CanProcess` wants both; GenericZIP wants `manifest.uvtools` [R].

## 2. Bytes, checksums, versions

- No form has binary fields of its own: archives hold text (G-code, `key=value`, XML, JSON) and PNG. There is no byte order to choose beyond what ZIP (little-endian) and PNG (big-endian) define, and no checksum beyond ZIP's CRC-32 and PNG's chunk CRC-32 and zlib Adler-32 [R: no hash or checksum code in the writers read]. Vulcan's `zip` and `png` crates produce these.
- Line ends: the G-code builder appends platform new lines (CRLF from UVtools on Windows) [I].
- Versions: none of CWS, Chitubox Zip, ZCode, JXS, Klipper has a version the reader branches on. CWS `manifest.xml` has `FileVersion="1"`, `UVtools.slicing` `FileVersion="2"`; ZCodex states `ZCodexVersion "2.0.0.0"`; NanoDLP `FormatVersion` 2 (1 and 2 read) [R].
- All layers are one picture per **layer entry**; a height lit twice is two entries with two pictures [R: `FileFormat#EncodeLayersInZip`].

## 3. Coding of the pictures

Names: prefix + index + `.png`, index zero-padded to the form's width; `IndexStartNumber` says whether the first is 0 or 1 [R: `FileFormat#EncodeLayersInZip`]. Row and column order is the screen's own, no rotation by these writers [R]; mirroring is baked into the pixels by the slicer [I].

| Kind | PNG | One PNG pixel holds |
|---|---|---|
| Png8 | 8-bit grey, 1 channel | 1 screen pixel |
| Png24 | 8-bit RGB | 1 screen pixel, R=G=B |
| Png32 | 8-bit RGBA | 1 screen pixel, grey in RGB (alpha value not checked) |
| Png24BgrAA | 8-bit RGB, width = screen width / 3 | 3 screen pixels: B first |
| Png24RgbAA | 8-bit RGB, width = screen width / 3 | 3 screen pixels: R first |

[R: `FileFormat#FetchImageFormat` and the encode path, `Layers/Layer.cs`]. A reader takes 3 channels with `width*3 == ResolutionX` as packed [R]. Screen width must divide by 3: 1566, 1470, 3840, 4920 do.

**Worked example** [I: from OpenCV's B,G,R memory order, which `Mat.Reshape(3)` keeps]. Screen row of 6 pixels, greys `10 20 30 40 50 60` from x=0.

| Kind | PNG pixel 0 (R,G,B) | PNG pixel 1 (R,G,B) | Unfiltered scanline bytes (filter 0 first) |
|---|---|---|---|
| Png24BgrAA | 30,20,10 | 60,50,40 | `00 1E 14 0A 3C 32 28` |
| Png24RgbAA | 10,20,30 | 40,50,60 | `00 0A 14 1E 28 32 3C` |
| Png8 (6 wide) | | | `00 0A 14 1E 28 32 3C` |

So BgrAA: R = pixel 3x+2, G = 3x+1, B = 3x. Confirm this with one real Nova3D RGB file before shipping. Levels of grey: 256 in every kind [I].

## 4. The archives

### 4.1 CWS (`CWSFile`)

Variants: `cws` (NovaMaker, Png8), `rgb.cws` (Png24BgrAA), `xml.cws` (Creation Workshop X, Wanhao D7, Png32) [R: `CWSFile` extensions, `#EncodeInternally`].

Entries, NovaMaker [R]:

- `slice.conf`
- pictures `{Software}{index}.png`, zero-based, padded to the number of digits of the layer count (`UVtools0000.png` for 4 digits)
- `{Software}.gcode`

`slice.conf`: first `# {website} {software} {version} {arch} {date}`, then `# conf version 1.0`, an empty line, then lines of the name padded right to 24 characters, `= `, value [R: `CWSFile#EncodeInternally`]:

| Key | Unit | UVtools default |
|---|---|---|
| xppm, yppm | pixels per mm | 19.324 |
| xres, yres | pixels | screen |
| thickness | mm | layer height |
| layers_num, head_layers_num | count | total, 3 |
| layers_expo_ms, head_layers_expo_ms | ms | 5500, 35000 |
| wait_before_expo_ms | ms | 2000 |
| lift_distance | mm | 4 |
| lift_up_speed, lift_down_speed | mm/min | 120, 120 |
| lift_when_finished | mm | 80 |

The G-code begins with settings as comments: `;(**** Build and Slicing Parameters ****)`, then `;(Name = value)` per property, except `;Number of Slices = N` without parentheses [R: `CWSFile#RebuildGCode`]. Names: Pix per mm X, Pix per mm Y, X Resolution, Y Resolution, Layer Thickness (mm), Layer Time (ms), Render Outlines, Outline Width Inset, Outline Width Outset, Bottom Layers Time (ms), Number of Bottom Layers, Blanking Layer Time (1000 ms), Build Direction, Lift Distance, Slide/Tilt Value, Use Mainlift GCode Tab, Settle Time (1600), Anti Aliasing, Anti Aliasing Value (2), Z Lift Feed Rate (120 mm/min), Z Bottom Lift Feed Rate, Z Lift Retract Rate, Flip X, Flip Y, Number of Slices, Platform X/Y/Z Size, Max X/Y/Z Feedrate (200), Machine Type (`UV_LCD`), Bottom Layer Light PWM, Layer Light PWM [R; exact punctuation of a few names is from my reading notes: copy them from `CWSFile` `Output`].

Creation Workshop X (`xml.cws`) [R: `CWSFile#CWSManifest`, `#CWSSliceBuildConfig`]: no `slice.conf`; instead

- `manifest.xml`: root `manifest FileVersion="1"` with `Models` (`model` with `name`, `tag`), `Slices` (`Slice` with `name` = picture name, one per layer), `SliceProfile name="UVtools.slicing"`, `GCode name="UVtools.gcode"`.
- `UVtools.slicing`: XML `SliceBuildConfig FileVersion="2"`: DotsPermmX, DotsPermmY (21.164), XResolution, YResolution, BlankTime, TopTime, PlatformTemp 75, ExportSVG, Export, ExportPNG, CalcSliceSize, XOffset, YOffset, Direction Bottom_Up, LiftDistance 6, SlideTiltValue, SettleTime 1600, AntiAliasing True, UseMainLiftGCode, AntiAliasingValue 4, LiftFeedRate 40, BottomLiftFeedRate 25, LiftRetractRate 80, ExportOption ZIP, RenderOutlines, OutlineWidth_Inset 2, OutlineWidth_Outset, FlipX, FlipY, Notes, GCodeHeader/Footer/Lift/Layer (template texts), InkConfig list, SelectedInk, MinTestExposure 5000, TestExposureStep 100, ExportPreview None, UseMask False, MaskFilename False. Take element order from the class.
- pictures and `UVtools.gcode`.

Layer count on reading: `Number of Slices` (NovaMaker) or the manifest's `Slices` [R]. Pictures are found by `([0-9]{1,digits})[.]png$` [R: `CWSFile#DecodeInternally`]. No previews.

### 4.2 Chitubox Zip (`ChituboxZipFile`, `zip`)

Entries [R: `#EncodeInternally`]: `run.gcode` (first), `preview.png` 954x850, `preview_cropping.png` 168x150, pictures `1.png`, `2.png`, ... (no padding, from 1). Without `run.gcode` it is read as a pictures-only "PHZ zip" [R].

The settings are the head of `run.gcode`, lines `;name:value`, in this order [R: `ChituboxZipFile#Header`]:

| Name | Unit / value |
|---|---|
| fileName | text |
| machineType | `Default` |
| estimatedPrintTime | s |
| volume, resin (`Normal`), weight, price | ml, text, g, number |
| layerHeight | mm |
| resolutionX, resolutionY | pixels |
| machineX, machineY, machineZ | mm |
| projectType | `Normal` or `LCD_mirror` |
| normalExposureTime | s |
| bottomLayExposureTime, bottomLayerExposureTime | s, both written |
| normalDropSpeed, normalLayerLiftSpeed | mm/min (150, 60) |
| normalLayerLiftHeight, zSlowUpDistance | mm (5) |
| bottomLayCount, bottomLayerCount | count (4), both |
| mirror | 0/1 |
| totalLayer | count; the reader takes the layer count from it |
| bottomLayerLiftHeight, bottomLayerLiftSpeed | mm, mm/min |
| bottomLightOffTime, lightOffTime | s |
| bottomPWMLight, PWMLight | 0-255 |
| antiAliasLevel | 1 |

### 4.3 ZCode (`ZCodeFile`, `zcode`, UnizMaker IBEE)

Entries [R: `#EncodeInternally`]: `preview.png` 640x480, `1.png`..., `task.xml`, `lcd.gcode`.

`task.xml`, root `Print` [R: `#ZCodePrint` and kin]:

- `Device`, attributes: `z` (220, mm), `height` (Y pixels 2400), `width` (X pixels 3840), `type` `IBEE`, `pixel_size` (50, µm). Screen mm = pixels x pixel_size / 1000.
- `Profile name="UVtools"` with child `Slice`, attributes: bottom_layers, exposure_bottom (ms), exposure (ms), height_bottom, speed_bottom, height, speed (lifts), cooldown_bottom (ms), cooldown (ms), thickness, anti_aliasing_level, anti_aliasing_grey_level, led_power (0-300).
- `Job`, elements: name, previewImage, layers, time (s), volumn (spelled so), thickness, price, weight.

**Encryption** [R: `ZCodeFile#EncryptGCode`, `#DecodeInternally`]. Each non-empty line not starting with `;`, trimmed, at most 61 UTF-8 bytes (longer is an error), becomes a 64-byte block `00 01`, `FF` x (61-n), `00`, line. Raw RSA (BouncyCastle `RsaEngine`, 512-bit modulus [I: from the block size]) with the **private** key; the result is Base64 (88 characters ending `==`), one per output line. For `M106 S300;` (10 bytes): `00 01`, 51 x `FF`, `00`, 10 bytes. A reader decrypts with the public key, skips lines not ending `==`, drops the 2 leading bytes, the `FF`s and the `00`. The key material is in `ZCodeFile` (constants `Secret1`, `Secret2`, combined with the software name by XOR); it is deliberately not copied here.

### 4.4 ZCodex (`ZCodexFile`, `zcodex`, Zortrax Inkspire)

Entries [R: `#EncodeInternally`]: `ResinMetadata`, `UserSettingsData`, `ZCodeMetadata` (all JSON), `Preview.png` 320x180, `ResinSlicesData/Slice00000.png`... (zero-based, 5 digits), `ResinGCodeData`.

- ResinMetadata: Guid `07452AC2-7494-4576-BA60-BFEA8815F917`, Material, MaterialId, LayerThickness, PrintTime, LayerTime (ms), BottomLayersTime (ms), AdditionalSupportLayerTime, BottomLayersNumber, BlankingLayerTime (ms), TotalMaterialVolumeUsed, TotalMaterialWeightUsed, TotalLayersCount, DisableSettingsChanges, Layers: [{Layer, UsedMaterialVolume}].
- UserSettingsData: MaxLayer (last index), PrintTime (`Xh Ym`), MaterialVolume, IsAdvanced, Printer (`Zortrax Inkspire`), MaterialType, MaterialId, LayerThickness (`0.05 mm`), RaftEnabled, RaftHeight, RaftOffset, ModelLiftEnabled, ModelLiftHeight, CrossSupportEnabled, LayerExposureTime (ms), ExposureOffTime (5), BottomLayerExposureTime (ms), BottomLayersCount, SupportAdditionalExposureEnabled, SupportAdditionalExposureTime, ZLiftDistance 5, ZLiftRetractRate 100, ZLiftFeedRate 100, AntiAliasing 0, XCorrection, YCorrection, HollowEnabled, HollowThickness, InfillDensity.
- ZCodeMetadata: ZCodexVersion `2.0.0.0`, SoftwareVersion `2.12.2.0`, MinFirmwareVersion `20013`, PrinterModelEnumId 40, PrinterName `Inkspire`, Materials [{ExtruderType `MAIN`, Id 0, Name "", Usage 0, Temperature 0}], HeatbedTemperature, ChamberTemperature, CommandCount, PrintTime, NozzleDiameter, PrintBoundingBox, Pauses, MaterialUsages.

### 4.5 JXS (`JXSFile`, `jxs`, Uniformation GKone)

Fixed screen 4920x2880 (anything else throws), 221.40x129.60 mm, Z 245, pictures Png24RgbAA (1640 wide). Entries: `00000.png`... (zero-based, 5 digits), `config.ini`, `control.json` [R].

`config.ini`, `key=value` [R: `JXSFile#JXSConfig`]: Action=print, FirstLayerTime (ms), LayerTime (ms), NumFade, NumLayers, UsedMaterial, layerHeight, nJobName, NumBottomLayers, LiftDistance1, LiftFeedrate1, LiftDistance2, LiftFeedrate2, BottomLiftFeedrate, RetractFeedrate, ZMoveTimeCompensation (1500, ms), ZMoveTimeCompensationBottom (8000), OnLightCode `M106 S255`, OffLightCode `M106 S0`, GcodeHeader `G21|G91|M17|M106 S0`, GcodeFooter `G0 Z100 F150` (replaced by the last G0/G1 line), ApplicationName.

`control.json` [R: `#JXSControl`, `#RebuildFileProperties`]: total_time, total_slices, used_material, action_list: an array of [key, value] pairs. Keys: `gcode` (the line without comment), `slice` (`{PWD}/00000.png` or `<BLANK>`), `delay` (integer ms, only when above 0), `layerno` (from 1, before the slice). The reader rebuilds G-code from action_list.

**Warning** [R]: `JXSFile#EncodeInternally` and `#PartialSaveInternally` serialize `ConfigFile`, not `ControlFile`, into `control.json`. A UVtools-written `.jxs` then has no action_list [I]. Write from `JXSControl`, and get a sample from the maker's slicer.

### 4.6 Klipper (`KlipperFile`)

`zip` is Png8; `rgb.zip` is Png24 (grey repeated, full width; note the packed test in section 3 would misread a width of a third) [R]. Entries: `.klipper` (empty marker), `{name}.gcode`, `preview.png`, `preview_cropping.png` (sizes 32x32 and 400x300), `1.png`... [R: `#EncodeInternally`].

Settings are comment lines `;Name:value` [R: `KlipperFile#Header`]: FileName, MachineName, PrintTime, Volume, MaterialName, MaterialGrams, MaterialMl, Price, LayerHeight, ResolutionX, ResolutionY, MachineX, DisplayHeight, MachineZ, Mirror (0 none, 1 H, 2 V, 3 both), LayerCount, BottomLayerCount, TransitionLayerCount, then for bottom and normal layers: WaitTimeBeforeCure, ExposureTime, WaitTimeAfterCure, lift height, speed, acceleration (two stages), retract speed and acceleration, retract height2, speed2, acceleration2, WaitTimeAfterLift; BottomLightPWM, LightPWM, AntiAliasing, BoundingRectanglePx, BoundingRectangleMm.

### 4.7 NanoDLP (`NanoDLPFile`): pictures and JSON, no G-code

`nanodlp` is Png24RgbAA, `rgb.nanodlp` Png24 [R]. Entries in order: meta.json, slicer.json, plate.json, profile.json, info.json, plate.stl (kept if present), 3d.png.meta, 3d.png 607x487, `1.png`...; optional override.json [R: `#EncodeInternally`].

- meta.json: FormatVersion 2, Distro `generic`, Program, Version, OS, Arch, Profile (bool).
- slicer.json: Type `stl`, URL, PWidth, PHeight, ScaleFactor, StartLayer, SupportDepth (µm), SupportLayerNumber, Thickness (µm), XOffset (PWidth/2), YOffset, ZOffset, XPixelSize, YPixelSize (mm, 4 places), ImageMirror 0/1, DisplayController (1 for packed), Boundary{XMin..ZMax}, MC, File `/plate.stl`, FillColor `#ffffff`, BlankColor `#000000`, IgnoreMask 1, ElephantMidExposure 1, Hatching values 20/20/20/10/10, ExportType 1, LayerCount and others.
- plate.json: PlateID, ProfileID, Profile, CreatedDate, Path, Updated (unix), PrintTime, PrintEst, CureTimes[], DynamicThickness[], LayersCount (required), XMin..ZMax, TotalSolidArea (set to ml), MC.
- profile.json: Depth (µm), SupportDepth, TransitionalLayer, ZStepWait 5000, SupportTopWait, SupportWaitHeight (bottom lift mm), TopWait, WaitHeight (5), CureTime (s), SupportCureTime (s), SupportLayerNumber (bottom count), Support/WaitBeforePrint, Support/WaitAfterPrint, CustomValues {CdThreshold 2000, DwFlowEndSlope 10, FssEnable* 0, PdPeel* 0, ResinPreheatTemperature 25, RlThreshold -5, UvPwmValue "1.0" (pwm/255)}, ShieldBeforeLayer / ShieldAfterLayer command templates (UVLED_ON, DWELL, UVLED_OFF, MOVE_PLATE), AntiAlias and other template texts.
- info.json: per layer {TotalSolidArea, LargestArea, SmallestArea, MinX, MinY, MaxX, MaxY (pixels), AreaCount}.

One exposure and one height step for all layers of a kind [I]. Treat as its own study if the two Athena printers are wanted.

## 5. The G-code

### 5.1 The builder (`GCode/GCodeBuilder`) [R]

| Command | Meaning |
|---|---|
| `G21` | millimetres |
| `G90` / `G91` | absolute / relative |
| `M17` / `M18` | motors on / off |
| `G28 Z0` | home |
| `G0`/`G1 Z{mm} F{speed}` | move |
| `G4 P{ms}` | wait |
| `G4 P0` (sync), `G4 P0{ms}` (sync wait) | off unless a form enables them |
| `M6054 "{file}"` | show picture |
| `;<Slice> Blank` | clear picture (a comment) |
| `M106 S{pwm}` / `M106 S0` | light on / off, 0-255 unless the form scales it |

Defaults: absolute, times in ms (seconds x 1000), speed in mm/min (cm/min is /10), heights to 3 decimals, comments on as `;text` after the command. Wait, exposure and light come from the layer's values; PWM is scaled by `MaxLEDPower/255`.

**Order of a file** (`#RebuildGCode`): header comment `; Generated by ...`; the form's settings comments; start block; layers; end block.

Start block (`#AppendStartGCode`): `;START_GCODE_BEGIN`, `G21`, `G90`/`G91`, `M106 S0;Turn LED OFF`, clear picture, `M17`, `G28 Z0;Home Z`, `;END_GCODE_BEGIN` (the name is odd: it ends the start block), empty line.

Each layer: `;LAYER_START:{index from 0}`, `;PositionZ:{mm}mm`; (`M73`, pause `M25`, `M600` if enabled); show picture; movement; `G4 P{wait before cure}` (written even when 0); if time and PWM are above 0: `M106 S{pwm}`, `G4 P{exposure}`, `M106 S0`, clear picture; `G4` wait after cure if above 0; `;LAYER_END`; empty line.

Movement (`#AppendLiftMoveGx` and `#RebuildGCode`):
- with a lift above 0: lift (up to two stages), wait after lift if above 0, retract (up to two stages). With sync enabled, a sync wait of move time + 0.75 s and `G4 P0` follow the lift and the retract (move time = height / (speed/60), summed over stages).
- else, if the height changed: one move (lift speed going up, retract speed going down).
- else **no move at all**.
- absolute: lift target = previous layer's target height h + lift (h is this layer's Z), second stage on top; retract to Z. Relative: lift = Z - lastZ + lift, then negative retracts.

End block (`#AppendEndGCode`): `;START_GCODE_END`, `M106 S0`, clear picture, if below the top: lift by max(4, last lift), then move to machine Z at the maximum speed; `M18`, `;END_GCODE_END`, `;<Completed>`.

### 5.2 Settings per form [R: each file's constructor]

| | CWS | Chitubox Zip | ZCode | JXS | Klipper |
|---|---|---|---|---|---|
| Positions | relative | absolute | absolute | relative | absolute |
| Speed | mm/min | mm/min | **cm/min** | mm/min | mm/min |
| Layer move | G1 | G0 (end G1) | G0 (end G1) | G0 | G1 |
| Picture command | `;<Slice> {0}` from 0 | `M6054 "1.png"` from 1 | `M6054 "1.png"` from 1 | `M6054 "0.png"` from 0 | `M1451 F"1.png"` from 1 |
| Wait | `;<Delay> {ms}` | `G4 P` | `G4 P` | `G4 P` | `G4 P` |
| Sync waits | on (`;<Delay> 0{ms}`, Png32: `;<Takes>`; `G4 P0`) | off | off | on (`G4 P0{ms}`) | off |
| Light | `M106 S0-255` | same | `M106 S0-300` | `M106 S0-255` | `M1400 S{pwm} P{ms}` |
| Comments | yes | yes | **no** | yes | yes |
| Clear picture | start, layers, end | start, layers, end | off | default | `M1450`, end only |

### 5.3 Two layers in each form

All examples [I: assembled from the builder and form settings, not produced by running]. Layer height 0.05 mm, lift 5 mm at 60 mm/min, return 150, wait before cure 2 s, layer 0 exposed 35 s, layer 1 3 s, full power.

**CWS** (relative; `xml.cws` writes `;<Takes>` for the sync waits):

```
;LAYER_START:0
;PositionZ:0.05mm
;<Slice> 0
G1 Z5.05 F60;Z Lift (1)
;<Delay> 05750
G4 P0;Sync movements
G1 Z-5 F150;Retract (1)
;<Delay> 02750
G4 P0;Sync movements
;<Delay> 2000
M106 S255;Turn LED ON
;<Delay> 35000
M106 S0;Turn LED OFF
;<Slice> Blank
;LAYER_END

;LAYER_START:1
;PositionZ:0.1mm
;<Slice> 1
G1 Z5.05 F60;Z Lift (1)
;<Delay> 05750
G4 P0;Sync movements
G1 Z-5 F150;Retract (1)
;<Delay> 02750
G4 P0;Sync movements
;<Delay> 2000
M106 S255;Turn LED ON
;<Delay> 3000
M106 S0;Turn LED OFF
;<Slice> Blank
;LAYER_END
```

Comment texts after `;<Delay>` lines are omitted here.

**Chitubox Zip:**

```
;LAYER_START:0
;PositionZ:0.05mm
M6054 "1.png";Show image
G0 Z5.05 F60;Z Lift (1)
G0 Z0.05 F150;Retract (1)
G4 P2000;Wait before cure
M106 S255;Turn LED ON
G4 P35000;Cure time/delay
M106 S0;Turn LED OFF
;<Slice> Blank
;LAYER_END

;LAYER_START:1
;PositionZ:0.1mm
M6054 "2.png";Show image
G0 Z5.1 F60;Z Lift (1)
G0 Z0.1 F150;Retract (1)
G4 P2000;Wait before cure
M106 S255;Turn LED ON
G4 P3000;Cure time/delay
M106 S0;Turn LED OFF
;<Slice> Blank
;LAYER_END
```

**ZCode**, before encryption (cm/min: 60 mm/min = `F6`):

```
M6054 "1.png";
G0 Z5.05 F6;
G0 Z0.05 F15;
G4 P2000;
M106 S300;
G4 P35000;
M106 S0;
M6054 "2.png";
G0 Z5.1 F6;
G0 Z0.1 F15;
G4 P2000;
M106 S300;
G4 P3000;
M106 S0;
```

**ZCodex** is hand-built, with no header, no times and no waits in ms [R: `ZCodexFile#RebuildGCode`]. Per layer: `<Slice> n`; if the height changes `G1 Z{lift}` and `G1 Z-{lift - Z + lastZ}` (one `G1 Z{dz}` when the lift is 0); then the delay words and light. End: `G1 Z40.0 F{lift speed}`, `M18`. PWM always 255. The reader's `F` pattern takes integers only.

```
<Slice> 0
G1 Z5.05 F100
G1 Z-5 F100
<Delay_blank>
M106 S255
<Delay_model>
M106 S0
<Slice> 1
G1 Z5.05 F100
G1 Z-5 F100
<Delay_blank>
M106 S255
<Delay_model>
M106 S0
G1 Z40.0 F100
M18
```

**JXS**, the builder's lines, then their form in `action_list`:

```
M6054 "0.png";Show image
G0 Z5.05 F60
G4 P05750
G0 Z-5 F150
G4 P02750
G4 P2000
M106 S255
G4 P35000
M106 S0
M6054 "1.png";Show image
G0 Z5.05 F60
G4 P05750
G0 Z-5 F150
G4 P02750
G4 P2000
M106 S255
G4 P3000
M106 S0
```
```json
[["layerno",1],["slice","{PWD}/00000.png"],["gcode","G0 Z5.05 F60"],["delay",5750],
 ["gcode","G0 Z-5 F150"],["delay",2750],["delay",2000],["gcode","M106 S255"],
 ["delay",35000],["gcode","M106 S0"],["slice","<BLANK>"],
 ["layerno",2],["slice","{PWD}/00001.png"],["gcode","G0 Z5.05 F60"],["delay",5750],
 ["gcode","G0 Z-5 F150"],["delay",2750],["delay",2000],["gcode","M106 S255"],
 ["delay",3000],["gcode","M106 S0"],["slice","<BLANK>"]]
```

The JSON's number-or-string value types are to be checked against `JXSControl` and a sample.

**Klipper** (`KlipperFile#RebuildGCode`, `GCodeBuilder#SetKlipperStandard`). The usual start and end blocks are replaced. Start: `MSLA_DISPLAY_VALIDATE RESOLUTION=x,y PIXEL=pw,ph`, `SET_PRINT_STATS_INFO TOTAL_LAYER=n LAYER=1 MATERIAL_TOTAL=ml [MATERIAL_NAME="..."]`, `PRINT_START LAYERS= HEIGHT= BOUNDS=x,y,w,h VOLUME= MATERIALML=`. End: `PRINT_END`, then summary comments. `M17` is off, home is `G28 Z`, `M73 P R` progress is on.

```
;LAYER_START:0
;PositionZ:0.05mm
SET_PRINT_STATS_INFO CURRENT_LAYER=1
BEFORE_LAYER_CHANGE LAYER=1 HEIGHT=0.05 PIXELS=.. BOUNDS=.. AREA=.. VOLUME=.. MATERIALML=..
M73 P0 R..
M1451 F"1.png";Show image
G1 Z5.05 F60;Z Lift (1)
G1 Z0.05 F150;Retract (1)
G4 P2000;Wait before cure
M1400 S255 P35000;Exposure for 35s
SET_PRINT_STATS_INFO CONSUME_MATERIAL=..
AFTER_LAYER_CHANGE
;LAYER_END

;LAYER_START:1
;PositionZ:0.1mm
SET_PRINT_STATS_INFO CURRENT_LAYER=2
BEFORE_LAYER_CHANGE LAYER=2 HEIGHT=0.1 PIXELS=.. BOUNDS=.. AREA=.. VOLUME=.. MATERIALML=..
M73 P50 R..
M1451 F"2.png";Show image
G1 Z5.1 F60;Z Lift (1)
G1 Z0.1 F150;Retract (1)
G4 P2000;Wait before cure
M1400 S255 P3000;Exposure for 3s
SET_PRINT_STATS_INFO CONSUME_MATERIAL=..
AFTER_LAYER_CHANGE
;LAYER_END
```

The exact interleaving of the Klipper macros with `M73` and the layer comments is [I]. `M204` is enabled and would appear when an acceleration is set. These macros must exist in the printer's Klipper setup [I].

### 5.4 Reading values back (`GCodeBuilder#ParseLayersFromGCode`, `GCodeLayer#AssignMovements`, `#SetLayer`) [R]

- A layer starts at a comment matching `^;\W*(layer\W*|LAYER_START:\s*)([0-9]+)` (any case) or at the show-picture command (first digit run; minus 1 for 1-based). Lines before the first layer are skipped. `G90`/`G91` switch the mode.
- Values are searched only before the first `;`.
- `G0`/`G1` with `Z` and `F`>0: the last target is the layer's height; the first rise is lift 1, further rises lift 2; falls after a lift are retracts. A single move gives only the height. No move: height, and speeds, stay the previous/global ones. A height below the previous layer is an error unless that layer was empty.
- `G4 P`, decided in this order: height known and no retract yet = wait after lift; else no `M106` yet = wait before cure; else light on = exposure (summed); else after light off = wait before cure if none yet, otherwise wait after cure.
- So on a layer with no move, the first wait is read as wait before cure (correct); on a layer with a single height-change move, it is misread as wait after lift [I].
- `M106 S` = light on with that power, rescaled to 0-255; `S0` after it = off.
- With sync waits on but not found, the computed sync time is taken off the wait before cure.

**CWS trap** [I, strong]: CWS writes waits and exposure as `;<Delay> N`. The parser finds the command but looks for `P` before the first `;`, and there is nothing there; `CWSFile` calls the parser with no preprocessing. So UVtools appears unable to read wait or exposure times back from its own CWS. Vulcan's reader must read the number after `;<Delay>` itself. Likewise `;<Slice> n` is probably not parsed as a picture command; layers are found by `;LAYER_START:`.

For a Vulcan reader: take height from `;PositionZ:` or the moves, lifts from the moves, times from the waits between `M106 S<pwm>` and `M106 S0`, power from `S`. Global values come from the form's settings (sections 4). ZCode: decrypt first; no comments, so count `M6054`. ZCodex: no times in G-code; take them from the JSON; height is the running sum of the `G1` values. Klipper: exposure and power are on the `M1400` line. JXS: action_list.

## 6. Lighting one height twice without moving

Writable when a layer may have lift 0, the same height, and its own time and picture. The second entry then is: picture, wait before cure, light, no move.

| Form | Possible | How UVtools writes it |
|---|---|---|
| CWS | yes | second `;<Slice> n`, `;<Delay> 2000`, `M106`, no move, no sync wait |
| Chitubox Zip | yes | second `M6054 "n.png"`, `G4 P2000`, `M106` |
| ZCode | yes | same, encrypted |
| JXS | yes in the model | second slice entry and delays (but see the writer bug) |
| Klipper | yes in the file | second `M1451` and `M1400`; what the printer's macros do between is unknown |
| ZCodex | no per-layer time | has two pictures per layer itself: `<Delay_support_part>` picture, then `<Delay_support_full>` / `<Delay_model>`, with global times [R: `ZCodexFile`] |
| NanoDLP | no | no G-code |

- `OperationDoubleExposure` needs per-layer height, lift and exposure time. For formats with G-code its second layer defaults to lift 0 and wait 2 s; for others lift 0.1 mm and wait 0 [R].
- `PrintParameterPerLayerModifiers` of CWS, ChituboxZip, ZCode, JXS, Klipper include height, lift and exposure time; ZCodex has only PositionZ, LiftHeight, LiftSpeed, RetractSpeed, LightPWM; NanoDLP and GenericZIP have none [R], so UVtools refuses it there [I].
- Layers of equal height are ordinary entries: own picture name (index counts entries, not heights), `totalLayer` counts entries, the parser keeps the previous height when nothing moves [R]. UVtools' general line on this also shows in `CanUseSameLayerPositionZ`, which only `AnycubicFile` turns off [R].
- That a real printer does not move or twitch here is not proven by any file read.

## 7. Printers

From `D:/Dev/UVtools/PrusaSlicer/printer/*.ini` [R]. Mirror is `display_mirror_x`/`_y`. All say landscape orientation. Grey levels 256 for all [I: 8-bit PNG; the files have no field]. Maker is from the file name.

| Name | Maker | Ending | Pixels | Screen mm | Height | Mirror | Special |
|---|---|---|---|---|---|---|---|
| Nova3D Bene4 Mono | Nova3D | rgb.cws | 1566x2549 | 79.865x129.998 | 150 | y | BgrAA |
| Nova3D Bene4 | Nova3D | cws | 1352x2512 | 70x130 | 150 | y | |
| Nova3D Bene5 | Nova3D | rgb.cws | 1566x2549 | 79.865x129.998 | 150 | y | BgrAA |
| Nova3D Bene6 | Nova3D | cws | 4098x2560 | 143.43x89.6 | 180 | y | |
| Nova3D Elfin | Nova3D | cws | 1410x2531 | 73x131 | 150 | y | |
| Nova3D Elfin2 Mono SE | Nova3D | rgb.cws | 1470x2549 | 75x130 | 150 | y | BgrAA |
| Nova3D Elfin2 | Nova3D | cws | 1352x2512 | 70x130 | 150 | y | |
| Nova3D Elfin3 Mini | Nova3D | cws | 1079x1904 | 68x120 | 150 | y | |
| Nova3D Whale | Nova3D | rgb.cws | 3840x2400 | 192x120 | 250 | y | BgrAA |
| Nova3D Whale2 | Nova3D | rgb.cws | 3840x2400 | 192x120 | 250 | y | BgrAA |
| Wanhao D7 | Wanhao | xml.cws | 2560x1440 | 120.96x68.5 | 180 | x | Png32 |
| Kelant S400 | Kelant | zip | 2560x1600 | 192x120 | 200 | x | |
| Phrozen Shuffle | Phrozen | zip | 1440x2560 | 67.68x120.32 | 200 | none | |
| Phrozen Shuffle 4K | Phrozen | zip | 2160x3840 | 68.04x120.96 | 170 | none | |
| Phrozen Shuffle Lite | Phrozen | zip | 1440x2560 | 68.04x120.96 | 170 | none | |
| Phrozen Shuffle XL | Phrozen | zip | 2560x1600 | 192x120 | 200 | none | |
| Phrozen Shuffle XL Lite | Phrozen | zip | 2560x1600 | 192x120 | 200 | x | |
| Phrozen Sonic | Phrozen | zip | 1080x1920 | 68.04x120.96 | 170 | x | |
| Phrozen Transform | Phrozen | zip | 3840x2160 | 291.84x164.16 | 400 | none | |
| Wanhao CGR Mini Mono | Wanhao | zip | 1620x2560 | 82.62x130.56 | 200 | x | |
| Wanhao CGR Mono | Wanhao | zip | 1620x2560 | 192x120 | 200 | x | screen mm looks wrong for the pixels [I] |
| Wanhao D8 | Wanhao | zip | 2560x1600 | 192x120 | 180 | x | |
| UniFormation GKone | UniFormation | jxs | 4920x2880 | 221.4x129.6 | 245 | y | RgbAA, fixed size |
| Uniz IBEE | Uniz | zcode | 3840x2400 | 192x120 | 220 | y | RSA |
| Uniz IBEE (Klipper) | Uniz | zip | 3840x2400 | 192x120 | 220 | y | `FILECLASS_KLIPPER` |
| Zortrax Inkspire | Zortrax | zcodex | 1440x2560 | 74.67x132.88 | 175 | x | |
| Concepts3D Athena 8K | Concepts3D | nanodlp | 7680x4320 | 218.88x123.12 | 245 | x | RgbAA, no G-code |
| Concepts3D Athena 12K | Concepts3D | nanodlp | 11520x5120 | 218.88x122.88 | 245 | x | RgbAA, no G-code |

Most definitions state `BottomLightPWM_255` and `LightPWM_255`, and most state lifts, speeds and waits in `START_CUSTOM_VALUES` of `printer_notes`; use them as start values (GKone states no PWM).

**The count of 25.** The design spec names the endings `.zip`, `.cws`, `.jxs`, `.zcode` (`docs/superpowers/specs/2026-12-30-exposure-of-parts-design.md:122`). ZIP 12 + CWS family 11 + JXS 1 + ZCode 1 = **25**, so the number is right for those endings [I] and leaves out Zortrax `.zcodex`, which also has G-code: **26**. NanoDLP's 2 make 28 archive printers. The 25 definitions include the IBEE twice (two firmwares), so 24 machines. `docs/PLAN.md` also says they are "said to be the only ones" that need no lift; section 6 supports that the files can say so.

Vulcan's table has none of these 28 [R: `src/vulcan-profile/src/machines.rs`, 64 rows plus the P1 Max].

## 8. What Vulcan can share

Read: `src/vulcan-resin/src/print.rs`, `print/form.rs`, `print/sl1.rs`, `print/layers.rs`, `print/narrow.rs`, `print/times.rs`.

- **ZIP**: `sl1.rs` `entry` and `ZipWriter` with deflated text and stored PNG. Reuse as is; move to a shared module.
- **PNG**: `sl1.rs` `grey_png` (runs to grey PNG, streaming) serves Png8. `code::png_of` serves previews. New: an RGB writer that takes three runs per pixel (BgrAA/RgbAA) and RGBA for the D7. `sl1.rs` `grey_runs` reads Png8; a packed reader is new.
- **Form trait** (`form.rs`): fits. `code` returns one PNG per row. `Holds`: CWS, Chitubox Zip, ZCode, JXS, Klipper can hold `Moving::Full` (Chitubox header states only one stage: narrow the header, not the G-code [I]), second stage yes (G-code), `Resting::Each`, least grey 1. ZCodex holds far less. `ways`: `One`, `Again`, `Grey`.
- **Again**: `PrintSettings::of_row` fixes a 0.1 mm lift and no rest before light (`print.rs`, `AGAIN_LIFT_MM`). These forms want lift 0 and UVtools' 2 s wait: the form must be able to state this.
- **Rows**: `Layers` already holds one entry per picture with a layer number; `reader.rs` `Heights` already gathers rows of one height back into layers. Picture index = row index.
- **Mirroring**: `raster::Screen` has `mirrored` (flip in x) only. Nova3D, GKone and IBEE say flip in y; that needs a new flag, or flip x plus a half turn [I]. Which way PrusaSlicer's landscape flags map onto Vulcan's rows should be proven with an asymmetric test layer.

**One writer with a table of differences?** Yes for the G-code: one builder with the columns of 5.2 (positions, speed unit, move word, picture command and base, wait word, sync waits, light command and range, comments, clear word). The archive (entry names, settings text, previews) is a small writer per form. ZCodex should not go into the table (no times), NanoDLP not at all. Klipper needs hooks for its macros; ZCode a last pass for encryption.

### Rank by printers gained

| Order | Form | Printers | Notes |
|---|---|---|---|
| 1 | Chitubox Zip | 11 (Phrozen 7, Wanhao 3, Kelant 1) | simplest: grey PNG, `G4`, `M106` |
| 2 | CWS: `cws` 5 + `rgb.cws` 5 | 10 Nova3D | needs packed PNG, y flip, own `;<Delay>` reader |
| 3 | CWS `xml.cws` | 1 (Wanhao D7) | second settings form, Png32 |
| 4 | Klipper zip | 1 (IBEE with Klipper) | shares the G-code builder |
| 5 | JXS | 1 (GKone) | UVtools writer doubtful |
| 6 | ZCode | 1 (IBEE) | key question |
| 7 | ZCodex | 1 (Inkspire) | no per-layer times |
| (own study) | NanoDLP | 2 (Athena) | no G-code; recent machines [I] |

Sensible to leave for last: rows 3 to 7, **5 printer definitions** (4 physical machines, IBEE being in two). The D7 and the Inkspire are old [I: from their screens and general knowledge]. Rows 1 and 2 give 21 of the 26.

## UNREACHED

- `D:/Dev/UVtools`: `AGENTS.md` and `CLAUDE.md` not opened, by instruction.
- Parts of `UVtools.Core/FileFormats` outside the forms named in section 1 were searched, not read.
- `Layers/Layer.cs`, `FileFormat.cs`: read only around encoding, decoding, per-layer settings.
- Vulcan: `print/ctb.rs`, `goo.rs`, `anycubic.rs` not read; `pwsz.rs`, `reader.rs`, `code.rs`, `narrow.rs`, `times.rs` read in part; `machines/` has no files besides `machines.rs` and its tests (not read).
- The design spec: sections 3 to 8 and 11 read; 1, 2, 9, 10 not.
- The `.ini` files: fields extracted, not each file read whole.

## Open questions

1. May Vulcan embed another vendor's private RSA key for ZCode? Licence and legal call; without it ZCode cannot be written.
2. Does "done" in `docs/PLAN.md` ("open in UVtools") suffice? UVtools cannot read CWS times back and writes a doubtful `.jxs`, so those checks would prove little.
3. Who can try a file on a Nova3D and a Phrozen? Sub-pixel order, y flip, that the firmware accepts Chitubox Zip, and that a zero lift does not move are all unproven.
4. Are the two NanoDLP printers in scope?

No instructions aimed at agents were met in the files read.

## Decisions

- Counted printers by PrusaSlicer definition, not by physical model.
- Included NanoDLP, UVJ, VDA, VDT, Generic and Anycubic ZIP only as far as needed to say they hold no G-code; NanoDLP's manifests in brief.
- Kept the ZCode key material out of this document.
- Examples use assumed values and are assembled from the code, marked [I].
- Where UVtools' writer is evidently faulty (JXS), described the intended structure.
