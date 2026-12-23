// SPDX-License-Identifier: AGPL-3.0-only
//! Helpers the tests of this crate share.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use vulcan_cmd::{CommandDef, CommandId, KeyChord, Mod, Registrar, Registry, RegistryError};
use vulcan_graph::{
    ChoiceOption, ParamDef, ParamGroup, ParamName, ParamSchema, ParamType, QualifiedName,
};

use crate::Strings;

/// Strings over a registry with no mods.
pub(crate) fn strings() -> Strings {
    let registry = Registry::from_mods([]).expect("an empty registry builds");
    Strings::new(Arc::new(registry))
}

/// A scratch folder that moves itself to the recycle bin when it is dropped.
pub(crate) struct ScratchDir(PathBuf);

impl std::ops::Deref for ScratchDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        vulcan_cmd::recycle(&self.0);
    }
}

/// A fresh, empty folder under the workspace's `temp` folder, for a test that writes files.
pub(crate) fn scratch_dir() -> ScratchDir {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let temp = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("temp");
    std::fs::create_dir_all(&temp).unwrap();
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = temp.join(format!("vulcan-ui-{}-{n}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    ScratchDir(dir)
}

/// A mod in namespace `say` with one command, `say.word`, bound to `Mod+S`, that chooses between
/// the options `loud` and `soft`.
pub(crate) struct Say;

impl Mod for Say {
    fn namespace(&self) -> &str {
        "say"
    }

    fn register(&self, registrar: &mut Registrar<'_>) -> Result<(), RegistryError> {
        let option = |id: &str, label: &str| ChoiceOption {
            id: id.to_owned(),
            label: label.to_owned(),
        };
        let params = ParamSchema::new(vec![ParamDef {
            name: ParamName::new("how").unwrap(),
            help: String::new(),
            label: "How".to_owned(),
            ty: ParamType::Choice {
                options: vec![option("loud", "Loudly"), option("soft", "Softly")],
            },
            default: None,
        }])
        .and_then(|schema| {
            schema.with_groups(vec![ParamGroup {
                id: QualifiedName::parse("say.how").unwrap(),
                label: "How".to_owned(),
                params: vec![ParamName::new("how").unwrap()],
            }])
        })
        .unwrap();
        let id = CommandId::parse("say.word").unwrap();
        let command = CommandDef::new(id, "Say", |_context, _params| Ok(()))
            .with_shortcut(KeyChord::parse("Mod+S").unwrap());
        registrar.command(command.with_params(params))
    }
}

/// The registry of the mod `Say`.
pub(crate) fn say_registry() -> Arc<Registry> {
    Arc::new(Registry::from_mods([&Say as &dyn Mod]).expect("the registry builds"))
}
