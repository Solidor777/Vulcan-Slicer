// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of the folder of profiles.

use std::fs;
use std::path::PathBuf;

use vulcan_graph::{ParamName, Unit, Value};

use crate::{Kind, Library, Profile, ProfileError};

/// A folder of one test, moved to the recycle bin when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Scratch {
        let folder =
            std::env::temp_dir().join(format!("vulcan-profile-{test}-{}", std::process::id()));
        fs::create_dir_all(&folder).expect("a scratch folder");
        Scratch(folder)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        vulcan_io::recycle(&self.0).expect("the scratch folder goes to the recycle bin");
    }
}

#[test]
fn change_revert_export_import_gives_the_same_file() {
    let scratch = Scratch::new("export");
    let exposure = ParamName::new("exposure").unwrap();
    let seconds = |value| Value::Number {
        value,
        unit: Unit::Second,
    };
    let mut library = Library::open(&scratch.0.join("first"));
    let mut resin = Profile::new(Kind::Resin, "Grey 0.05");
    resin.set(&exposure, seconds(2.4)).unwrap();
    library.save(resin.clone()).unwrap();
    let before = scratch.0.join("before.json");
    library.export(Kind::Resin, "Grey 0.05", &before).unwrap();

    resin.set(&exposure, seconds(2.6)).unwrap();
    library.save(resin.clone()).unwrap();
    resin.set(&exposure, seconds(2.4)).unwrap();
    library.save(resin).unwrap();
    let reverted = scratch.0.join("reverted.json");
    library.export(Kind::Resin, "Grey 0.05", &reverted).unwrap();

    let mut other = Library::open(&scratch.0.join("second"));
    let name = other.import(&reverted).unwrap();
    let after = scratch.0.join("after.json");
    other.export(Kind::Resin, &name, &after).unwrap();

    assert_eq!(fs::read(&before).unwrap(), fs::read(&after).unwrap());
}

#[test]
fn the_built_in_machine_cannot_be_overwritten() {
    let scratch = Scratch::new("built-in");
    let mut library = Library::open(&scratch.0);
    let built_in = library.all(Kind::Machine)[0].clone();

    assert_eq!(library.save(built_in.clone()), Err(ProfileError::BuiltIn));
    assert_eq!(
        library.delete(Kind::Machine, &built_in.name),
        Err(ProfileError::BuiltIn)
    );
    assert!(!scratch.0.join("machines").exists());
}

#[test]
fn a_built_in_type_is_not_overwritten() {
    let scratch = Scratch::new("built-in-type");
    let mut library = Library::open(&scratch.0);
    let light = library
        .get(Kind::SupportType, "Light")
        .expect("a built-in type")
        .clone();

    assert_eq!(library.save(light), Err(ProfileError::BuiltIn));
    assert!(!scratch.0.join("support-types").exists());
}
