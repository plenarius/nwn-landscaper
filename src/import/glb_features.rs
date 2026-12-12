// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The features a diorama shows (roads, lakes, rivers, tree patches, buildings), found from its top surface and colour groups.
//! A placeholder with no features until the features step lands (docs/DESIGN-glb-import.md, build step 3).

use serde::Serialize;

use super::glb::{GroupRoles, Groups, TopSurface};

/// The features file (`<name>.features.json`), format 1.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Features {
    /// The file's format: 1.
    pub format: u32,
    /// Roads.
    pub roads: Vec<serde_json::Value>,
    /// Lakes.
    pub lakes: Vec<serde_json::Value>,
    /// Rivers.
    pub rivers: Vec<serde_json::Value>,
    /// Tree patches.
    pub trees: Vec<serde_json::Value>,
    /// Buildings.
    pub buildings: Vec<serde_json::Value>,
}

/// The features of `top`: none yet.
pub fn features(_top: &TopSurface, _groups: &Groups, _roles: &GroupRoles) -> Features {
    Features { format: 1, ..Features::default() }
}
