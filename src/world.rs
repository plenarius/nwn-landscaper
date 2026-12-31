// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A module's world graph (docs/DESIGN-world.md): its areas, every way between them, what is broken, and where the areas lie beside
//! each other. The module's files say what exists ([`nwn_bake::module_info`]); the world file says where it is ([`file`]) and what
//! only scripts make; the layout works out the rest ([`layout`]). Nothing here writes the module.

mod file;
mod graph;
mod layout;
mod read;

pub use read::{answer, modules, run};
