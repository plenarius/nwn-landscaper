// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! A module's world graph (docs/DESIGN-world.md): its areas, every way between them, what is broken, and where the areas lie beside
//! each other. The module's files say what exists ([`nwn_bake::module_info`]); the world file says where it is ([`file`]) and what
//! only scripts make; the layout works out the rest ([`layout`]), and [`pictures()`] draws them. An exit can be led elsewhere
//! ([`exits`], [`landing`]): that waits in the world file, and goes into the builder's own copies ([`copy`]). So does a new
//! ship or portal route ([`routes`], [`folk`], [`talk`]). Nothing here writes the module: [`write`] makes a copy of it, and [`make()`] one with the builder's areas in it too.

mod copy;
mod exits;
mod file;
mod folk;
mod graph;
mod landing;
mod layout;
mod make;
mod pictures;
mod read;
mod routes;
mod spots;
mod talk;
mod write;

pub use copy::{Book, fit, original};
pub use file::{Stale, World};
pub use make::{contents, make, zip};
pub use pictures::pictures;
pub use read::{Module, answer, copy_of, crew, lead, looks, module_file, modules, route, run, spots};
