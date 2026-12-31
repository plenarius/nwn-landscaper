// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A module's world graph (docs/DESIGN-world.md): its areas, every way between them, what is broken, and where the areas lie beside
//! each other. The module's files say what exists ([`nwn_bake::module_info`]); the world file says where it is ([`file`]) and what
//! only scripts make; the layout works out the rest ([`layout`]), and [`pictures()`] draws them. Nothing here writes the module.

mod file;
mod graph;
mod layout;
mod pictures;
mod read;

pub use file::{Stale, World};
pub use pictures::pictures;
pub use read::{Module, answer, module_file, modules, run};
