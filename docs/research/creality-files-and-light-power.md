# Creality resin files (.cxdlp, .cxdlpv4) and light power as a resin setting

## Summary

- Gained: 13 Creality printers that Vulcan lacks: 10 write .cxdlp (version 3), 3 write .cxdlpv4 (Halot Mage, Mage Pro, X1).
- .cxdlpv4 shares much: Vulcan's print/ctb/code.rs already has its layer code, preview code, and scrambling (translated from UVtools).
- .cxdlp shares little: big-endian, its own 6-byte vertical-line code, raw RGB565 previews. New writer and reader.
- HALOT-X1 needs one more small code (pairs of 3-bit greys).
- No version has mandatory encryption. Only .cxdlpv4 has an optional scrambling of layer data; write key 0, refuse others.
- .cxdlp cannot light one height twice (no layer Z): Darker grey. .cxdlpv4 can in UVtools' model; not tried on a printer.
- Light power: .goo, .ctb, .cxdlp, .cxdlpv4 hold it (0 to 255); Anycubic and .sl1 files hold none. Vulcan writes 255.
- Uncertain: which printer model string and codec firmware accepts; nothing here was tried against a real file or printer.

## Question and how to read this

The question: what an engineer needs to read and write Creality resin files, which printers that gains, and where light power lives in the files Vulcan writes.

"[R file, symbol]" means read in that source. "[I]" means inferred or unverified. UVtools files are under UVtools.Core/FileFormats unless another folder is named (commit 7793720ba646e36269a8b441dc0f35333fac9e69). Short names: CXDLP = CrealityCXDLPFile.cs, V1 = CrealityCXDLPv1File.cs, V4 = CrealityCXDLPv4File.cs.

Types: u8, u16, u32 unsigned; f32 IEEE float; BE big-endian; LE little-endian. UVtools' default serializer is LE; a field is BE only where marked [R Helpers.cs, Helpers.Serializer; FieldEndianness attributes].

## Part A. Creality files

### A1. Versions and how to tell them apart

| File | Version field | UVtools offers it | Encryption |
|---|---|---|---|
| name.v1.cxdlp | none | No: commented out in the format list [R FileFormat.cs, AvailableFormats list: `//new CXDLPv1File()`] | none [R V1] |
| name.cxdlp | 2 or 3 (writes 3) | Yes [R CXDLP, AvailableVersions, DEFAULT_VERSION] | none [R CXDLP] |
| name.cxdlpv4 | 4 | Yes [R V4] | layer data only, optional, key in header [R V4] |

All start with u32 BE 9 and the 9 bytes `CXSW3DV2\0`. In .cxdlp and .cxdlpv4 the next u16 BE is the version [R CXDLP, V4 Header]. In v1 the same two bytes are the layer count [R V1 Header]. Telling by content: version 4 means v4 layout; 2 or 3 means .cxdlp; anything else could be v1 [I; a v1 file of 2, 3 or 4 layers is ambiguous]. UVtools chooses by file ending [I from FileExtensions]. Vulcan can leave v1 out: UVtools does not offer it [I].

CXDLP's check accepts a magic that starts `CXSW3D` and has length MagicSize-1 [R CXDLP, decode validation].

### A2. Layout of .cxdlp (versions 2 and 3)

Order: header, 3 previews, slicer info, layer area table, version-3 block (version 3 only), layers, footer, checksum [R CXDLP, EncodeInternally, DecodeInternally].

Header, all BE [R CXDLP, Header]:

| Offset | Type | Field | Value written |
|---|---|---|---|
| 0 | u32 | MagicSize | 9 |
| 4 | 9 bytes | Magic | `CXSW3DV2\0` |
| 13 | u16 | Version | 3 |
| 15 | u32 + bytes | PrinterModel: length counting the NUL, then text and NUL [R Objects/NullTerminatedUintStringBigEndian.cs] | machine name |
| Q | u16 | LayerCount | |
| Q+2 | u16 | ResolutionX | |
| Q+4 | u16 | ResolutionY | |
| Q+6 | 64 bytes | reserved | zeros |

Previews: 116x116, 290x290, 290x290, in that order; each is raw pixels (width x height x 2 bytes, no length prefix) followed by the bytes 0D 0A [R CXDLP, ThumbnailsOriginalSize, encode and decode]. A pixel is RGB565 BE: `((r & 0xF8) << 8) | ((g & 0xFC) << 3) | (b >> 3)` [R FileFormat.cs, EncodeImage, DATATYPE_RGB565_BE]. Rows first [I from the Mat layout].

Slicer info [R CXDLP, SlicerInfo]. Three strings, each a u32 BE byte length and then UTF-16BE text without NUL: DisplayWidth (mm), DisplayHeight (mm), LayerHeight (mm). Widths are rounded to 2 decimals and written with a dot (invariant culture). Then eleven u16 BE:

| # | Field | Unit in file | UVtools value |
|---|---|---|---|
| 1 | ExposureTime | tenths of a second | normal exposure x 10 |
| 2 | WaitTimeBeforeCure | s | at least 1; source says "1 as minimum or it wont print!" |
| 3 | BottomExposureTime | whole s | |
| 4 | BottomLayersCount | layers | |
| 5 | BottomLiftHeight | mm | default if 0 or less |
| 6 | BottomLiftSpeed | mm/s | |
| 7 | LiftHeight | mm | default if 0 or less |
| 8 | LiftSpeed | mm/s | |
| 9 | RetractSpeed | mm/s | one for all layers |
| 10 | BottomLightPWM | 0..255 | 255 by default |
| 11 | LightPWM | 0..255 | 255 by default |

Rounding is half away from zero, clamped to u16 [R CXDLP, RoundToUShort]. UVtools holds speeds in mm/min and converts to mm/s for this format [R CXDLP, FormatSpeedUnit; FileFormat.cs, CoreSpeedUnit].

Layer area table: LayerCount x u32 BE, then 0D 0A. Each is the area of the layer's largest outer contour in mm2 x 1000 [R CXDLP, PreLayer and encode].

Version-3 block, in order [R CXDLP, SlicerInfoV3]. The strings have BE lengths; the other numbers carry no endian mark and so are LE [I from the serializer default].

| Type | Field | Value |
|---|---|---|
| u32 BE len + string NUL | SoftwareName | software and version |
| u32 BE len + string NUL | MaterialName | may be empty |
| u8 | DistortionCompensationEnabled | 0 |
| u32 | DistortionCompensationThickness | 600 |
| u32 | DistortionCompensationFocalLength | 300000 |
| u8 | XYAxisProfileCompensationEnabled | 1 |
| u16 | XYAxisProfileCompensationValue | 0 |
| u8 | ZPenetrationCompensationEnabled | 0 |
| u16 | ZPenetrationCompensationLevel | 1000 |
| u8 | AntiAliasEnabled | 1 |
| u8 | AntiAliasGreyMinValue | 1 |
| u8 | AntiAliasGreyMaxValue | 255 |
| u8 | ImageBlurEnabled | 0 |
| u8 | ImageBlurLevel | 2 |
| 2 bytes | PageBreak | 0D 0A |

Each layer [R CXDLP, LayerDef]: u32 BE LayerArea (same as in the table), u32 BE LineCount, LineCount x 6 bytes, 0D 0A. A layer holds no height, time or movement of its own.

Footer: u32 BE 9, `CXSW3DV2\0` [R CXDLP, Footer]. Then u32 BE checksum over every byte before it [R CXDLP, checksum]:

- Version 3: CRC-32 with the reflected polynomial 0xEDB88320, start value 0, no final XOR: `crc = table[(u8)crc ^ byte] ^ (crc >> 8)`. This is not the zlib CRC. For the ASCII bytes `123456789` it gives 0x2DFD2D88 [computed by this researcher from that rule, not from UVtools].
- Version 2: XOR of all bytes, stored in the u32. The reader skips 3 bytes and reads 1.

The reader compares against file length minus 4 [R CXDLP, decode].

### A3. The picture coding of .cxdlp

The picture is a list of vertical runs. Black is not stored. A run is 6 bytes: startY (13 bits), endY inclusive (13 bits), startX (14 bits), as one 40-bit BE number, then the grey byte [R CXDLP, LayerLine, WriteBytes].

    b0 = (startY >> 5) & 0xFF
    b1 = ((startY << 3) + (endY >> 10)) & 0xFF
    b2 = (endY >> 2) & 0xFF
    b3 = ((endY << 6) + (startX >> 8)) & 0xFF
    b4 = startX & 0xFF
    b5 = grey

    startY = (((b0 << 8) + b1) >> 3) & 0x1FFF
    endY   = (((b1 << 16) + (b2 << 8) + b3) >> 6) & 0x1FFF
    startX = ((b3 << 8) + b4) & 0x3FFF

Order: columns by rising x, runs in a column by rising y; a run is one unbroken stretch of one grey; UVtools walks only the layer's bounding rectangle [R CXDLP, layer encoding; ColumnLines.TryGetNextColorRun]. Greys are the full 8 bits, so 255 lit levels. y must be below 8192 and x below 16384.

Worked example (computed from the rules): column x=300, rows 100 to 199, white gives `03 20 31 C1 2C FF`.

### A4. Layout of .cxdlpv4

Header [R V4, Header]. The first four fields are BE, everything after the model name is LE.

| Offset | Type | Field | Value |
|---|---|---|---|
| 0 | u32 BE | MagicSize | 9 |
| 4 | 9 bytes | Magic | `CXSW3DV2\0` |
| 13 | u16 BE | Version | 4 |
| 15 | u32 BE + bytes | PrinterModel with NUL | |
| P+0 | u16, u16 | ResolutionX, ResolutionY | pixels |
| P+4 | f32 x3 | BedSizeX, BedSizeY, BedSizeZ | mm |
| P+16 | f32 | PrintHeight | mm |
| P+20 | f32 | LayerHeight | mm |
| P+24 | u32 | BottomLayersCount | |
| P+28 | u32 | PreviewSmallOffsetAddress | file offset |
| P+32 | u32 | LayersDefinitionOffsetAddress | file offset |
| P+36 | u32 | LayerCount | |
| P+40 | u32 | PreviewLargeOffsetAddress | file offset |
| P+44 | u32 | PrintTime | s |
| P+48 | u32 | ProjectorType | 0 normal, 1 mirrored |
| P+52 | u32 | PrintParametersOffsetAddress | |
| P+56 | u32 | PrintParametersSize | 68 |
| P+60 | u32 | AntiAliasLevel | 1 |
| P+64 | u16 | LightPWM | 255 |
| P+66 | u16 | BottomLightPWM | 255 |
| P+68 | u32 | EncryptionKey | 0 |
| P+72 | u32 | SlicerAddress | |
| P+76 | u32 | SlicerSize | 76 |

P = 19 + the model length field's value; the header ends at P+80.

Write order [R V4, EncodeInternally]: header (placeholder), small preview, large preview, print parameters, slicer info, layer table (LayerCount x 40 bytes), then for each layer its 44-byte extended record followed by its picture data; then the table and header are rewritten, and the checksum (u32 BE, the same raw CRC-32 as .cxdlp version 3, over all bytes before it) is appended.

Preview [R V4, Preview]: u32 width, u32 height, u32 ImageOffset (absolute, just after this 32-byte record), u32 ImageLength, four u32 zeros, then the data. Sizes 120x120 and 300x300 [R V4, ThumbnailsOriginalSize].

Preview code [R FileFormat.cs, EncodeChituImageRGB15Rle; Vulcan print/ctb/code.rs, picture]: pixels in rows, each a u16 LE `(b >> 3) | ((g >> 2) << 5) | ((r >> 3) << 11)` with bit 5 (0x20) taken as the repeat flag, so green keeps 5 bits. One pixel: the word with bit 5 clear. Two: the word twice. Three or more: the word with bit 5 set, then u16 LE `(count - 1) | 0x3000`; count at most 0xFFF.

Print parameters, 68 bytes, all 4-byte fields in this order [R V4, PrintParameters]: BottomLiftHeight f32 (total of both stages), BottomLiftSpeed f32, LiftHeight f32 (total), LiftSpeed f32, RetractSpeed f32, VolumeMl f32, WeightG f32, CostDollars f32, BottomLightOffDelay f32, LightOffDelay f32, BottomLayerCount u32, ExposureTime f32, BottomExposureTime f32, four u32 zeros. Speeds are mm/min [I: no speed conversion is declared for v4]; times s; heights mm.

Slicer info, 76 bytes [R V4, SlicerInfo]: BottomLiftHeight2 f32, BottomLiftSpeed2, LiftHeight2, LiftSpeed2, RetractHeight2, RetractSpeed2, RestTimeAfterLift, PerLayerSettings (u32, 0 or 1), ModifiedTimestampMinutes (u32, minutes since 1970), AntiAliasLevel (u32), SoftwareVersion (u32, 0), RestTimeAfterRetract (rest before exposure), RestTimeBeforeLift (rest after exposure), ExposureTime, BottomExposureTime, RestTimeAfterLift2, TransitionLayerCount (u32), two u32 zeros. Unlisted types are f32.

Layer table entry, 40 bytes [R V4, LayerDef]: PositionZ f32 mm, ExposureTime f32 s, LightOffSeconds f32, DataAddress u32 (offset of the extended record), DataSize u32 (picture length + 44), DataType u32 0, CentroidDistance u32 0, LargestArea u32 (mm2 x 1000), two u32 zeros.

Extended record, 44 bytes, 11 f32 [R V4, LayerDefEx]: LiftHeight (total), LiftSpeed, LiftHeight2, LiftSpeed2, RetractSpeed, RetractHeight2, RetractSpeed2, RestTimeBeforeLift (after exposure), RestTimeAfterLift, RestTimeAfterRetract (before exposure), LightPWM (0..255).

Light-off delay and the wait times exclude each other: UVtools zeroes one when the other is set [R V4, property setters].

### A5. Picture coding of .cxdlpv4

Two codes. The header does not say which; a reader inspects the first layer's data [R V4, DetectLayerImageEncoding; PixelPairRleCodec.cs, IsMatch]. The writer chooses [R V4, GetEncodeLayerImageEncoding]: odd width gives the first; model `HALOT-X1` or `R009`, or a 15120x6230 screen, gives the second; otherwise the first.

Seven-bit code [R CtbRleCodec.cs; Vulcan print/ctb/code.rs]. Pixels in rows across the whole screen; runs may cross rows. grey7 = grey >> 1. One pixel is the byte grey7. A longer run is grey7 | 0x80, then the length BE: up to 0x7F `0xxxxxxx`; to 0x3FFF `10xxxxxx` + 1 byte; to 0x1FFFFF `110xxxxx` + 2; to 0x0FFFFFFF `1110xxxx` + 3. Reading gives 0 for code 0 and (grey7 << 1) | 1 otherwise: 128 levels, lit ones 3 to 255.

UVtools writes grey 1 as code 0 (dark). Vulcan's encoder raises it to code 1 so that a lit pixel stays lit [R code.rs, encode].

Example: 200 black, 3 white, 1 of grey 128 gives `80 80 C8  FF 03  40`.

Pixel-pair code (HALOT-X1) [R PixelPairRleCodec.cs]. Row by row, runs never cross a row, width even. A unit byte has bit 7 set, bit 6 clear, bits 0-2 the left pixel and bits 3-5 the right pixel, each grey >> 5. Reading expands 3 bits as (g << 5) | (g << 2) | (g >> 1): 0, 36, 73, 109, 146, 182, 219, 255. Repeat bytes (bit 7 clear) follow: BE 7-bit groups of (count - 1), as few as possible, none when count is 1. Example: a white row 8 pixels wide is `BF 03`.

Scrambling [R V4; FileFormat.cs, XorKeystream; code.rs, scramble]. Only if EncryptionKey is not 0, and only each layer's picture bytes: step = key x 0x2D83CDAC + 0xD8A83423; stream = (layer x 0x1E1530CD + 0xEC3D47CD) x step; each 4-byte word is XORed with stream as LE, then stream += step (all wrapping u32). UVtools' encoder sets the key to 0 [R V4: "// Force disable encryption"]. The key is in the clear header.

### A6. Settings, and what Form would say

| Setting | .cxdlp | .cxdlpv4 |
|---|---|---|
| Exposure | per file; normal in 0.1 s, bottom whole s | per file and per layer, f32 s |
| Lift | one stage; bottom and normal height and speed | two stages; file and per layer |
| Retract | one speed for all | two stages; file and per layer |
| Waits | one rest before exposure | before exposure, before lift, after lift; also light-off delay |
| Light power | per file, bottom and normal | per file bottom and normal, and per layer |
| Transition layers | not stated | count in file, times per layer |

Per-layer values in v4 [R V4, PrintParameterPerLayerModifiers]: PositionZ, LightOffDelay, WaitTimeBeforeCure, ExposureTime, WaitTimeAfterCure, LiftHeight, LiftSpeed, LiftHeight2, LiftSpeed2, WaitTimeAfterLift, RetractSpeed, RetractHeight2, RetractSpeed2, LightPWM. The flag PerLayerSettings says they count [R V4, OnBeforeEncode]; set it whenever layers differ [I].

Proposed answers to Vulcan's Form (print/form.rs, Holds) [all I]:

| Holds | .cxdlp | .cxdlpv4 |
|---|---|---|
| moving | BottomLift | Full |
| second_stage | false | true |
| resting | OneBeforeExposure | Each |
| fades_from_first | false | false |
| least_grey | 1 | 1 with Vulcan's seven-bit code; 32 for pixel-pair |
| ways | One, Grey | One, Again, Grey |
| picture sizes | 116, 290, 290 | 120, 300 |

Holds has no way to say that .cxdlp keeps bottom exposure and lift heights in whole units and speeds in whole mm/s; narrow.rs would need it or the writer rounds and the summary shows the rounded value [I].

### A7. The same height twice

- UVtools allows it only where a layer has its own Z [R FileFormat.cs, CanUseSameLayerPositionZ]. Its double exposure needs that, per-layer lift height and per-layer exposure [R UVtools.Core/Operations/OperationDoubleExposure.cs, ValidateSpawn].
- .cxdlp has none of these: impossible, use Darker grey [I from the layout].
- .cxdlpv4 has all. It is not in the list of formats where per-layer settings are a problem [R CoreSettings.cs, PerLayerSettingsProblematicFileFormats: Anycubic, Anycubic ZIP, Goo, PHZ].
- UVtools can set no lift or a small lift for repeated heights [R FileFormat.cs, SetNoLiftForSamePositionedLayers, SetLiftForSamePositionedLayers]. Vulcan lifts 0.1 mm for the second light (AGAIN_LIFT_MM, print.rs, PrintSettings::of_row). The design spec says only G-code printers can stay still (docs/superpowers/specs/2026-12-30-exposure-of-parts-design.md, section 3). Use the same lifted way.
- I found no statement about Creality firmware and repeated heights. Needs a test print [I].

### A8. Printers

Source: UVtools PrusaSlicer/printer/Creality *.ini (pixels, sizes, mirror, format in notes); mirror and sizes agree with UVtools.Core/Printer/Machine.cs (Machine.Machines) [R]. All are landscape. None is among Vulcan's machines (src/vulcan-profile/src/machines.rs) [R]. Maker of all: Creality.

| Name | Model (Machine.cs) | Ending, version | Pixels across x deep | Screen mm | Height mm | Mirrored | Greys | Special |
|---|---|---|---|---|---|---|---|---|
| CT-005 Pro | CT-005 | .cxdlp 3 | 3840x2400 | 192x120 | 250 | no | 256 | |
| CT-133 Pro | CT133PRO | .cxdlp 3 | 3840x2160 | 293.76x165.24 | 300 | no | 256 | model string, see below |
| Halot Lite CL-89L | CL-89L | .cxdlp 3 | 3840x2400 | 192x120 | 200 | no | 256 | |
| Halot Sky CL-89 | CL-89 | .cxdlp 3 | 3840x2400 | 192x120 | 200 | no | 256 | |
| Halot Max CL-133 | CL-133 | .cxdlp 3 | 3840x2160 | 293.76x165.24 | 300 | no | 256 | |
| Halot One CL-60 | CL-60 | .cxdlp 3 | 1620x2560 | 81x128 | 160 | no | 256 | |
| Halot One Plus CL-79 | CL-79 | .cxdlp 3 | 4320x2560 | 172.8x102.4 | 160 | no | 256 | |
| Halot One Pro CL-70 | CL-70 | .cxdlp 3 | 2560x2400 | 130.56x122.4 | 160 | no | 256 | |
| Halot Sky Plus CL-92 | CL-92 | .cxdlp 3 | 5760x3600 | 198.14x123.84 | 210 | no | 256 | |
| Halot Ray CL925 | CL925 | .cxdlp 3 | 5760x3600 | 198.14x123.84 | 210 | no | 256 | |
| Halot Mage CL-103L | CL-103L | .cxdlpv4 4 | 7680x4320 | 228.096x128.304 | 230 | yes | 128 | |
| Halot Mage Pro CL-103 | CL-103 | .cxdlpv4 4 | 7680x4320 | 228.096x128.304 | 230 | yes | 128 | |
| Halot X1 | HALOT-X1 | .cxdlpv4 4 | 15120x6230 | 211.68x118.37 | 200 | no | 8 | pixel-pair code |

"Greys" is levels including black that the file's code holds.

Already in Vulcan and not Creality files: LD-002H, LD-002R, LD-006 (UVtools notes say .ctb version 3; machines.rs lists them as Ctb) [R].

Start values in the ini notes [R]: .cxdlp and Mage: WaitTimeBeforeCure 2, BottomLiftHeight 7, LiftHeight 6, BottomLiftSpeed 80, LiftSpeed 80, RetractSpeed 150, both light PWM 255. X1: BottomLightOffDelay 4, LightOffDelay 4, both lift heights 8, speeds 300, PWM 255. Units are those of UVtools' custom values; check speeds against mm/min before using them [I].

The model string. The .cxdlp setter cuts a name not starting `CL-` or `CT-` to the first match of `(CL|CT)-?[0-9]+[a-zA-Z]?` [R CXDLP, MachineName]. So the notes' `HALOT-CT133-PRO` would become `CT133`, and Machine.cs' `CT133PRO` would become `CT133P` [I from the regex]. An encoder with no CL/CT name picks the first Creality CL/CT machine of the same screen and fails if there is none [R CXDLP, encode]; several share a screen. V4 maps `HALOT[- ]?X1` to `HALOT-X1` [R V4, MachineName]. Which string each printer's firmware checks is unknown.

## Part B. Light power

### B1. Per kind of file

| Kind of file | In the file | Range, unit | UVtools writes | Vulcan writes today |
|---|---|---|---|---|
| .pp1m and other Anycubic ZIP | no bottom or normal power [R AnycubicZipFile.cs, PrintParameterModifiers has no PWM] | none | a constant LightIntensity 9000 among the penetration constants [R AnycubicZipFile.cs, LightIntensity] | `"light_intensity": 9000` (print settings.rs, penetration_constants). A curing constant, not a power setting [I] |
| Older Anycubic | none found [R search of AnycubicFile.cs for PWM and intensity] | none | nothing | nothing (anycubic.rs) |
| .goo | header bottom then normal, u16 BE; u16 BE per layer [R GooFile.cs, BottomLightPWM, LightPWM] | 0..255 duty | defaults DefaultBottomLightPWM, DefaultLightPWM (255) | 255: LIGHT_POWER in print/goo.rs, header and every layer |
| plain .ctb | header: LightPWM then BottomLightPWM u16 LE; f32 per layer [R ChituboxFile.cs, Header, LayerDefEx] | 0..255 | default 255 | 255: FULL_LIGHT in print/ctb.rs, header and long layer rows |
| .sl1 | none: modifiers are bottom count and the two exposures [R SL1File.cs, PrintParameterModifiers] | none | PWM values are read from printer-note custom values only to carry into other formats [R SL1File.cs, LookupCustomValue] | nothing (sl1.rs) |
| .cxdlp | BottomLightPWM then LightPWM, u16 BE, per file only | 0..255 | 255 | not a Vulcan form |
| .cxdlpv4 | header LightPWM then BottomLightPWM u16 LE; f32 per layer | 0..255 | 255 | not a Vulcan form |

UVtools offers 1 to 255 in steps of 5 as "UV LED power" [R FileFormat.cs, PrintParameterModifier.LightPWM, BottomLightPWM]. A header comment says "This appears to be an 8-bit quantity where 0xFF is fully on and 0x00 is fully off." [R V4, Header, BottomLightPWM]. So percent = value / 255 x 100 is a duty cycle, not measured light [I].

In .goo, whether the per-layer value counts depends on the header's per-layer mark, which Vulcan sets only when heights repeat [I from comments in goo.rs]. The header values apply otherwise [I]. Vulcan's readers skip the stored power [R goo.rs reader; I for ctb].

### B2. Where a "Light power" setting would go

In src/vulcan-profile/src/fields.rs, function resin_fields (line 460), in the `exposure` list (line 466) after `bottom_exposure` and `support_exposure`. The helper `whole(name, label, min, max, start, help)` (line 151) used by `half_grey` fits a 0 to 255 value. Fields there get Group::Exposure and become per-machine values (of_machine) [R the loop at the end of resin_fields].

Places that would have to follow [R by search; not designed]:

- src/vulcan-resin/src/print.rs, PrintSettings (bottom_exposure_s at line 188; there is no light field).
- src/vulcan-cmd/src/plate.rs:342, where settings are built from fields.
- src/vulcan-cmd/src/profiles.rs:646, values taken back from a print file.
- src/vulcan-profile/src/start_values.rs:271, start values (no light values there today).
- print/ctb.rs and print/goo.rs, the constants above.
- print/narrow.rs, LeftOut, for forms that hold no light power.

## UNREACHED

- UVtools: the parts of CrealityCXDLPFile.cs, CrealityCXDLPv1File.cs and CrealityCXDLPv4File.cs not needed for the layout (partial saves, conversions) were not all read line by line.
- UVtools: the other FileFormats files and FileFormat.cs were searched and read only where cited.
- Vulcan: print/anycubic.rs, sl1.rs, pwsz.rs, times.rs and narrow.rs were read in part; machines/tests.rs was not read.
- No real .cxdlp or .cxdlpv4 file and no Creality documentation were available.

## Open questions

1. Which model string does each printer's firmware accept (notably CT-133 Pro, and the printers sharing a screen)?
2. Does a v4 printer other than the X1 accept the seven-bit code, and does the X1 accept key 0 with pixel pairs? UVtools says so by what it writes; not tried.
3. Do Halot printers accept two layers at one height with a 0.1 mm lift?
4. Should .cxdlp version 2 be read? UVtools reads it; Vulcan need only write 3.
5. Should Light power be percent or 0 to 255? Files store 0 to 255.
6. Can a maintainer supply files made by Creality's own slicer, to compare the reserved and fixed values?

## Decisions

- One output file, no part files.
- .cxdlp v1 is described only for telling versions apart, since UVtools does not offer it.
- Worked examples and the CRC test value were computed from the read rules, not taken from a file.
- "Greys" in the printer table counts levels of the file code, not the screen's ability.
- The Holds answers are proposals.
- Vulcan is cited by file and symbol, with line numbers where I had them.

### v1 layout, for telling apart only [R V1]

u32 BE 9, magic, u16 BE LayerCount, u16 ResolutionX, u16 ResolutionY; same previews and slicer info, but exposure in whole seconds and speeds not converted; a table of lit-pixel counts and 0D 0A; layers as u32 lit pixels, u32 line count, lines, 0D 0A; footer u32 9, magic, u32 7; no checksum.

No text aimed at agents was met in the files read.
