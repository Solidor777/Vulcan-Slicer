// SPDX-License-Identifier: GPL-3.0-only
//! The ids of registered things: commands and panels.
//!
//! Each id is a qualified name, `namespace.local`, whose namespace is the registering mod's. The
//! two types are distinct so an id of one registry cannot be passed where another is expected.

use std::fmt;

use vulcan_graph::{NameError, Namespace, QualifiedName};

/// Defines one id type over a qualified name. `$what` names the thing in the doc comments and
/// `$sample` is an id of that kind.
macro_rules! registry_id {
    ($name:ident, $what:literal, $sample:literal) => {
        #[doc = concat!("The id of a registered ", $what, ", such as `", $sample, "`.")]
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(QualifiedName);

        impl $name {
            #[doc = concat!("Parses the id of a ", $what, " from `namespace.local`.")]
            pub fn parse(text: &str) -> Result<$name, NameError> {
                QualifiedName::parse(text).map($name)
            }

            /// The id as a qualified name.
            pub fn name(&self) -> &QualifiedName {
                &self.0
            }

            #[doc = concat!("The namespace of the mod that registers the ", $what, ".")]
            pub fn namespace(&self) -> &Namespace {
                self.0.namespace()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

registry_id!(CommandId, "command", "file.save");
registry_id!(PanelId, "panel", "view.scene");
