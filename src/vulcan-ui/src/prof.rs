// SPDX-License-Identifier: GPL-3.0-only
//! The interface crate's timer groups.

vulcan_prof::group!(pub(crate) UI, "ui");

#[cfg(feature = "profile")]
vulcan_prof::group!(pub(crate) TOOLKIT, "toolkit");
