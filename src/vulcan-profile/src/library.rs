// SPDX-License-Identifier: AGPL-3.0-only
//! The saved profiles of a folder, beside the built-in ones.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use vulcan_graph::{ParamName, Value};
use vulcan_io::write_beside;

use crate::{Kind, Profile, ProfileError, built_in};

#[cfg(test)]
mod tests;

/// The file of the folder that names the machine a person picked last.
const PICKED_MACHINE: &str = "last-machine.txt";
/// The file of the folder that names the resin a person picked last.
const PICKED_RESIN: &str = "last-resin.txt";

/// The profiles a person can pick, each saved one in a file of its own.
#[derive(Debug)]
pub struct Library {
    /// The folder that holds one folder of profiles for each kind.
    folder: PathBuf,
    /// The profiles of each kind, by kind: the built-in ones first, then by name.
    profiles: [Vec<Profile>; Kind::ALL.len()],
    /// How many profiles of each kind come with the program.
    built_ins: [usize; Kind::ALL.len()],
    /// The file of each saved profile.
    files: BTreeMap<(Kind, String), PathBuf>,
    /// The name of the machine picked last.
    picked_machine: Option<String>,
    /// The name of the resin picked last.
    picked_resin: Option<String>,
    /// The files that could not be taken, by path.
    faults: Vec<(String, ProfileError)>,
}

impl Library {
    /// Reads the profiles of `folder/machines`, `folder/resins`, `folder/support-types` and
    /// `folder/support-rules`. A file that cannot be taken is listed in [`Library::faults`]; a
    /// folder that does not exist holds no profiles.
    pub fn open(folder: &Path) -> Library {
        let profiles = Kind::ALL.map(built_in::profiles);
        let mut library = Library {
            folder: folder.to_owned(),
            built_ins: profiles.each_ref().map(Vec::len),
            profiles,
            files: BTreeMap::new(),
            picked_machine: None,
            picked_resin: None,
            faults: Vec::new(),
        };
        for kind in Kind::ALL {
            library.read_folder(kind);
        }
        library.picked_machine = library.read_picked(PICKED_MACHINE);
        library.picked_resin = library.read_picked(PICKED_RESIN);
        library
    }

    /// The machine picked last. None before one was picked, and when the library no longer has
    /// it.
    pub fn picked_machine(&self) -> Option<&Profile> {
        self.get(Kind::Machine, self.picked_machine.as_deref()?)
    }

    /// Keeps `name` as the machine picked last.
    pub fn pick_machine(&mut self, name: &str) -> Result<(), ProfileError> {
        self.write_picked(PICKED_MACHINE, name)?;
        self.picked_machine = Some(name.to_owned());
        Ok(())
    }

    /// The resin picked last. None before one was picked, and when the library no longer has it.
    pub fn picked_resin(&self) -> Option<Profile> {
        self.get(Kind::Resin, self.picked_resin.as_deref()?)
            .cloned()
    }

    /// Keeps `name` as the resin picked last.
    pub fn pick_resin(&mut self, name: &str) -> Result<(), ProfileError> {
        self.write_picked(PICKED_RESIN, name)?;
        self.picked_resin = Some(name.to_owned());
        Ok(())
    }

    /// Every profile of `kind`.
    pub fn all(&self, kind: Kind) -> &[Profile] {
        &self.profiles[kind as usize]
    }

    /// The profile of `kind` called `name`.
    pub fn get(&self, kind: Kind, name: &str) -> Option<&Profile> {
        self.all(kind).iter().find(|profile| profile.name == name)
    }

    /// The files that could not be taken when the library was opened, and why.
    pub fn faults(&self) -> &[(String, ProfileError)] {
        &self.faults
    }

    /// Whether the profile comes with the program.
    pub fn is_built_in(&self, kind: Kind, name: &str) -> bool {
        self.all(kind)[..self.built_ins[kind as usize]]
            .iter()
            .any(|profile| profile.name == name)
    }

    /// `wanted`, or `wanted` with the first number from 2 that no profile of `kind` has.
    pub fn free_name(&self, kind: Kind, wanted: &str) -> String {
        let mut name = wanted.to_owned();
        let mut number = 2;
        while self.get(kind, &name).is_some() {
            name = format!("{wanted} {number}");
            number += 1;
        }
        name
    }

    /// Writes `profile` to its file, replacing the saved profile of the same name.
    pub fn save(&mut self, profile: Profile) -> Result<(), ProfileError> {
        let key = (profile.kind, profile.name.clone());
        if self.is_built_in(key.0, &key.1) {
            return Err(ProfileError::BuiltIn);
        }
        let path = match self.files.get(&key) {
            Some(path) => path.clone(),
            None => self.new_file(key.0, &key.1)?,
        };
        write(&path, &profile.to_text())?;
        self.files.insert(key, path);
        self.put(profile);
        Ok(())
    }

    /// Gives a saved profile another name, and its file the name that goes with it. The resins
    /// made for a renamed machine take its new name. Returns the file of the old name, which the
    /// caller moves to the recycle bin, as [`Library::delete`] does.
    pub fn rename(
        &mut self,
        kind: Kind,
        from: &str,
        to: &str,
    ) -> Result<Option<PathBuf>, ProfileError> {
        let mut profile = self.saved(kind, from)?.clone();
        if from == to {
            return Ok(None);
        }
        if self.get(kind, to).is_some() {
            return Err(ProfileError::NameTaken {
                name: to.to_owned(),
            });
        }
        profile.name = to.to_owned();
        let path = self.new_file(kind, to)?;
        write(&path, &profile.to_text())?;
        self.files.insert((kind, to.to_owned()), path);
        self.put(profile);
        let old = self.delete(kind, from)?;
        if kind == Kind::Machine && self.picked_machine.as_deref() == Some(from) {
            self.pick_machine(to)?;
        }
        if kind == Kind::Resin && self.picked_resin.as_deref() == Some(from) {
            self.pick_resin(to)?;
        }
        if kind == Kind::Machine {
            let setting = ParamName::new("machine").expect("a built-in name is valid");
            let before = Value::Text(from.to_owned());
            let made: Vec<Profile> = self
                .all(Kind::Resin)
                .iter()
                .filter(|resin| resin.values.get(&setting) == Some(&before))
                .cloned()
                .collect();
            for mut resin in made {
                resin
                    .values
                    .insert(setting.clone(), Value::Text(to.to_owned()));
                self.save(resin)?;
            }
        }
        Ok(old)
    }

    /// Takes a saved profile out of the library and returns its file. The caller moves the file
    /// to the recycle bin, which is slow and so is done without the library locked.
    pub fn delete(&mut self, kind: Kind, name: &str) -> Result<Option<PathBuf>, ProfileError> {
        self.saved(kind, name)?;
        let file = self.files.remove(&(kind, name.to_owned()));
        self.list(kind).retain(|profile| profile.name != name);
        Ok(file)
    }

    /// Saves the profile in `file` under its name, numbered when that is taken, and returns the
    /// name it got.
    pub fn import(&mut self, file: &Path) -> Result<String, ProfileError> {
        let mut profile = read(file)?;
        profile.name = self.free_name(profile.kind, &profile.name);
        let name = profile.name.clone();
        self.save(profile)?;
        Ok(name)
    }

    /// Writes the file of a profile to `to`.
    pub fn export(&self, kind: Kind, name: &str, to: &Path) -> Result<(), ProfileError> {
        let profile = self.get(kind, name).ok_or_else(|| unknown(name))?;
        write(to, &profile.to_text())
    }

    /// The profile called `name`, when it is one that can be changed.
    fn saved(&self, kind: Kind, name: &str) -> Result<&Profile, ProfileError> {
        if self.is_built_in(kind, name) {
            return Err(ProfileError::BuiltIn);
        }
        self.get(kind, name).ok_or_else(|| unknown(name))
    }

    /// The name that the file `file` of the folder holds; none while there is no such file.
    fn read_picked(&mut self, file: &str) -> Option<String> {
        let path = self.folder.join(file);
        match fs::read_to_string(&path) {
            Ok(name) => return Some(name),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => self
                .faults
                .push((path.display().to_string(), failed(error))),
        }
        None
    }

    /// Writes `name` to the file `file` of the folder.
    fn write_picked(&self, file: &str, name: &str) -> Result<(), ProfileError> {
        fs::create_dir_all(&self.folder).map_err(failed)?;
        write(&self.folder.join(file), name)
    }

    fn list(&mut self, kind: Kind) -> &mut Vec<Profile> {
        &mut self.profiles[kind as usize]
    }

    /// Adds `profile` to its list, in place of the one with its name.
    fn put(&mut self, profile: Profile) {
        let built_in = self.built_ins[profile.kind as usize];
        let list = self.list(profile.kind);
        match list.iter().position(|known| known.name == profile.name) {
            Some(index) => list[index] = profile,
            None => {
                let index =
                    built_in + list[built_in..].partition_point(|known| known.name < profile.name);
                list.insert(index, profile);
            }
        }
    }

    fn folder_of(&self, kind: Kind) -> PathBuf {
        self.folder.join(match kind {
            Kind::Machine => "machines",
            Kind::Resin => "resins",
            Kind::SupportType => "support-types",
            Kind::SupportRules => "support-rules",
        })
    }

    /// A path no file has yet, named after the profile, in a folder that exists.
    fn new_file(&self, kind: Kind, name: &str) -> Result<PathBuf, ProfileError> {
        let folder = self.folder_of(kind);
        fs::create_dir_all(&folder).map_err(failed)?;
        let replaced: String = name
            .chars()
            .map(|c| match c {
                '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '-',
                c if c.is_control() => '-',
                c => c,
            })
            .collect();
        let mut path = folder.join(format!("{replaced}.json"));
        let mut number = 2;
        while path.exists() {
            path = folder.join(format!("{replaced} {number}.json"));
            number += 1;
        }
        Ok(path)
    }

    /// Takes every profile file of the folder of `kind`, in the order of the file names.
    fn read_folder(&mut self, kind: Kind) {
        let folder = self.folder_of(kind);
        let listed = fs::read_dir(&folder)
            .and_then(|entries| entries.map(|entry| Ok(entry?.path())).collect());
        let mut paths: Vec<PathBuf> = match listed {
            Ok(paths) => paths,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return,
            Err(error) => {
                self.faults
                    .push((folder.display().to_string(), failed(error)));
                return;
            }
        };
        paths.retain(|path| path.extension().is_some_and(|end| end == "json"));
        paths.sort();
        for path in paths {
            let taken = read(&path).and_then(|profile| {
                if profile.kind != kind {
                    return Err(ProfileError::NotAProfile);
                }
                if self.is_built_in(kind, &profile.name) {
                    return Err(ProfileError::BuiltIn);
                }
                if self.get(kind, &profile.name).is_some() {
                    return Err(ProfileError::NameTaken { name: profile.name });
                }
                Ok(profile)
            });
            match taken {
                Ok(profile) => {
                    self.files.insert((kind, profile.name.clone()), path);
                    self.put(profile);
                }
                Err(error) => self.faults.push((path.display().to_string(), error)),
            }
        }
    }
}

fn read(path: &Path) -> Result<Profile, ProfileError> {
    Profile::from_text(&fs::read_to_string(path).map_err(failed)?)
}

fn write(path: &Path, text: &str) -> Result<(), ProfileError> {
    write_beside(path, failed, |out| {
        out.write_all(text.as_bytes()).map_err(failed)
    })
}

fn failed(error: io::Error) -> ProfileError {
    ProfileError::Io {
        reason: error.to_string(),
    }
}

fn unknown(name: &str) -> ProfileError {
    ProfileError::Io {
        reason: format!("no profile is called {name}"),
    }
}
