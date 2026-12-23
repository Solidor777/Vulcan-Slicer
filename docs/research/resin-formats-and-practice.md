# Resin printer file formats and good practice

Scope: the user's printer, its file format (enough to write a Rust encoder), the other common formats, anti-aliasing, support and hollowing practice, resin profile fields, and Rust prior art. Research date: 2026-12-22.

Source short names (all in the UVtools repository, at the commit listed in `README.md`):
AZF = UVtools.Core/FileFormats/AnycubicZipFile.cs, AF = .../AnycubicFile.cs, GOO = .../GooFile.cs, CTBE = .../CTBEncryptedFile.cs, CTB = .../ChituboxFile.cs.
Web facts come from search and fetch tools that return summaries, not page text. Treat them as less certain than source citations.

## Added after the survey: checked against real files

Measured on 2026-12-22 by reading the ZIP entries of the user's own `.pp1m` files with Python (read only). This section overrides the open questions and "Unverified" notes below where they differ.

- The printer is an Anycubic Photon P1 Max: the files carry `"name": "Anycubic Photon P1 Max"`, 11520 x 8640, `xy_pixel` 24.8, usable size 285.5 x 214 x 300 mm, `rotate_z` 180.
- `pw0Img` layers are written by both Chitubox 1.2.3 and Photon Workshop 4.1. One middle layer from each was decoded with the rule in section 2.6: both gave exactly 99,532,800 pixels, all 16 grey levels in use.
- Photon Workshop 4.2 (one sample) wrote `pwszImg`, the vector form. So both forms are current.
- Workshop files keep `"key_image_format": "pwszImg"` even when the layers are `pw0Img`.
- Chitubox leaves out `lcd_function.json` and the whole `machine_type` block, writes two previews rather than three, and names its own user resin in `active_resins`. Inferred: a named active resin is a cleaner answer to UVtools issue 1176 than two profiles called `default_resin`.
- All entries use ordinary ZIP deflate.
- Preview entries are `preview_0.png` upward.
- Real jobs are large: 288 to 5,507 layers, and up to about 730 MB per file.
- Not known: which of these files were printed successfully.

## 0. Planner summary
- The P1 Max file is `.pp1m`: a ZIP container, the same family as PWSZ (AZF:1266-1273).
- UVtools writes its layers as `pw0Img`, a simple 4-bit-grey RLE (AZF:2385, AF:2544-2617). Start there.
- Print settings must be written to every resin profile whose name matches the active one, factory and user (UVtools issue 1176).
- UVtools is AGPL-3.0. Porting its code makes Vulcan AGPL.
- Encrypted CTB carries a vendor anti-reverse-engineering notice and hidden AES keys. Keep it out of the first release.

## 1. The user's printer: Anycubic Photon P1 Max

| Item | Value | Source |
|---|---|---|
| Resolution | 11520 x 8640 | UVtools.Core/Printer/Machine.cs:585-594; PrusaSlicer/printer/Anycubic Photon P1 Max.ini |
| LCD active area | 285.696 x 214.272 mm | same two files |
| Pixel | 24.8 um square | computed: 285.696/11520 = 214.272/8640 = 0.0248 |
| Height | 300 mm | same two files |
| Mirror | horizontal (display_mirror_x = 1) | ini; Machine.cs:593 |
| Layer height | 0.02-0.15 mm | https://wiki.anycubic.com/en/resin-3d-printer/anycubic-photon-p1-max/faq (search summary) |
| Light | 405 nm, COB with Fresnel lens | https://www.liqcreate.com/supportarticles/anycubic-photon-p1-max-resin-3dprinter/ |
| Release | ordinary Z lift, force-sensing ("Dynamic Release"); "Wave Release" film. No source mentions tilt | https://www.fauxhammer.com/reviews/anycubic-photon-p1-max-review-the-first-large-resin-printer-that-actually-makes-sense/ |
| Vat | heated, about 1.9 L | same; https://www.hoffman.engineering/uncategorised/anycubic-p1-max-hands-on-review-is-18-3l-worth-it/ |
| Extension | `.pp1m`, file in the USB root | AZF:1273; https://wiki.anycubic.com/en/resin-3d-printer/anycubic-photon-p1-max/usb-recognition-issue (search summary) |
| Anti-aliasing in Anycubic profiles | 16 | https://store.anycubic.com/blogs/news/resin-settings-for-anycubic-3d-printers |

Conflicts:
- Build width: Anycubic and reviews say 285.5 mm. UVtools uses 285.696 mm (the pixel grid). Inferred: keep both, as usable volume (285.5 x 214) and pixel mapping (285.696 x 214.272).
- Vat temperature: 35 C (Hoffman) against adjustable to 40 C (Fauxhammer).
- Screen diagonal: reviews say 14, 14.5 and 14.7 inch. The area above gives 14.06 inch.
- The PrusaSlicer ini has tilt-time keys. Inferred: inherited from its Prusa SL1 parent ("inherits = Original Prusa SL1"), not a P1 Max feature.
- The manufacturer store page did not return its specification table. The LCD bit depth was not found.

UVtools' PrusaSlicer profile defaults: WaitTimeBeforeCure 2.5 s, lift 8 mm, lift and retract 120 mm/min, light PWM 255 (ini, printer_notes). Anycubic's page gives: 0.05 mm, Standard resin 2 s, bottom 20 s, lift 5 mm at 3 mm/s, light-off 2 s. It also gave "bottom layers 1", which looks wrong or misread (Unverified). UVtools issue 1176 reports the factory profile as 0.05 mm, 3 s, 4 bottom layers at 30 s.

## 2. The .pp1m format

### 2.1 Container (ZIP)
Entries, in the order UVtools writes them (AZF:1197-1203, 2347-2470):

| Entry | Content |
|---|---|
| `preview_images/preview_{0}.png` | thumbnails 224x168, 336x252, 800x600 (AZF:1911-1912, 2349). The index base is set by a helper I did not read |
| `anycubic_photon_resins.pwsp` | JSON: machine and resin settings |
| `layers_controller.conf` | JSON: per-layer list |
| `lcd_function.json` | JSON |
| `print_info.json` | JSON |
| `software_info.conf` | JSON |
| `layer_images/layer_{n}.pw0Img` | n from 0 (AZF:2446) |
| `calc_layer_volumes.data` | binary |
| `scene.slice` | binary |

Zip compression level is set in helpers I did not read (Unverified). Compare with a Photon Workshop file.

### 2.2 anycubic_photon_resins.pwsp
Root: `version`="3", `machine_type`, `machine_extern` (AZF:63-78).

`machine_type` (AZF:105-187), with defaults: `version`="3", `name`, `key_suffix` (set to the extension, AZF:2277), `key_image_format`="pwszImg", `res_x`, `res_y`, `xy_pixel`, `xy_pixel_y` (um), `rotate_z`, `max_samples`=16, `property`=119, `print_xsize`, `print_ysize`, `print_zsize` (mm), `max_file_version`=518, `prev_back_color`, `prev_model_color`, `prev_supports_color` (float[3]), `prev_image_size`=[224,168], `child_screen`=[{x,y,width,height}], `prev2_back_color`, `prev2_image_size`=[336,252], `raster_segments_capacity`=0, `raster_antialiasing`=8, `cloudprev_back_color`, `cloudprev_imag_size`=[800,600] (the typo is real), `print_platform_zheights`=[0].

`machine_extern` (AZF:616-650): `version`, `alias`, `picture` (name without spaces + ".png"), `cloud_property`, `device_cn_code`, `factory_resins`[], `user_resins`[], `active_resins`=["default_resin"], `firmware_calc_print_time`=1, `firmware_calc_print_time_paras`, `firmware_calc_exp_time_paras`. The last two objects (AZF:510-615) were not read.

Each resin: `version`="2", `property`, `depth_penetration_curve`, `slice_extpara`, `slicepara` (AZF:487-502; take the exact key names from those lines' attributes or a sample file).
- property (AZF:194-240): version, code="10", currency, price, type, volume, subfunc_code, density=1.2, target_temperature=25, film_name="NFEP", name="default_resin". Optional brand_name, resin_name, setting_name must be omitted when empty, because Workshop rejects them on legacy user resins (AZF:223).
- slicepara (AZF:422-479): anti_count=1, blur_level, bott_layers, bott_off_time, bott_time, bott_wait_before_lift, bott_time_dual, exposure_time, wait_before_lift, gray_level, off_time=0.5, use_indivi_layerpara, use_random_erode, zthick, zup_height, zup_speed=6, zdown_speed=6, bott_wait_after_lift, wait_after_lift. Seconds, mm, mm/s (AZF:1219).
- slice_extpara (AZF:371-414): version="3", multi_state_used, transition_layercount, transition_type, multi_state_paras = {bott_0, bott_1, normal_0, normal_1: {height, up_speed, down_speed}} (the two-stage motion), exposure_compensate, intelli_mode, max_acceleration=2.0, separate_support_exposure_delayed, material_scale_coeffs[], material_scale_coeffs_mode, material_scale_xyz.
- depth_penetration_curve (AZF:278-303): zthick_min=0.01, zthick_max=0.2, light_intensity=9000, safety_coefficient=1.6, current_tempcurve_selector, temperature_coefficients[{temperature,x_coefficient,y_compensation}].

Pitfall (https://github.com/sn4k3/UVtools/issues/1176, fixed in v7.2.3, CHANGELOG.md line 5): factory and user profiles are both named `default_resin`. Writing only the user one left the factory 0.05 mm layer height in use. A 0.02 mm print stopped at layer 5999, which is 300 mm at 0.05 mm per layer. Write identical values to both (AZF:1928-1944).

### 2.3 Other JSON
- layers_controller.conf (AZF:658-691): `{count, paras:[{exposure_time, layer_index, layer_minheight, layer_thickness, zup_height, zup_speed}]}`. layer_minheight is the running sum of earlier thicknesses; zup_speed is mm/s (AZF:2323-2340).
- print_info.json: model_layers_count and per-estimate estimated_cost, estimated_cost_currency, estimated_time, estimated_volume, estimated_weight (AZF:785-856).
- lcd_function.json: a models-processed block (models[{auto_support, hollow, makeronline_sourceid=-1, manual_support, name, punch, source_from}], scene_models_from, slice_paras_process, software_version) and a rerf block (enable, model_name, model_type=1, partition_exposure_array, partition_num) (AZF:693-783; wrapper key names at 771-778 not quoted here).
- software_info.conf: mark, opengl="3.3-CoreProfile", os, version (AZF:858-870).

### 2.4 scene.slice (little-endian; byte order is the serializer default, Inferred)
AZF:921-1004, in order: magic "ANYCUBIC-PWSZ" (16 bytes, zero-terminated); software (64 bytes); u32 binary_type=3; u32 version=1; u32 slice_type=0; u32 model_unit=0 (mm); f32 point_ratio=1; u32 layer_count; f32 x_start, y_start, z_min, x_end, y_end, z_max; u32 model_stats; u32[64] zero; 4 bytes "<---"; u32 layer_def_count; layer defs; 4 bytes "--->".
Layer def (AZF:885-913): f32 height (layer Z), area mm2, x_start, y_start, x_end, y_end; u32 object_count; f32 max_contour_area; u32[8] zero.
X and Y are mm offsets from the display centre, rounded to 4 decimals (AZF:1009-1014, 2397-2434).

### 2.5 calc_layer_volumes.data
u32 magic 0x20251024; f32 base_step=0.2; u32 one=1; u32 count; entries {u32 layer_ref; f32 z; f32 thickness; u32[8] zero; f32 raw_volume} (AZF:1026-1071).
Algorithm (AZF:1100-1184): group round(0.2/first_thickness) layers per entry; drop the top max(1, round(0.1/first_thickness)) layers; raw_volume = sum(area_mm2 x thickness); layer_ref = max(0, start-1), or 0 for the first; if a material estimate exists, scale so the sum equals ml/0.0011; round to 4 decimals.

### 2.6 Layer image: PW0 (AF:2468-2617, limit at AF:40)
Input: the whole 11520 x 8640 8-bit image, row-major, no row breaks, already mirrored as the LCD needs.
1. grey4 = pixel >> 4. Take the run of equal grey4.
2. grey4 = 0 or 15: emit 2 bytes per chunk: `(grey4<<4) | (len>>8)`, `len & 0xFF`, len <= 4095.
3. Otherwise emit 1 byte per chunk: `(grey4<<4) | len`, len <= 15.
4. No header, checksum or encryption. Decoded grey = grey4 x 17.
Runs must total exactly width x height (decoder throws otherwise, AF:2517-2539).
Inferred: a Rust encoder can run-length encode spans directly and never allocate the 99.5 MB raster per layer. Fill grey edges from coverage.

Alternative `pwszImg` (AZF:1969-2122, 2132-2264) is vector, not raster: `{==\0`, f32 area, 4 x f32 bounds, u32 0, u32 object_count, `[--\0`, u32 0, u32 line_count, u32 1, lines of {f32 x0,y0,x1,y1; u8 flag}, `--]\0`, `==}\0`. Coordinates are mm from centre, filled with the non-zero rule. UVtools reads it first if present (AZF:2652) but does not write it, saying "pw0 better than my pmsz implementation" (AZF:2385).
Unverified: whether P1 Max firmware and Photon Workshop accept pw0Img while `key_image_format` says "pwszImg". The issue 1176 reporter printed thousands of layers from a UVtools file, so Inferred: it does. Get a Workshop-made `.pp1m` from the user and compare before the first print.

### 2.7 Testing without printing
- `UVtoolsCmd print-properties file.pp1m`, `print-issues file.pp1m`, `extract`, `compare a b`, `convert in <ext> out` (command names in UVtools.Cmd/Symbols/*.cs; convert at ConvertCommand.cs:37). v7.2.2 also has `UVtools --cmd` (CHANGELOG).
- Round-trip test: our PNG raster -> our `.pp1m` -> UVtools extract -> pixel compare against raster & 0xF0 (expanded by x17).
- Open in Anycubic Photon Workshop's sliced-file preview; check layer count, height, exposure, thumbnails (Unverified for pp1m; based on manuals for other models).
- UVtools reading a file does not prove the firmware will. Issue 1176 is a case where both profiles parsed and the print still failed. Test first print: a short calibration part.

## 3. Other formats

No market-share data was found. The order below is Inferred from which brands reviews recommend most (Elegoo and Anycubic) and which formats their printers read.

1. **.goo (Elegoo; also .prz Phrozen)** (GOO:885-886). Single binary file, BIG-endian. Header (GOO:65-357): "V3.0" (4), magic 07 00 00 00 44 4C 50 00, software name(32), version(24), time(24), machine name(32), type(32), profile(32), u16 AA, grey, blur, 116x116 RGB565 preview + CRLF, 290x290 preview + CRLF, u32 layer count, u16 resX/resY, mirror bools, f32 display, height, layer height, exposure, waits, bottom settings, two-stage lift and retract, PWM, estimates, layer-def address, grey-scale level, transition count. Layer def (GOO:359-453): u16 pause, f32 pause_z, z, exposure, light-off, three waits, lift/retract (2 stages), u16 PWM, CRLF, u32 length, data. Footer: 3 zero bytes + magic (GOO:828-845). Layer RLE (GOO:508-760): starts 0x55, ends with the bitwise NOT of the byte sum of the body. Chunk byte bits 7-6: 0 = black, 1 = grey value follows, 2 = difference from previous pixel (bit5 negative, bit4 run byte follows, low nibble delta), 3 = white. For types 0, 1, 3 bits 5-4 give 0-3 extra run-length bytes; low 4 bits are the run's low nibble. 8-bit grey. Easy to write; no legal flag seen. Elegoo Mars 4 base reads only .goo (search summary).
2. **.ctb / .cbddlp (Chitu boards)**. Binary, little-endian. Magics: cbddlp 0x12FD0019, ctb 0x12FD0086, v4 0x12FD0106, GKtwo 0xFF220810; versions 1-5 (CTB:35-38, 1006). RLE is 7-bit grey: high bit = run follows, run length in 1-4 prefix-coded bytes (CtbRleCodec.cs). Optional XOR keystream per layer: init = seed*0x2d83cdac + 0xd8a83423; key = (layer*0x1e1530cd + 0xec3d47cd)*init (CTB:2048-2055). v4 embeds a 320-byte copyright notice (CTB:49-50).
3. **Encrypted .ctb** (magic 0x12FD0107, CTBE:26). Settings block is AES-CBC; a SHA-256 of a checksum is encrypted and appended; layers get the XOR key; v5 adds 8 unknown bytes (CTBE:980-1011, 1344-1376). Keys are stored obfuscated in UVtools (CTBE:39-46). The notice UVtools writes says users "shall not in any manner reproduce, distribute, modify, decompile, disassemble, decrypt, extract, reverse engineer, lease, assign, or sublicense" CBD Technology's programs or codes (CTBE:33). **Legal concern:** copying the keys may raise anti-circumvention or contract issues. This is not legal advice; get a decision before shipping it. Reports say some newer Elegoo and Phrozen boards need it (third-party, Unverified).
4. **NanoDLP (.nanodlp)**. ZIP with meta.json, slicer.json, plate.json, profile.json, override.json, info.json, plate.stl, 3d.png, PNG layers numbered from 1 (NanoDLPFile.cs:29-37, 941-992). Versions 1 and 2. Used by Athena and other NanoDLP hosts.
5. **.sl1 / .sl1s (Prusa)**. ZIP with config.ini (`key = value`: action, jobDir, expTime, expTimeFirst, layerHeight, numFade, numFast, numSlow, printerModel, usedMaterial ...), prusaslicer.ini, thumbnail/thumbnail{w}x{h}.png and 5-digit numbered PNG layers from 0 (SL1File.cs:341-370, 615-652). Simplest format; a good first test writer and interchange output.

Design advice (Inferred): define one `SlicedJob` model (printer, per-layer params, thumbnails, layer iterator) and a `FormatWriter` trait. Layers are pushed as run lists (value, length), which all of PW0, GOO, CTB and NanoDLP's internal form can consume.

## 4. Anti-aliasing on masked LCD printers
- Grey edge pixels get less light and cure partially, which hides pixel steps (https://github.com/sn4k3/UVtools/wiki/Anti-aliasing).
- Response is not linear. In that author's 3 s test, flaws began near grey 190, holes near 170, nothing cured at 160. Only about half the range was usable. Thresholds depend on resin and exposure.
- So: remap edge coverage 0..1 to [min_grey, 255] and send 0 below a cut-off. Make min_grey a resin-profile value with a calibration print. The UVtools wiki suggests discarding very dim pixels.
- Blur spreads grey inward and can under-cure fine features. Liqcreate (Mars 3, Chitubox, 50 um) found AA/grey level 3 with blur 2 best in appearance, and AA off most accurate (https://www.liqcreate.com/supportarticles/explained-tested-anti-aliasing-aa-and-blur-in-resin-3d-printing/).
- Chitubox exposes grey min/max 0-255 and image blur 2-8 pixels (https://docs.chitubox.com/en-US/chitubox/latest/configure-print-settings). Lychee offers edge AA plus small blur modes and a grey offset (search summary).
- 3D (vertical) AA: Inferred: supersample in Z (N slices within a layer, average coverage) so shallow slopes get grey bands. Cost is about N times the rasterising. No authoritative source was found for how commercial slicers do it.
- Bit depth: pp1m PW0 keeps only 16 levels (`max_samples`=16), GOO 8 bits, CTB 7 bits. The physical LCD bit depth of this panel is Unverified.
- Non-square pixels: the P1 Max is square. Other panels are not. Inferred: keep separate pitch_x and pitch_y everywhere, rasterise in pixel space after anisotropic scaling, and specify blur, erosion and elephant-foot values in mm, not pixels. AZF already carries xy_pixel and xy_pixel_y.

## 5. Supports, hollowing, suction

Presets:
| | Light | Medium | Heavy |
|---|---|---|---|
| UVtools PrusaSlicer profiles: tip dia / penetration / pillar dia (mm) | 0.5 / 0.3 / 1.0 | 0.8 / 0.4 / 1.2 | 1.0 / 0.6 / 1.5 |
| Miniature guide: tip / contact depth / pillar (mm) | 0.25 / 0.07 / 0.8-0.9 | 0.35 / 0.07 / 1.0 | 0.45 / 0.07 / 1.2 |

Sources: PrusaSlicer/sla_print/Universal 0.05 - {Light,Medium,Heavy} Supports.ini; https://titancraft.com/3d-printing/support-settings-for-miniatures/ (tip length 2-2.5 mm, raft 0.4-0.5 mm).
Other guides give tip 0.3-0.6 mm, depth 0.05-0.2 mm (search summaries). Inferred: ship editable presets nearer the guide values for this 24.8 um machine.

Shared PrusaSlicer parameters (Heavy ini): head width 3, base diameter 3, base height 1, elevation 5 mm, critical angle 45 deg, min point distance 1, density 100 %, max bridge 10, max pillar link 10, max bridges per pillar 3, small pillar 60 %, connection zigzag. Pad: enabled, brim 1.6, max merge 50, wall slope 90, object gap 1, connector stride 10 / width 0.5 / penetration 0.3.

Island and trap detection defaults (UVtools.Core/Layers/LayerIssueConfiguration.cs):
- Islands: binary threshold 1, min area 1 px, process brightness >= 10, supporting brightness >= 150, required supporting pixels = max(1, 0.25 x island pixels) (also field RequiredPixelsToSupport=10), diagonal bonds off, enhanced mode on.
- Algorithm (UVtools.Core/Managers/IssueManager.cs:329-465): skip layers on the plate; label connected components of the current layer; count bright pixels also bright in the previous layer; too few means island. Enhanced mode also checks overhang overlap before reporting.
- Overhang: subtract previous from current, threshold 127, erode (40 iterations by default), report remaining contours.
- Resin traps: threshold 100, min area 4, 10 black pixels to drain; suction cup if area >= 100 and height >= 0.5 mm.

Suction and peel: a large solid cross-section or an open-to-film cavity raises release force. No sourced force formula was found. Inferred: expose per-layer area, area change and enclosed-cup area as warnings; suggest tilting the model.

Hollowing and drains: 2 mm wall is the common start (2-3 mm for large parts; guides range 1.2-3). PrusaSlicer profile: min thickness 3, closing distance 2, quality 0.5. At least two holes per cavity, one near the plate and one far; 2-4 mm (miniatures to large), 3-5 mm common, under 2 mm clogs (search summaries, e.g. https://ct3dgroup.com/en/blog/resin-print-design-wall-thickness-drain-holes/, https://3dx.info/hollow-resin-prints-drain-holes/). Inferred: with the P1 Max's footprint, default holes to 4 mm and warn on any sealed cavity.
Internal infill for hollow resin parts: no source gathered. Inferred: use an open, self-draining lattice (every cell connected to a drain); never closed cells.

## 6. Resin profile fields

Seen: Chitubox (docs page above) has layer height, bottom layer count, exposure and bottom exposure, transition count and type (linear), waiting mode (rest times or light-off delay), rest before lift / after lift / after retract, lift and retract distance and speed (bottom and normal), light PWM and bottom PWM, grey level, blur, shrinkage compensation, tolerance compensation, per-layer print time compensation. Photon Workshop: the pwsp fields in 2.2. UVtools: its GOO and Anycubic property sets add two-stage lift and retract. Lychee's profile schema was not retrieved (Unverified).

Proposed neutral profile (units: s, mm, mm/min, C):
- identity: name, brand, type, colour, printer_id, film, density g/ml, price, currency, notes
- layers: layer_height, bottom_layer_count, transition_layer_count, transition_mode
- exposure: exposure_s, bottom_exposure_s, light_pwm, bottom_light_pwm (0-255)
- motion, each with bottom variant: lift1_height, lift1_speed, lift2_height, lift2_speed, retract1_height, retract1_speed, retract2_speed (retract2_height = lift total - retract1)
- rests, with bottom variants: wait_before_cure, wait_after_cure (before lift), wait_after_lift; light_off_delay as legacy
- environment: target_vat_temp, preheat
- compensation: xy_shrink_scale, z_scale, contour_offset, bottom_contour_offset, elephant_foot, min_grey, max_grey, blur_mm
- machine_specific: map keyed by format for extras (e.g. max_acceleration, intelli_mode, penetration curve)
Each writer declares which fields it supports and warns on dropped ones.

## 7. Rust prior art

| Project | Formats | Licence | Activity |
|---|---|---|---|
| connorslade/mslicer (slicer) https://github.com/connorslade/mslicer | ctb, goo, nanodlp, svg | GPL-3.0 | pushed 2026-12-22, 106 stars |
| msla_format 0.2.0 (from mslicer) https://docs.rs/msla_format | ctb v5 (docs.rs crate page says "Chitu Encrypted"), goo, nanodlp | GPL-3.0-only (crates.io) | updated 2026-03-23 |
| connorslade/goo | goo | MIT | archived 2026-02; replaced by msla_format |
| vvvlladimir/Encrust (slicer with MCP server, island and suction checks) | formats not determined | AGPL-3.0 | pushed 2026-12-23, 31 stars |
| sc-sla-formats 0.2.0 https://docs.rs/sc-sla-formats | 3MF slice, goo, ctb modules (one search summary said ctb/goo are still to come) | not found | unknown |

None found writes pp1m/PWSZ. Also seen, not checked: Jorgen-VikingGod/HybridSlicer (PR 183 adds pp1m saving; not confirmed Rust).
Read Encrust and mslicer before designing the slicer core (Inferred).

## 8. Licence effect
- UVtools LICENSE and file headers: AGPL-3.0. I saw no exception in the files read; I did not search the whole repo for one.
- Porting UVtools code (even translated to Rust) is a derivative work: license Vulcan AGPL-3.0. AGPL can combine with GPL-3.0 crates (GPLv3/AGPLv3 section 13; from general knowledge, check).
- The MIT goo crate is usable under any licence but is old.
- Inferred: choosing AGPL-3.0 now gives the most freedom to borrow from UVtools, Encrust, mslicer and PrusaSlicer (AGPL). Record per-file origin.

## UNREACHED
- AZF lines 510-615, 1186-1196, 1464-1890, 2686 onward (partial save).
- UVtools zip, serializer, thumbnail and SpeedConverter helpers.
- GOO encoder tail (760-825), decoder lines 560-610, lines 248-354.
- CTB.cs and CTBE bodies beyond signatures and the cited ranges; CTB struct field layouts.
- SL1 printer/material ini classes; NanoDLP JSON field lists.
- UVtools.AvaloniaControls/LICENSE; repo-wide exception search; resin trap and suction cup algorithm bodies.
- Anycubic store specification table and wiki FAQ text (fetch returned no values); Tom's Hardware spec table; Nature paper s41598-025-32448-2 (login redirect); J3D-Tech anti-aliasing page (connection failed).

## Open questions for the brief
1. Can the user supply a `.pp1m` made by Photon Workshop, plus firmware version? This settles layer format, zip method, thumbnail names and factory defaults.
2. Confirm the printer is the P1 Max and not the P1 (13312 x 5120, `.pp1`; Machine.cs:575-584).
3. Is AGPL-3.0 acceptable for Vulcan?
4. Is encrypted CTB wanted at all, given the legal flag?

## Decisions made
- Recommended PW0 over pwszImg because it is what UVtools writes.
- Ranked formats by inference, as no share data exists.
- Kept CTB and others at overview level, as asked.
- Wrote one report file; no part files.
