// SPDX-License-Identifier: AGPL-3.0-only
//! What the XML readers of the model formats share.

use quick_xml::XmlVersion;
use quick_xml::events::BytesStart;

/// The value of the attribute `name` of `element`.
pub(crate) fn attribute(element: &BytesStart<'_>, name: &str) -> Result<Option<String>, String> {
    element
        .try_get_attribute(name)
        .map_err(|error| error.to_string())?
        .map(|attribute| {
            attribute
                .normalized_value(XmlVersion::Implicit1_0)
                .map(std::borrow::Cow::into_owned)
                .map_err(|error| error.to_string())
        })
        .transpose()
}
