// SPDX-License-Identifier: GPL-3.0-only
//! Settings files: small JSON files of the program's own, in the per-user folders.
//!
//! A settings file is a JSON object with a `format` text, a `version` number and the fields of
//! its body. A file the program cannot use is left as it is for the rest of the run, so a
//! damaged file or one written by a newer version is never overwritten.

use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value as Json};

#[cfg(test)]
mod tests;

/// The largest settings file that is read, in bytes: 1 MiB.
pub(crate) const MAX_SETTINGS_BYTES: u64 = 1 << 20;

/// The version of every settings file whose layout has not changed: the newest this program reads
/// of it, and the one it writes.
pub(crate) const SETTINGS_VERSION: u32 = 1;

/// What reading a settings file gave.
#[derive(Debug)]
pub(crate) enum SettingsLoad<T> {
    /// There is no file.
    Missing,
    /// The file's body, as the caller's parser read it.
    Loaded(T),
    /// The file exists and cannot be used. It stays as it is.
    Unusable {
        /// What is wrong with the file, for the log.
        message: String,
    },
}

/// Why a settings file could not be written.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum SettingsError {
    /// The file system refused a step of the save.
    #[error("cannot write `{}`: {message}", path.display())]
    Io {
        /// The settings file.
        path: PathBuf,
        /// The file system's own error text.
        message: String,
    },
}

/// Writes `bytes` as the whole content of the file at `path`.
///
/// On unix the file is made with the mode 0600 (owner read and write), and the mode is set again
/// on the open file before the first byte is written, so a file that already exists with wider
/// access is narrowed before it holds any content. Elsewhere the file gets the access its folder
/// gives it; on Windows that folder is in the person's own profile.
fn write_owner_only(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(bytes)
}

/// One settings file: its path, its format tag, its newest version and whether it may be written.
#[derive(Debug)]
pub(crate) struct SettingsFile {
    /// Where the file is.
    path: PathBuf,
    /// The value of the file's `format` field.
    tag: &'static str,
    /// The newest version this program reads of the file, and the one it writes.
    version: u32,
    /// False once a load found a file it cannot use. Nothing sets it back to true.
    writable: bool,
}

impl SettingsFile {
    /// The settings file at `path` whose `format` field is `tag`. It reads the versions 1 to
    /// `version` and writes `version`.
    pub(crate) fn new(path: PathBuf, tag: &'static str, version: u32) -> SettingsFile {
        SettingsFile {
            path,
            tag,
            version,
            writable: true,
        }
    }

    /// Where the file is.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Whether `save` writes the file. It is false after a load found a file it cannot use.
    #[cfg(test)]
    pub(crate) fn is_writable(&self) -> bool {
        self.writable
    }

    /// Reads the file and gives its fields to `parse`.
    ///
    /// The file is unusable when it is larger than `MAX_SETTINGS_BYTES`, cannot be read, is not
    /// a JSON object, has a `format` other than the tag, has a `version` that is not a number
    /// from 1 to the file's own version, or is refused by `parse`. An unusable file makes this
    /// settings file not writable.
    pub(crate) fn load<T>(
        &mut self,
        parse: impl FnOnce(&Map<String, Json>) -> Result<T, String>,
    ) -> SettingsLoad<T> {
        match self.read(parse) {
            Ok(None) => SettingsLoad::Missing,
            Ok(Some(body)) => SettingsLoad::Loaded(body),
            Err(message) => {
                self.writable = false;
                tracing::warn!(path = %self.path.display(), reason = %message, "a settings file is left unused");
                SettingsLoad::Unusable { message }
            }
        }
    }

    /// The parsed body, `None` when there is no file, or what is wrong with the file.
    fn read<T>(
        &self,
        parse: impl FnOnce(&Map<String, Json>) -> Result<T, String>,
    ) -> Result<Option<T>, String> {
        let file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let too_large = || format!("the file is larger than {MAX_SETTINGS_BYTES} bytes");
        let size = file.metadata().map_err(|error| error.to_string())?.len();
        if size > MAX_SETTINGS_BYTES {
            return Err(too_large());
        }
        // The size is checked again on the bytes read, because the file can grow after the
        // metadata is read.
        let mut bytes = Vec::new();
        let mut limited = file.take(MAX_SETTINGS_BYTES + 1);
        let read = limited.read_to_end(&mut bytes);
        read.map_err(|error| error.to_string())?;
        if u64::try_from(bytes.len()).is_ok_and(|read| read > MAX_SETTINGS_BYTES) {
            return Err(too_large());
        }
        let json: Json = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
        let object = json.as_object().ok_or("the file is not a JSON object")?;
        if object.get("format").and_then(Json::as_str) != Some(self.tag) {
            return Err(format!("the `format` field is not `{}`", self.tag));
        }
        let version = object.get("version").and_then(Json::as_u64);
        if !version.is_some_and(|version| (1..=u64::from(self.version)).contains(&version)) {
            return Err(format!(
                "the `version` field is not a number from 1 to {}",
                self.version
            ));
        }
        parse(object).map(Some)
    }

    /// Writes the file: the `format` and `version` fields and the fields of `body`,
    /// pretty-printed. Returns `Ok(false)`, and writes nothing, when the file is not writable.
    ///
    /// The parent folders are created. The bytes go to `<file name>.tmp` beside the file, then
    /// a rename moves it over the file, so the file is never half written. On macOS and Linux
    /// the written file is readable and writable by its owner only (see `write_owner_only`).
    pub(crate) fn save(&self, body: Map<String, Json>) -> Result<bool, SettingsError> {
        if !self.writable {
            return Ok(false);
        }
        let io_error = |message: String| SettingsError::Io {
            path: self.path.clone(),
            message,
        };
        let mut object = body;
        object.insert("format".to_owned(), Json::from(self.tag));
        object.insert("version".to_owned(), Json::from(self.version));
        let bytes = serde_json::to_vec_pretty(&Json::Object(object));
        let bytes = bytes.map_err(|error| io_error(error.to_string()))?;
        let name = self.path.file_name();
        let name = name.ok_or_else(|| io_error("the path has no file name".to_owned()))?;
        let mut temporary_name = name.to_owned();
        temporary_name.push(".tmp");
        let temporary = self.path.with_file_name(temporary_name);
        let write = || {
            if let Some(parent) = self.path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            write_owner_only(&temporary, &bytes)?;
            std::fs::rename(&temporary, &self.path)
        };
        write().map_err(|error| io_error(error.to_string()))?;
        Ok(true)
    }
}
