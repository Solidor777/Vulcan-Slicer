// SPDX-License-Identifier: AGPL-3.0-only
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::{DAffine3, DVec3, Vec3};
use vulcan_geom::Mesh;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::{NotRead, ReadFile, ReadModel, WriteModel, read_models, write_models};
use crate::{MeshIoError, recycle};

/// A file in the temporary folder that goes to the recycle bin when dropped.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let name = format!("vulcan-models-{}-{name}", std::process::id());
        Temp(std::env::temp_dir().join(name))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        if self.0.exists() {
            recycle(&self.0).expect("the file goes to the recycle bin");
        }
    }
}

fn zip(path: &Path, entries: &[(&str, &str)]) {
    let mut zip = ZipWriter::new(File::create(path).expect("created"));
    for (name, text) in entries {
        zip.start_file(*name, SimpleFileOptions::default())
            .expect("started");
        zip.write_all(text.as_bytes()).expect("written");
    }
    zip.finish().expect("finished");
}

fn read(path: &Path) -> ReadFile {
    read_models(path, &mut |_| true).expect("read")
}

/// The triangles of a box of the given size with a corner at the origin, facing outward.
fn cuboid(size: f32) -> Mesh {
    let vertices = (0..8)
        .map(|i| Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32) * size)
        .collect();
    let faces = vec![
        [0, 2, 3],
        [0, 3, 1],
        [4, 5, 7],
        [4, 7, 6],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
    ];
    Mesh::new(vertices, faces)
}

/// Six times the volume a closed mesh encloses, negative when it is inside out.
fn volume(mesh: &Mesh) -> f32 {
    (0..mesh.faces.len())
        .map(|face| {
            let [a, b, c] = mesh.corners(face);
            a.dot(b.cross(c))
        })
        .sum()
}

fn keeps_names_colours_and_places(file: &str) {
    let path = Temp::new(file);
    let models = [
        WriteModel {
            name: "Left & <right>".to_owned(),
            colour: Some([255, 128, 3]),
            parts: vec![(Arc::new(cuboid(2.0)), DAffine3::IDENTITY)],
        },
        WriteModel {
            name: "Other".to_owned(),
            colour: Some([0, 1, 254]),
            parts: vec![(
                Arc::new(cuboid(3.0)),
                DAffine3::from_translation(DVec3::new(10.25, -4.5, 7.125)),
            )],
        },
    ];
    write_models(&path.0, &models, &mut |_| true).expect("written");

    let read = read(&path.0);
    assert_eq!(read.not_read, []);
    assert_eq!(read.models.len(), 2);
    for (read, written) in read.models.iter().zip(&models) {
        assert_eq!(read.name, written.name);
        assert_eq!(read.colour, written.colour);
        let expected = written.joined();
        assert_eq!(read.mesh.faces, expected.faces);
        for (a, b) in read.mesh.vertices.iter().zip(&expected.vertices) {
            assert!(a.distance(*b) < 0.0001, "{a} {b}");
        }
    }
}

#[test]
fn three_mf_keeps_names_colours_and_places() {
    keeps_names_colours_and_places("places.3mf");
}

#[test]
fn amf_keeps_names_colours_and_places() {
    keeps_names_colours_and_places("places.amf");
}

const CORE: &str = "http://schemas.microsoft.com/3dmanufacturing/core/2015/02";

/// A 3MF mesh object of id 1 holding `cuboid(1.0)`.
fn box_object() -> String {
    let mesh = cuboid(1.0);
    let vertices: String = mesh
        .vertices
        .iter()
        .map(|v| format!(r#"<vertex x="{}" y="{}" z="{}"/>"#, v.x, v.y, v.z))
        .collect();
    let triangles: String = mesh
        .faces
        .iter()
        .map(|[a, b, c]| format!(r#"<triangle v1="{a}" v2="{b}" v3="{c}"/>"#))
        .collect();
    format!(
        r#"<object id="1"><mesh><vertices>{vertices}</vertices><triangles>{triangles}</triangles></mesh></object>"#
    )
}

#[test]
fn three_mf_in_inches_with_parts_by_reference() {
    let path = Temp::new("inches.3mf");
    let root = format!(
        r#"<model unit="inch" xmlns="{CORE}" xmlns:p="http://schemas.microsoft.com/3dmanufacturing/production/2015/06">
<resources><object id="2"><components><component p:path="/3D/Objects/box.model" objectid="1"/></components></object></resources>
<build><item objectid="2"/></build></model>"#
    );
    let part = format!(
        r#"<model unit="inch" xmlns="{CORE}"><resources>{}</resources><build/></model>"#,
        box_object()
    );
    zip(
        &path.0,
        &[("3D/3dmodel.model", &root), ("3D/Objects/box.model", &part)],
    );

    let read = read(&path.0);
    assert_eq!(read.models.len(), 1);
    let bounds = read.models[0].mesh.bounds().expect("corners");
    assert!((bounds.max - bounds.min).distance(DVec3::splat(25.4)) < 0.0001);
    assert!(read.models[0].name.ends_with("inches"));
}

#[test]
fn the_same_object_placed_twice_is_a_copy_and_a_mirrored_one_is_not() {
    let path = Temp::new("copies.3mf");
    let root = format!(
        r#"<model xmlns="{CORE}"><resources>{}</resources><build>
<item objectid="1"/>
<item objectid="1" transform="0 1 0 -1 0 0 0 0 1 5 6 7"/>
<item objectid="1" transform="-1 0 0 0 1 0 0 0 1 9 0 0"/>
</build></model>"#,
        box_object()
    );
    zip(&path.0, &[("3D/3dmodel.model", &root)]);

    let read = read(&path.0);
    assert_eq!(read.models.len(), 2);
    let [copy] = read.models[0].copies[..] else {
        panic!("one copy: {:?}", read.models[0].copies);
    };
    assert!((copy.turn - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
    assert!(copy.shift.distance(DVec3::new(5.0, 6.0, 7.0)) < 1e-9);
    let mirrored = &read.models[1];
    assert!(mirrored.copies.is_empty());
    assert!(mirrored.mesh.vertices.iter().all(|v| v.x >= 8.0));
    assert!((volume(&mirrored.mesh) - volume(&read.models[0].mesh)).abs() < 0.001);
}

#[test]
fn a_zipped_amf_reads() {
    let plain = Temp::new("plain.amf");
    let models = [WriteModel {
        name: "Box".to_owned(),
        colour: None,
        parts: vec![(Arc::new(cuboid(2.0)), DAffine3::IDENTITY)],
    }];
    write_models(&plain.0, &models, &mut |_| true).expect("written");
    let zipped = Temp::new("zipped.amf");
    let text = fs::read_to_string(&plain.0).expect("text");
    zip(&zipped.0, &[("plain.amf", &text)]);

    let read = read(&zipped.0);
    assert_eq!(read.models[0].name, "Box");
    assert_eq!(read.models[0].mesh.faces.len(), 12);
}

#[test]
fn a_protected_3mf_says_so() {
    let path = Temp::new("protected.3mf");
    let relationships = r#"<Relationships><Relationship Target="/Secure/keystore.xml" Id="k" Type="http://schemas.microsoft.com/3dmanufacturing/2019/04/keystore"/></Relationships>"#;
    zip(&path.0, &[("_rels/.rels", relationships)]);

    let refused = read_models(&path.0, &mut |_| true).expect_err("refused");
    assert!(matches!(refused, MeshIoError::Protected { .. }));
    // The same sentence serves a zipped AMF.
    assert!(!refused.to_string().contains("3MF file"), "{refused}");
}

/// The corners of each triangle in turn.
fn corners(mesh: &Mesh) -> Vec<Vec3> {
    (0..mesh.faces.len())
        .flat_map(|face| mesh.corners(face))
        .collect()
}

fn assert_shape(read: &ReadModel, written: &Mesh) {
    let (read, written) = (corners(&read.mesh), corners(written));
    assert_eq!(read.len(), written.len());
    for (a, b) in read.iter().zip(&written) {
        assert!(a.distance(*b) < 0.0001, "{a} {b}");
    }
}

fn two_boxes() -> [WriteModel; 2] {
    [
        WriteModel {
            name: "Left box".to_owned(),
            colour: Some([255, 128, 3]),
            parts: vec![(Arc::new(cuboid(2.0)), DAffine3::IDENTITY)],
        },
        WriteModel {
            name: "Right box".to_owned(),
            colour: Some([0, 1, 254]),
            parts: vec![(
                Arc::new(cuboid(3.0)),
                DAffine3::from_translation(DVec3::new(10.25, -4.5, 7.125)),
            )],
        },
    ]
}

#[test]
fn obj_keeps_shape_and_names() {
    let path = Temp::new("boxes.obj");
    let models = two_boxes();
    write_models(&path.0, &models, &mut |_| true).expect("written");

    let read = read(&path.0);
    assert_eq!(read.not_read, []);
    assert_eq!(read.models.len(), 2);
    for (read, written) in read.models.iter().zip(&models) {
        assert_eq!(read.name, written.name);
        assert_eq!(read.colour, None);
        assert_shape(read, &written.joined());
    }
}

#[test]
fn ply_keeps_the_shape() {
    let path = Temp::new("boxes.ply");
    let models = two_boxes();
    write_models(&path.0, &models, &mut |_| true).expect("written");

    let binary = read(&path.0);
    assert_eq!(binary.not_read, []);
    let [model] = &binary.models[..] else {
        panic!("one model");
    };
    let mut joined = models[0].joined();
    let second = models[1].joined();
    let base = joined.vertices.len() as u32;
    joined.vertices.extend(&second.vertices);
    joined
        .faces
        .extend(second.faces.iter().map(|face| face.map(|i| base + i)));
    assert_shape(model, &joined);

    let text = Temp::new("square.ply");
    let square = "ply\nformat ascii 1.0\nelement vertex 4\nproperty float x\nproperty float y\n\
        property float z\nproperty uchar red\nelement face 1\n\
        property list uchar int vertex_indices\nend_header\n\
        0 0 0 9\n1 0 0 9\n1 1 0 9\n0 1 0 9\n4 0 1 2 3\n";
    fs::write(&text.0, square).expect("written");
    let read = read(&text.0);
    assert_eq!(read.not_read, [NotRead::VertexColours]);
    assert_eq!(read.models[0].mesh.faces, [[0, 1, 2], [0, 2, 3]]);
}

#[test]
fn fbx_keeps_names_and_colours() {
    keeps_names_colours_and_places("boxes.fbx");
}

#[test]
fn an_fbx_in_metres_with_y_up_reads_upright_in_mm() {
    let path = Temp::new("metres.fbx");
    // A box 1 wide, 3 high along the file's up, Y, and 2 deep, in units of 100 cm.
    let mesh = cuboid(1.0);
    let corners: Vec<String> = mesh
        .vertices
        .iter()
        .map(|v| format!("{},{},{}", v.x, v.y * 3.0, v.z * 2.0))
        .collect();
    let polygons: Vec<String> = mesh
        .faces
        .iter()
        .map(|&[a, b, c]| format!("{a},{b},{}", !(c as i32)))
        .collect();
    let text = format!(
        r#"; FBX 7.4.0 project file
FBXHeaderExtension:  {{ FBXVersion: 7400 }}
GlobalSettings:  {{
    Properties70:  {{
        P: "UpAxis", "int", "Integer", "",1
        P: "UpAxisSign", "int", "Integer", "",1
        P: "FrontAxis", "int", "Integer", "",2
        P: "FrontAxisSign", "int", "Integer", "",1
        P: "CoordAxis", "int", "Integer", "",0
        P: "CoordAxisSign", "int", "Integer", "",1
        P: "UnitScaleFactor", "double", "Number", "",100
    }}
}}
Objects:  {{
    Geometry: 1, "Geometry::Box", "Mesh" {{
        Vertices: *24 {{ a: {} }}
        PolygonVertexIndex: *36 {{ a: {} }}
    }}
    Model: 2, "Model::Box", "Mesh" {{ }}
}}
Connections:  {{
    C: "OO",1,2
    C: "OO",2,0
}}
"#,
        corners.join(","),
        polygons.join(",")
    );
    fs::write(&path.0, text).expect("written");

    let read = read(&path.0);
    assert_eq!(read.models.len(), 1);
    let bounds = read.models[0].mesh.bounds().expect("corners");
    let size = bounds.max - bounds.min;
    assert!(
        size.distance(DVec3::new(1000.0, 2000.0, 3000.0)) < 0.001,
        "{size}"
    );
    assert!(volume(&read.models[0].mesh) > 0.0);
}

#[test]
fn a_modifier_part_is_left_out_and_the_name_comes_from_the_settings() {
    let path = Temp::new("modifier.3mf");
    let solid = box_object();
    let modifier = box_object().replace(r#"id="1""#, r#"id="2""#);
    let root = format!(
        r#"<model xmlns="{CORE}"><resources>{solid}{modifier}
<object id="3"><components><component objectid="1"/><component objectid="2" transform="1 0 0 0 1 0 0 0 1 5 0 0"/></components></object>
</resources><build><item objectid="3"/></build></model>"#
    );
    let settings = r#"<config><object id="3"><metadata key="name" value="Widget"/>
<part id="1" subtype="normal_part"><metadata key="name" value="Body"/></part>
<part id="2" subtype="modifier_part"><metadata key="name" value="Dense"/></part>
</object></config>"#;
    zip(
        &path.0,
        &[
            ("3D/3dmodel.model", &root),
            ("Metadata/model_settings.config", settings),
        ],
    );

    let read_3mf = read(&path.0);
    assert_eq!(read_3mf.not_read, [NotRead::OtherSettings]);
    assert_eq!(read_3mf.models[0].name, "Widget");
    assert_eq!(read_3mf.models[0].mesh.faces.len(), 12);
    assert_eq!(read_3mf.models[0].mesh.vertices.len(), 8);

    // PrusaSlicer's settings file: ranges of triangles, and the object's name.
    let path = Temp::new("modifier-prusa.3mf");
    let root = format!(
        r#"<model xmlns="{CORE}"><resources>{solid}</resources><build><item objectid="1"/></build></model>"#
    );
    let settings = r#"<config><object id="1"><metadata type="object" key="name" value="Widget"/>
<volume firstid="0" lastid="11"><metadata type="volume" key="volume_type" value="ModelPart"/></volume>
</object></config>"#;
    zip(
        &path.0,
        &[
            ("3D/3dmodel.model", &root),
            ("Metadata/Slic3r_PE_model.config", settings),
        ],
    );
    assert_eq!(read(&path.0).models[0].name, "Widget");

    // PrusaSlicer 3's settings file: the volumes of object 5 are its components 3 and 4, each
    // holding one mesh object.
    let path = Temp::new("modifier-prusa3.3mf");
    let root = format!(
        r#"<model xmlns="{CORE}"><resources>{solid}{modifier}
<object id="3"><components><component objectid="1"/></components></object>
<object id="4"><components><component objectid="2"/></components></object>
<object id="5"><components><component objectid="3"/><component objectid="4" transform="1 0 0 0 1 0 0 0 1 5 0 0"/></components></object>
</resources><build><item objectid="5"/></build></model>"#
    );
    let settings = r#"{"objects":[{"id":5,"volumes":[{"id":3,"type":"ModelPart"},{"id":4,"type":"NegativeVolume"}]}]}"#;
    zip(
        &path.0,
        &[
            ("3D/3dmodel.model", &root),
            ("Metadata/PrusaSlicer3_project.json", settings),
        ],
    );
    let read_json = read(&path.0);
    assert_eq!(read_json.not_read, [NotRead::CuttingParts(1)]);
    assert_eq!(read_json.models[0].mesh.faces.len(), 12);

    // An AMF volume, marked by its own metadata, over corners of its own.
    let path = Temp::new("modifier.amf");
    let mesh = cuboid(1.0);
    let corners: String = [0.0, 5.0]
        .iter()
        .flat_map(|shift| mesh.vertices.iter().map(move |v| (v.x + shift, v.y, v.z)))
        .map(|(x, y, z)| {
            format!("<vertex><coordinates><x>{x}</x><y>{y}</y><z>{z}</z></coordinates></vertex>")
        })
        .collect();
    let volume = |first: u32, kind: &str| {
        let triangles: String = mesh
            .faces
            .iter()
            .map(|face| {
                let [a, b, c] = face.map(|corner| corner + first);
                format!("<triangle><v1>{a}</v1><v2>{b}</v2><v3>{c}</v3></triangle>")
            })
            .collect();
        format!(
            r#"<volume><metadata type="slic3r.volume_type">{kind}</metadata>{triangles}</volume>"#
        )
    };
    let text = format!(
        r#"<amf><object id="1"><mesh><vertices>{corners}</vertices>{}{}</mesh></object></amf>"#,
        volume(8, "SupportBlocker"),
        volume(0, "ModelPart"),
    );
    fs::write(&path.0, text).expect("written");

    let read_amf = read(&path.0);
    assert_eq!(
        read_amf.not_read,
        [NotRead::OtherSettings, NotRead::Supports]
    );
    assert_eq!(read_amf.models[0].mesh.faces, mesh.faces);
    assert_eq!(read_amf.models[0].mesh.vertices, mesh.vertices);
}
