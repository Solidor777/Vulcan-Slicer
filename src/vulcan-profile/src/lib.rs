// SPDX-License-Identifier: AGPL-3.0-only
//! The profiles of machines, resins, support types and rule lists.

mod built_in;
mod fields;
mod library;
mod machines;
mod profile;
mod start_values;
pub mod support;
mod values;

pub use built_in::photon_p1_max;
pub use fields::{Field, Group, Kind, fields};
pub use library::Library;
pub use machines::{file_endings, maker};
pub use profile::Profile;
pub use start_values::start_values;
pub use values::MachineValues;

/// Why a profile cannot be read, changed or written.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ProfileError {
    /// The file is of a newer version.
    #[error("This profile was made by a newer version of Vulcan Slicer.")]
    Newer,
    /// One setting holds or was given a value it cannot take.
    #[error("{label} {reason}.")]
    Field {
        /// The setting's label.
        label: String,
        /// What is wrong, to follow the label.
        reason: String,
    },
    /// The file is not a profile of the kind expected.
    #[error("This file is not a Vulcan Slicer profile.")]
    NotAProfile,
    /// The profile comes with the program and stays as it is.
    #[error("A built-in profile cannot be changed.")]
    BuiltIn,
    /// Another profile has the name.
    #[error("There is already a profile called {name}.")]
    NameTaken {
        /// The name asked for.
        name: String,
    },
    /// The profile or its file is not there to be used.
    #[error("The profile could not be used: {reason}.")]
    Io {
        /// What failed.
        reason: String,
    },
}
