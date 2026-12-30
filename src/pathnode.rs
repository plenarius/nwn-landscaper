// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! Choosing a tile's PathNode from its walkmesh.
//!
//! The game server's tile-to-tile planner does not read walkmeshes: it uses a built-in layout per PathNode letter and orientation
//! (measured on a real game install into src/pathnodes.json). Each layout splits the tile into nodes, each reaching some of 20 points
//! on the tile's edges (1, 2.5, 5, 7.5 and 9 m along each side). A tile must get a layout whose nodes only join edge points its
//! walkmesh joins, or creatures are sent along routes they cannot walk.

use std::collections::HashMap;

/// Tile coordinates 0..10, x east, y north.
pub type Pt = (f32, f32);

/// A path node layout the generator may give a tile: its letter and orientation, and where its nodes and exits are.
#[derive(Debug, Clone)]
pub struct Layout {
    /// The path node letter the `.set` gives a tile with this layout.
    pub letter: char,
    /// Its orientation, in quarter turns.
    pub orientation: u8,
    /// Each node's exit points.
    pub nodes: Vec<Vec<Pt>>,
    /// Each node's position (same order as `nodes`).
    pub positions: Vec<Pt>,
}

/// One letter and orientation's table in src/pathnodes.json, as measured on the game server, in the canonical frame: its
/// nodes, its exit points on the tile's edges, and the node that owns each exit.
pub struct Measured {
    /// The path node letter.
    pub letter: char,
    /// The orientation, in quarter turns.
    pub orientation: u8,
    /// Each region's node point.
    pub nodes: Vec<Pt>,
    /// The exit points on the tile's edges.
    pub exits: Vec<Pt>,
    /// The node each exit belongs to.
    pub exit_node: Vec<usize>,
}

/// Every table of src/pathnodes.json, in the order of their keys (`<letter><orientation>`); read once.
pub fn measured() -> &'static [Measured] {
    #[derive(serde::Deserialize)]
    struct Entry {
        nodes: Vec<[f64; 2]>,
        exits: Vec<[f64; 2]>,
        exit_node: Vec<usize>,
    }
    static TABLES: std::sync::OnceLock<Vec<Measured>> = std::sync::OnceLock::new();
    TABLES.get_or_init(|| {
        let json: std::collections::BTreeMap<String, Entry> =
            serde_json::from_str(include_str!("pathnodes.json")).expect("pathnodes.json holds the measured tables");
        let pts = |v: Vec<[f64; 2]>| v.into_iter().map(|[x, y]| (x as f32, y as f32)).collect();
        json.into_iter()
            .map(|(key, e)| Measured {
                letter: key.chars().next().expect("a table's key starts with its letter"),
                orientation: key[1..].parse().expect("a table's key ends with its orientation"),
                nodes: pts(e.nodes),
                exits: pts(e.exits),
                exit_node: e.exit_node,
            })
            .collect()
    })
}

/// Each letter and orientation's layout (the nodes that own an exit), sorted by letter and orientation; made once.
pub fn layouts() -> &'static [Layout] {
    static LAYOUTS: std::sync::OnceLock<Vec<Layout>> = std::sync::OnceLock::new();
    LAYOUTS.get_or_init(|| {
        let mut out: Vec<Layout> = measured()
            .iter()
            .map(|m| {
                let mut nodes = vec![Vec::new(); m.nodes.len()];
                for (&p, &o) in m.exits.iter().zip(&m.exit_node) {
                    nodes[o].push(p);
                }
                let (mut kept, mut positions) = (Vec::new(), Vec::new());
                for (n, &p) in nodes.into_iter().zip(&m.nodes) {
                    if !n.is_empty() {
                        kept.push(n);
                        positions.push(p);
                    }
                }
                Layout { letter: m.letter, orientation: m.orientation, nodes: kept, positions }
            })
            .collect();
        out.sort_by_key(|l| (l.letter, l.orientation));
        out
    })
}

/// Every edge point any layout uses.
pub fn edge_points(layouts: &[Layout]) -> Vec<Pt> {
    let mut pts: Vec<Pt> = layouts.iter().flat_map(|l| l.nodes.iter().flatten().copied()).collect();
    pts.sort_by(|a, b| a.partial_cmp(b).expect("layout points are measured numbers, never NaN"));
    pts.dedup();
    pts
}

fn key(p: Pt) -> (i32, i32) {
    ((p.0 * 100.0).round() as i32, (p.1 * 100.0).round() as i32)
}

/// Which walkable region of a tile each edge point lies in. `verts` are in
/// tile coordinates (0..10); `faces` carry whether they are walkable.
pub struct Regions {
    at: HashMap<(i32, i32), Option<usize>>,
    /// Each walkable face's region (None for non-walkable faces).
    face_region: Vec<Option<usize>>,
    verts: Vec<[f32; 3]>,
    faces: Vec<([u32; 3], bool)>,
    /// The layouts a tile no layout fits may take instead (see [`serve_lone_regions`]), by letter and orientation.
    lone: Option<Vec<(char, u8)>>,
    /// A tile whose layout is given ([`Regions::fix`]): an original tile an import keeps.
    fixed: bool,
    /// The layout to take among equals ([`Regions::prefer`]).
    preferred: Option<(char, u8)>,
    /// Regions a node must own where any allowed layout gives them one ([`Regions::keep`]).
    kept: Vec<usize>,
}

impl Regions {
    /// The regions of a tile's walkmesh, and which one each of `points` is in; a point near an edge snaps up to 1.25 m in, to the
    /// ground the engine would cross to.
    pub fn new(verts: &[[f32; 3]], faces: &[([u32; 3], bool)], points: &[Pt]) -> Regions {
        Regions::with_snap(verts, faces, points, &[0.3, 0.75, 1.25])
    }

    /// As `new`, for our own generated tiles: an exit only counts where the ground right at the edge (0.3 m in) is walkable, since the
    /// engine has to cross the edge there; it still snaps along the edge.
    pub fn strict(verts: &[[f32; 3]], faces: &[([u32; 3], bool)], points: &[Pt]) -> Regions {
        Regions::with_snap(verts, faces, points, &[0.3])
    }

    fn with_snap(verts: &[[f32; 3]], faces: &[([u32; 3], bool)], points: &[Pt], depths: &[f32]) -> Regions {
        // Faces meet where they share an edge (by position, so duplicated vertices still join).
        let pos = |i: u32| {
            let v = verts[i as usize];
            ((v[0] * 1000.0).round() as i64, (v[1] * 1000.0).round() as i64, (v[2] * 1000.0).round() as i64)
        };
        let mut parent: Vec<usize> = (0..faces.len()).collect();
        fn find(p: &mut [usize], mut i: usize) -> usize {
            while p[i] != i {
                p[i] = p[p[i]];
                i = p[i];
            }
            i
        }
        let mut edges: HashMap<_, usize> = HashMap::new();
        for (fi, (f, walk)) in faces.iter().enumerate() {
            if !walk {
                continue;
            }
            for k in 0..3 {
                let (a, b) = (pos(f[k]), pos(f[(k + 1) % 3]));
                let e = if a < b { (a, b) } else { (b, a) };
                if let Some(&other) = edges.get(&e) {
                    let (ra, rb) = (find(&mut parent, fi), find(&mut parent, other));
                    parent[ra] = rb;
                } else {
                    edges.insert(e, fi);
                }
            }
        }
        let mut at = HashMap::new();
        for &p in points {
            // Inside the edge (at `depths`); the engine snaps an exit to the nearest
            // walkable ground, so look a little along and into the tile.
            let horizontal = p.1 <= 0.0 || p.1 >= 10.0;
            let inward = if p.0 <= 0.0 || p.1 <= 0.0 { 1.0 } else { -1.0 };
            let mut region = None;
            'search: for &depth in depths {
                for along in [0.0f32, 0.5, -0.5, 1.0, -1.0] {
                    let q = if horizontal { (p.0 + along, p.1 + inward * depth) } else { (p.0 + inward * depth, p.1 + along) };
                    for (fi, (f, walk)) in faces.iter().enumerate() {
                        if *walk && contains(verts, f, q) {
                            region = Some(find(&mut parent, fi));
                            break 'search;
                        }
                    }
                }
            }
            at.insert(key(p), region);
        }
        let face_region = (0..faces.len()).map(|i| faces[i].1.then(|| find(&mut parent, i))).collect();
        Regions {
            at,
            face_region,
            verts: verts.to_vec(),
            faces: faces.to_vec(),
            lone: None,
            fixed: false,
            preferred: None,
            kept: Vec::new(),
        }
    }

    /// Walkable faces in regions that touch the tile border but belong to no
    /// node of `l`: crossings there go nowhere the engine knows about.
    pub fn unowned_border_faces(&self, l: &Layout) -> Vec<usize> {
        let owned: Vec<Option<usize>> = l.nodes.iter().map(|n| self.region(n[0])).collect();
        let on_border = |v: [f32; 3]| v[0] <= 1e-3 || v[0] >= 10.0 - 1e-3 || v[1] <= 1e-3 || v[1] >= 10.0 - 1e-3;
        let touching: std::collections::HashSet<usize> = self
            .faces
            .iter()
            .enumerate()
            .filter(|(i, (f, _))| self.face_region[*i].is_some() && f.iter().any(|&v| on_border(self.verts[v as usize])))
            .filter_map(|(i, _)| self.face_region[i])
            .collect();
        (0..self.faces.len())
            .filter(|&i| matches!(self.face_region[i], Some(r) if touching.contains(&r) && !owned.contains(&Some(r))))
            .collect()
    }

    /// Face `i`'s region; None when it isn't walkable.
    pub fn face_region(&self, i: usize) -> Option<usize> {
        self.face_region[i]
    }

    /// The region of the walkable face under a point, as the engine's FindTriangle finds it (walkable faces only).
    pub fn region_at(&self, p: Pt) -> Option<usize> {
        self.faces.iter().enumerate().find(|(_, (f, w))| *w && contains(&self.verts, f, p)).and_then(|(i, _)| self.face_region[i])
    }

    /// The region point `p` (one of those given to [`Regions::new`]) is in; None when on no walkable ground.
    pub fn region(&self, p: Pt) -> Option<usize> {
        self.at.get(&key(p)).copied().flatten()
    }

    /// Whether the layout fits: every node joins only points of one region, and no two nodes share a region (the engine maps each node
    /// to its own region of the walkmesh, and crashes in FindClosestRegion otherwise).
    /// Gives the tile one layout, whatever its walkmesh: an original tile kept as it was has its own tileset's.
    pub fn fix(&mut self, letter: char, orientation: u8) {
        self.lone = Some(vec![(letter, orientation)]);
        self.fixed = true;
    }

    /// The layout to take when others score no better: a rebuilt tile's original one, whose exits its kept neighbours' meet.
    pub fn prefer(&mut self, letter: char, orientation: u8) {
        self.preferred = Some((letter, orientation));
    }

    /// Keeps the region under `p` (tile coordinates): among the layouts that fit, only those with a node in it, where any has one. For
    /// an entrance's door: a cave at a cliff's foot leaves its ground and the top beside it few edge points, often only a one-exit
    /// layout fits each, and the top's took the cave's ground away.
    pub fn keep(&mut self, p: Pt) {
        if let Some(r) = self.region_at(p)
            && !self.kept.contains(&r)
        {
            self.kept.push(r);
        }
    }

    /// Whether layout `l` gives every kept region a node.
    fn keeps(&self, l: &Layout) -> bool {
        self.kept.iter().all(|&r| l.nodes.iter().any(|n| self.region(n[0]) == Some(r)))
    }

    /// Gives each edge point on no walkable ground the region the engine would cross into instead: the nearest walkable point 1, 2
    /// or 4 m along the edge (as [`crossing_candidates`] tries them). For a tile a bridge's deck runs through, whose deck meets
    /// the edge away from the exits' fixed points: else no layout with an exit there fits it, and the deck leads nowhere.
    pub fn cross_to_nearest(&mut self) {
        let keys: Vec<(i32, i32)> = self.at.iter().filter(|(_, r)| r.is_none()).map(|(k, _)| *k).collect();
        for k in keys {
            let p: Pt = (k.0 as f32 / 100.0, k.1 as f32 / 100.0);
            let horizontal = p.1 <= 0.0 || p.1 >= 10.0;
            let along = if horizontal { p.0 } else { p.1 };
            let found = [1.0, -1.0, 2.0, -2.0, 4.0, -4.0]
                .into_iter()
                .map(|d| along + d)
                .filter(|v| (0.05..=9.95).contains(v))
                .find_map(|v| self.region_at(inset(if horizontal { (v, p.1) } else { (p.0, v) }, 0.3)));
            if found.is_some() {
                self.at.insert(k, found);
            }
        }
    }

    pub fn allows(&self, l: &Layout) -> bool {
        if let Some(lone) = &self.lone {
            return lone.contains(&(l.letter, l.orientation));
        }
        let mut seen = Vec::new();
        l.nodes.iter().zip(&l.positions).all(|(n, &pos)| {
            let r = self.region(n[0]);
            let ok = r.is_some() && n.iter().all(|&p| self.region(p) == r) && !seen.contains(&r);
            seen.push(r);
            // FindClosestRegion finds a node by the walkable triangle under its
            // position; a node off its own region sends creatures astray.
            let placed = l.nodes.len() < 2 || std::env::var_os("LS_IGNORE_POS").is_some() || self.region_at(pos) == r;
            ok && placed
        })
    }
}

/// Gives each tile no layout fits, but whose ground meets its border in one walkable region (a strip of shore cut off by a tile
/// corner, say), the one-node layouts whose every exit crosses onto that region at one of the points the engine tries around it
/// ([`crossing_candidates`]); where several regions could be served, the largest. The engine puts every point of a one-node tile
/// in its one region, so the region is reached through those crossings instead of being cut off; its other border regions are
/// pruned as for any layout. Such a strip usually crosses into the tiles beside it near their corner too, away from their exits:
/// those of them whose border ground is one region may take such layouts as well, beside the ones that fit. The tiles in
/// `cut_off` ([`cut_off`]) are served the same way, beside the layouts that fit them. `width`: tiles across. Returns how many
/// tiles were given layouts.
pub fn serve_lone_regions(layouts: &[Layout], regions: &mut [Regions], width: usize, cut_off: &[usize]) -> usize {
    let fit: Vec<Vec<usize>> = regions.iter().map(|r| (0..layouts.len()).filter(|&i| r.allows(&layouts[i])).collect()).collect();
    let lone: Vec<usize> = (0..regions.len()).filter(|&t| !regions[t].fixed && (fit[t].is_empty() || cut_off.contains(&t))).collect();
    let mut served = 0;
    for &t in &lone {
        let found = if fit[t].is_empty() {
            regions[t].face_region.iter().flatten().copied().collect()
        } else {
            regions[t].at.values().flatten().copied().collect()
        };
        served += usize::from(serve(layouts, &mut regions[t], &fit[t], found));
    }
    served + serve_beside(layouts, regions, width, &lone, &fit)
}

/// Serves the tiles beside the `served` ones whose border ground is one region the same way, beside the layouts that `fit` them.
fn serve_beside(layouts: &[Layout], regions: &mut [Regions], width: usize, served_tiles: &[usize], fit: &[Vec<usize>]) -> usize {
    let mut served = 0;
    let height = regions.len() / width.max(1);
    let mut beside: Vec<usize> = served_tiles
        .iter()
        .filter(|&&t| regions[t].lone.is_some())
        .flat_map(|&t| {
            let (x, y) = (t % width, t / width);
            [(x > 0).then(|| t - 1), (x + 1 < width).then(|| t + 1), (y > 0).then(|| t - width), (y + 1 < height).then(|| t + width)]
        })
        .flatten()
        .filter(|&n| !fit[n].is_empty() && regions[n].lone.is_none())
        .collect();
    beside.sort_unstable();
    beside.dedup();
    for n in beside {
        let border: std::collections::BTreeSet<usize> = regions[n].at.values().flatten().copied().collect();
        if border.len() == 1 {
            served += usize::from(serve(layouts, &mut regions[n], &fit[n], border));
        }
    }
    served
}

/// Gives each tile whose kept region ([`Regions::keep`]) no fitting layout owns the one-node layouts that cross onto it, as
/// [`serve_lone_regions`] serves a strip of shore: a cave's ground meeting its tile's edge between exits (at 7.5 and 9 m, say)
/// is reached through a crossing. Its tile's other ground is pruned. Returns how many tiles were given layouts.
///
/// The tiles beside one served so whose border ground is one region are served too ([`serve_lone_regions`]), so the crossing
/// has an exit to meet. `width`: tiles across.
pub fn serve_kept(layouts: &[Layout], regions: &mut [Regions], width: usize) -> usize {
    let fit: Vec<Vec<usize>> = regions.iter().map(|r| (0..layouts.len()).filter(|&i| r.allows(&layouts[i])).collect()).collect();
    let mut tiles = Vec::new();
    for (t, r) in regions.iter_mut().enumerate() {
        if r.fixed || r.kept.is_empty() || fit[t].iter().any(|&i| r.keeps(&layouts[i])) {
            continue;
        }
        let found = r.kept.iter().copied().collect();
        if serve(layouts, r, &fit[t], found) {
            tiles.push(t);
        }
    }
    tiles.len() + serve_beside(layouts, regions, width, &tiles, &fit)
}

/// Tiles whose chosen layout crosses into no neighbour though their ground meets the border in one region: the planning left them
/// an island (a strip of shore whose exits face water, say). [`serve_lone_regions`] gives them, and the tiles beside them, the
/// layouts that reach that ground through crossings.
pub fn cut_off(layouts: &[Layout], regions: &[Regions], pick: &[Option<usize>], width: usize, height: usize) -> Vec<usize> {
    let neighbour = |t: usize, s: usize| -> Option<usize> {
        let (x, y) = (t % width, t / width);
        match s {
            0 if y > 0 => Some(t - width),
            1 if x + 1 < width => Some(t + 1),
            2 if y + 1 < height => Some(t + width),
            3 if x > 0 => Some(t - 1),
            _ => None,
        }
    };
    (0..pick.len())
        .filter(|&t| {
            let Some(i) = pick[t] else { return false };
            let border: std::collections::BTreeSet<usize> = regions[t].at.values().flatten().copied().collect();
            border.len() == 1
                && !layouts[i].nodes.iter().flatten().any(|&p| {
                    let Some(n) = neighbour(t, side(p).expect("a layout's nodes are on the tile's edges")) else { return false };
                    pick[n].is_some_and(|j| layouts[j].nodes.iter().flatten().any(|&q| key(q) == key(across(p))))
                        && regions[t].region(p).is_some()
                        && regions[n].region(across(p)).is_some()
                })
        })
        .collect()
}

/// [`serve_lone_regions`] for one tile: the one-node layouts reaching the largest of `found` through crossings, with `fit` (the
/// layouts that fit it already). Whether it changed anything.
fn serve(layouts: &[Layout], r: &mut Regions, fit: &[usize], found: std::collections::BTreeSet<usize>) -> bool {
    let reaches = |l: &Layout, region: usize| {
        l.nodes[0].iter().all(|&p| crossing_candidates(l, p).into_iter().any(|c| r.region_at(inset(c, 0.3)) == Some(region)))
    };
    let mut best: Option<(f32, usize, Vec<usize>)> = None;
    for region in found {
        let fits: Vec<usize> = (0..layouts.len()).filter(|&i| layouts[i].nodes.len() == 1 && reaches(&layouts[i], region)).collect();
        let area = r.area(region);
        if !fits.is_empty() && best.as_ref().is_none_or(|b| area > b.0) {
            best = Some((area, region, fits));
        }
    }
    let Some((_, region, mut fits)) = best else { return false };
    if fits.iter().all(|i| fit.contains(i)) {
        return false;
    }
    for &i in &fits {
        for &p in &layouts[i].nodes[0] {
            r.at.insert(key(p), Some(region));
        }
    }
    fits.extend(fit.iter().filter(|i| !fits.contains(i)).copied().collect::<Vec<_>>());
    r.lone = Some(fits.iter().map(|&i| (layouts[i].letter, layouts[i].orientation)).collect());
    true
}

/// The layout planned for a tile, and the region each of its nodes stands for.
pub struct Planned<'a> {
    layout: &'a Layout,
    owned: Vec<usize>,
}

impl Regions {
    /// Layout `l` as planned for this tile. None where its nodes stand for no region of their own (a tile no layout fits).
    pub fn planned<'a>(&self, l: &'a Layout) -> Option<Planned<'a>> {
        if self.allows(l) {
            return l.nodes.iter().map(|n| self.region(n[0])).collect::<Option<Vec<_>>>().map(|owned| Planned { layout: l, owned });
        }
        // (served through crossings alone: serve_lone_regions)
        let [node] = &l.nodes[..] else { return None };
        let mut met = node.iter().flat_map(|&p| crossing_candidates(l, p)).filter_map(|c| self.region_at(inset(c, 0.3)));
        let first = met.next()?;
        met.all(|r| r == first).then(|| Planned { layout: l, owned: vec![first] })
    }

    /// The walkable faces under a point (tile coordinates), those it is on the edge of too.
    pub fn faces_at(&self, p: Pt) -> impl Iterator<Item = usize> + '_ {
        self.faces.iter().enumerate().filter(move |(_, (f, w))| *w && contains(&self.verts, f, p)).map(|(i, _)| i)
    }
}

impl Planned<'_> {
    /// Every exit of the layout.
    pub fn exits(&self) -> impl Iterator<Item = Pt> + '_ {
        self.layout.nodes.iter().flatten().copied()
    }

    /// Whether the nodes still stand for regions apart, each lying on its own, on `after`: the same tile with more of its faces
    /// walkable. The server crashes in FindClosestRegion otherwise.
    pub fn apart(&self, after: &Regions) -> bool {
        // (a region's number is one of its faces)
        let mut now: Vec<_> = self.owned.iter().map(|&r| after.face_region(r)).collect();
        if now.len() > 1 && self.layout.positions.iter().zip(&now).any(|(&p, &r)| after.region_at(p) != r) {
            return false;
        }
        now.sort_unstable();
        now.windows(2).all(|w| w[0] != w[1])
    }

    /// The region (of the tile as planned) the node with exit `p` stands for.
    fn region_of(&self, p: Pt) -> Option<usize> {
        self.layout.nodes.iter().position(|n| n.iter().any(|&q| key(q) == key(p))).map(|k| self.owned[k])
    }

    /// The crossings a route leaving through exit `p` can take into the tile beside (planned as `other`) that fail with more faces
    /// walkable and didn't before ([`crossing_breaks`]): each one's point 0.3 m inside this tile, and inside the other. `here` and
    /// `there` are the two tiles before and after.
    pub fn misled(&self, p: Pt, here: (&Regions, &Regions), other: &Planned<'_>, there: (&Regions, &Regions)) -> Vec<(Pt, Pt)> {
        let (Some(own), Some(own_there)) = (self.region_of(p), other.region_of(across(p))) else { return Vec::new() };
        let fails = |a: &Regions, b: &Regions, at: (Pt, Pt)| {
            let r = a.region_at(at.0);
            r.is_some() && (r != a.face_region(own) || b.region_at(at.1) != b.face_region(own_there))
        };
        crossing_candidates(self.layout, p)
            .into_iter()
            .map(|c| (inset(c, 0.3), inset(across(c), 0.3)))
            .filter(|&at| fails(here.1, there.1, at) && !fails(here.0, there.0, at))
            .collect()
    }
}

/// The tile beside tile `t` across the edge point `p` lies on, in an area `width` by `height`; None past the area's edge.
pub fn beside(t: usize, p: Pt, width: usize, height: usize) -> Option<usize> {
    let (x, y) = (t % width, t / width);
    match side(p)? {
        0 if y > 0 => Some(t - width),
        1 if x + 1 < width => Some(t + 1),
        2 if y + 1 < height => Some(t + width),
        3 if x > 0 => Some(t - 1),
        _ => None,
    }
}

impl Regions {
    /// The walkable area of `region`, square metres.
    fn area(&self, region: usize) -> f32 {
        self.faces
            .iter()
            .zip(&self.face_region)
            .filter(|(_, r)| **r == Some(region))
            .map(|((f, _), _)| {
                let [a, b, c] = f.map(|i| self.verts[i as usize]);
                ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() / 2.0
            })
            .sum()
    }
}

fn contains(verts: &[[f32; 3]], f: &[u32; 3], p: Pt) -> bool {
    let [a, b, c] = f.map(|i| verts[i as usize]);
    let s = |u: [f32; 3], v: [f32; 3]| (v[0] - u[0]) * (p.1 - u[1]) - (v[1] - u[1]) * (p.0 - u[0]);
    let (d1, d2, d3) = (s(a, b), s(b, c), s(c, a));
    let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(neg && pos)
}

/// The edge a point lies on: 0 south, 1 east, 2 north, 3 west.
fn side(p: Pt) -> Option<usize> {
    if p.1 <= 0.0 {
        Some(0)
    } else if p.0 >= 10.0 {
        Some(1)
    } else if p.1 >= 10.0 {
        Some(2)
    } else if p.0 <= 0.0 {
        Some(3)
    } else {
        None
    }
}

/// The same point seen from the neighbour across its edge.
fn across(p: Pt) -> Pt {
    match side(p) {
        Some(0) => (p.0, 10.0),
        Some(1) => (0.0, p.1),
        Some(2) => (p.0, 0.0),
        _ => (10.0, p.1),
    }
}

/// Chooses a layout for each tile of a `width` × `height` grid (row-major from the south-west): only layouts the tile's walkmesh
/// allows, and among those the ones whose exits meet their neighbours' (an exit leads on only if the neighbour's layout has the same
/// point). Returns indices into `layouts`, or None for a tile no layout fits. The crossing points GenerateBestIntraTileExit tries when
/// a route leaves through exit `p` of `layout` (FINDINGS / sim::intra exit_table): five points along the edge, spaced by how many
/// exits that edge has and where `p` sits among them. Points off the edge are dropped.
pub fn crossing_candidates(layout: &Layout, p: Pt) -> Vec<Pt> {
    let horizontal = p.1 <= 0.0 || p.1 >= 10.0;
    let along = |q: Pt| if horizontal { q.0 } else { q.1 };
    let fixed = |q: Pt| if horizontal { q.1 } else { q.0 };
    let on_edge: Vec<Pt> = layout.nodes.iter().flatten().copied().filter(|&q| (fixed(q) - fixed(p)).abs() <= 1e-4).collect();
    let n = on_edge.len();
    let k = on_edge.iter().filter(|&&q| along(q) < along(p)).count();
    let (inner, outer) = match (n, k) {
        (2, _) => (1.0, 2.0),
        (3, 1) => (1.2, 2.4),
        (3, _) => (0.4, 0.8),
        _ => (2.0, 4.0),
    };
    let c = along(p);
    [c - outer, c - inner, c, c + inner, c + outer]
        .into_iter()
        .filter(|v| (0.05..=9.95).contains(v))
        .map(|v| if horizontal { (v, p.1) } else { (p.0, v) })
        .collect()
}

/// A point on a tile edge moved `d` metres into the tile.
fn inset(p: Pt, d: f32) -> Pt {
    let x = if p.0 <= 0.0 {
        d
    } else if p.0 >= 10.0 {
        10.0 - d
    } else {
        p.0
    };
    let y = if p.1 <= 0.0 {
        d
    } else if p.1 >= 10.0 {
        10.0 - d
    } else {
        p.1
    };
    (x, y)
}

/// Whether leaving tile `from` (layout `lf`) through exit `p` into `to` (layout `lt`) can pick a crossing that fails: a candidate
/// walkable on the leaving side but outside the exit's region there, or outside the entry exit's region on the entering side.
fn crossing_breaks(lf: &Layout, rf: &Regions, rt: &Regions, p: Pt) -> bool {
    let (own_from, own_to) = (rf.region(p), rt.region(across(p)));
    crossing_candidates(lf, p).into_iter().any(|c| {
        let here = rf.region_at(inset(c, 0.3));
        here.is_some() && (here != own_from || rt.region_at(inset(across(c), 0.3)) != own_to)
    })
}

/// A layout for each tile (row-major, `width` by `height`) whose exits fall on its own walkable regions and agree with its neighbours'
/// across each edge; None where none fits.
pub fn choose(layouts: &[Layout], regions: &[Regions], width: usize, height: usize) -> Vec<Option<usize>> {
    let clock = std::time::Instant::now();
    let lap = |what: &str| {
        if std::env::var_os("LS_TIMING").is_some() {
            progress!("    choose {what} {:.2}s", clock.elapsed().as_secs_f32());
        }
    };
    let allowed: Vec<Vec<usize>> = regions
        .iter()
        .map(|r| {
            let fit: Vec<usize> = (0..layouts.len()).filter(|&i| r.allows(&layouts[i])).collect();
            let kept: Vec<usize> = fit.iter().copied().filter(|&i| r.keeps(&layouts[i])).collect();
            if kept.is_empty() { fit } else { kept }
        })
        .collect();
    let exits = |i: usize| layouts[i].nodes.iter().flatten().copied().collect::<Vec<Pt>>();
    let neighbour = |t: usize, s: usize| -> Option<usize> {
        let (x, y) = (t % width, t / width);
        match s {
            0 if y > 0 => Some(t - width),
            1 if x + 1 < width => Some(t + 1),
            2 if y + 1 < height => Some(t + width),
            3 if x > 0 => Some(t - 1),
            _ => None,
        }
    };
    if let Some(t) = std::env::var("LS_DEBUG_TILE").ok().and_then(|v| v.parse::<usize>().ok()) {
        let pts = edge_points(layouts);
        let regs: Vec<String> = pts
            .iter()
            .map(|&p| {
                format!(
                    "{}{}:{:?}",
                    ["S", "E", "N", "W"][side(p).expect("a layout's nodes are on the tile's edges")],
                    if p.1 <= 0.0 || p.1 >= 10.0 { p.0 } else { p.1 },
                    regions[t].region(p)
                )
            })
            .collect();
        progress!("tile {t}: edge regions {}", regs.join(" "));
        progress!(
            "tile {t}: {} layouts allowed: {}",
            allowed[t].len(),
            allowed[t].iter().map(|&i| format!("{}{}", layouts[i].letter, layouts[i].orientation)).collect::<Vec<_>>().join(" ")
        );
    }
    lap("allowed");
    // Start from the layout with the most exits, fewest nodes.
    let preferred = |t: usize, i: usize| regions[t].preferred == Some((layouts[i].letter, layouts[i].orientation));
    let mut pick: Vec<Option<usize>> = allowed
        .iter()
        .enumerate()
        .map(|(t, c)| c.iter().copied().max_by_key(|&i| (preferred(t, i), exits(i).len(), usize::MAX - layouts[i].nodes.len())))
        .collect();
    for _pass in 0..6 {
        let mut changed = false;
        for t in 0..pick.len() {
            let score = |i: usize, pick: &[Option<usize>]| -> i64 {
                let mut s = 0i64;
                for p in exits(i) {
                    let sd = side(p).expect("a layout's nodes are on the tile's edges");
                    match neighbour(t, sd) {
                        // A matched exit is what lets routes cross the edge.
                        Some(n) => {
                            if let Some(j) = pick[n]
                                && exits(j).iter().any(|&q| key(q) == key(across(p)))
                            {
                                // A crossing that can be picked badly (either way) gets denied mid-route, which can lose the whole
                                // request: worse than having no exit there.
                                let bad = crossing_breaks(&layouts[i], &regions[t], &regions[n], p)
                                    || crossing_breaks(&layouts[j], &regions[n], &regions[t], across(p));
                                s += if bad && std::env::var_os("LS_NO_SPREAD").is_none() { 2 } else { 10 };
                            }
                        }
                        None => s += 1, // the area's border: harmless
                    }
                }
                s * 100 - layouts[i].nodes.len() as i64 + if preferred(t, i) { 50 } else { 0 }
            };
            let best = allowed[t].iter().copied().max_by_key(|&i| score(i, &pick));
            if best != pick[t] && best.map(|b| score(b, &pick)) > pick[t].map(|p| score(p, &pick)) {
                pick[t] = best;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    if let Some(t) = std::env::var("LS_DEBUG_TILE").ok().and_then(|v| v.parse::<usize>().ok()) {
        progress!("tile {t}: picked {:?}", pick[t].map(|i| (layouts[i].letter, layouts[i].orientation)));
    }
    lap("passes");
    if std::env::var_os("LS_NO_UNBREAK").is_none() {
        pick = remove_bad_crossings(layouts, regions, &allowed, pick, &neighbour, width);
    }
    if let Some(t) = std::env::var("LS_DEBUG_TILE").ok().and_then(|v| v.parse::<usize>().ok()) {
        progress!("tile {t}: after unbreak {:?}", pick[t].map(|i| (layouts[i].letter, layouts[i].orientation)));
    }
    lap("unbreak");
    if std::env::var_os("LS_DEBUG_BREAKS").is_some() {
        for t in 0..pick.len() {
            let Some(i) = pick[t] else { continue };
            for p in exits(i) {
                let Some(n) = neighbour(t, side(p).expect("a layout's nodes are on the tile's edges")) else { continue };
                let Some(j) = pick[n] else { continue };
                if exits(j).iter().any(|&q| key(q) == key(across(p))) && crossing_breaks(&layouts[i], &regions[t], &regions[n], p) {
                    let ok_alternatives = allowed[t].len();
                    progress!(
                        "  BREAK tile {t} ({}{}) exit {:?} -> tile {n} ({}{}); {} layouts allowed here",
                        layouts[i].letter,
                        layouts[i].orientation,
                        p,
                        layouts[j].letter,
                        layouts[j].orientation,
                        ok_alternatives
                    );
                }
            }
        }
    }
    pick
}

/// Walkable faces on a tile edge whose crossing the engine can't use: the regions either side are not joined through any exit of the
/// chosen layouts (e.g. a pass between the fixed exit positions). Returns (tile, face) pairs; making them non-walkable keeps the
/// walkmesh honest about what can be pathed.
pub fn unrepresented_crossings(
    layouts: &[Layout],
    regions: &[Regions],
    pick: &[Option<usize>],
    width: usize,
    height: usize,
) -> Vec<(usize, usize)> {
    let neighbour = |t: usize, s: usize| -> Option<usize> {
        let (x, y) = (t % width, t / width);
        match s {
            0 if y > 0 => Some(t - width),
            1 if x + 1 < width => Some(t + 1),
            2 if y + 1 < height => Some(t + width),
            3 if x > 0 => Some(t - 1),
            _ => None,
        }
    };
    let graph = region_graph(layouts, regions, pick, &neighbour);
    let mut out = Vec::new();
    for (t, r) in regions.iter().enumerate() {
        for (fi, (f, walk)) in r.faces.iter().enumerate() {
            if !walk {
                continue;
            }
            for k in 0..3 {
                let (p, q) = (r.verts[f[k] as usize], r.verts[f[(k + 1) % 3] as usize]);
                let edge_side = |a: f32, b: f32| (a - b).abs() < 1e-3 && (a <= 1e-3 || a >= 10.0 - 1e-3);
                if !(edge_side(p[0], q[0]) || edge_side(p[1], q[1])) {
                    continue;
                }
                let m: Pt = ((p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0);
                let m = (
                    if m.0 < 1e-3 {
                        0.0
                    } else if m.0 > 10.0 - 1e-3 {
                        10.0
                    } else {
                        m.0
                    },
                    if m.1 < 1e-3 {
                        0.0
                    } else if m.1 > 10.0 - 1e-3 {
                        10.0
                    } else {
                        m.1
                    },
                );
                let Some(sd) = side(m) else { continue };
                let Some(n) = neighbour(t, sd) else { continue };
                let (Some(rt), Some(rn)) = (r.face_region[fi], regions[n].region_at(inset(across(m), 0.05))) else { continue };
                let joined = match (graph.get(&(t, rt)), graph.get(&(n, rn))) {
                    (Some(a), Some(b)) => a == b,
                    _ => false,
                };
                if !joined {
                    out.push((t, fi));
                }
            }
        }
    }
    out
}

/// The tile-to-tile graph the engine would see: (tile, region) joined
/// wherever both tiles' layouts have the exit point, as union-find roots.
fn region_graph(
    layouts: &[Layout],
    regions: &[Regions],
    pick: &[Option<usize>],
    neighbour: &dyn Fn(usize, usize) -> Option<usize>,
) -> HashMap<(usize, usize), (usize, usize)> {
    region_graph_of(layouts, regions, pick, neighbour, &(0..pick.len()).collect::<Vec<_>>())
}

/// [`region_graph`] of some tiles alone (`tiles`, in order), as if there were no others.
fn region_graph_of(
    layouts: &[Layout],
    regions: &[Regions],
    pick: &[Option<usize>],
    neighbour: &dyn Fn(usize, usize) -> Option<usize>,
    tiles: &[usize],
) -> HashMap<(usize, usize), (usize, usize)> {
    let mut parent: HashMap<(usize, usize), (usize, usize)> = HashMap::new();
    fn find(p: &mut HashMap<(usize, usize), (usize, usize)>, k: (usize, usize)) -> (usize, usize) {
        let mut r = k;
        while let Some(&q) = p.get(&r) {
            if q == r {
                break;
            }
            r = q;
        }
        p.insert(k, r);
        r
    }
    for &t in tiles {
        let Some(i) = pick[t] else { continue };
        for node in &layouts[i].nodes {
            let Some(r) = regions[t].region(node[0]) else { continue };
            parent.entry((t, r)).or_insert((t, r));
            for &p in node {
                let Some(n) = neighbour(t, side(p).expect("a layout's nodes are on the tile's edges")) else { continue };
                let Some(j) = pick[n].filter(|_| tiles.binary_search(&n).is_ok()) else { continue };
                if !layouts[j].nodes.iter().flatten().any(|&q| key(q) == key(across(p))) {
                    continue;
                }
                let Some(rn) = regions[n].region(across(p)) else { continue };
                parent.entry((n, rn)).or_insert((n, rn));
                let (a, b) = (find(&mut parent, (t, r)), find(&mut parent, (n, rn)));
                parent.insert(a, b);
            }
        }
    }
    let keys: Vec<_> = parent.keys().copied().collect();
    keys.into_iter().map(|k| (k, find(&mut parent, k))).collect()
}

/// The matched crossings out of tile `t` that can be picked badly.
fn bad_from(
    layouts: &[Layout],
    pick: &[Option<usize>],
    neighbour: &dyn Fn(usize, usize) -> Option<usize>,
    t: usize,
    breaks: &dyn Fn(usize, usize, usize, Pt) -> bool,
) -> usize {
    let Some(i) = pick[t] else { return 0 };
    let mut bad = 0;
    for p in layouts[i].nodes.iter().flatten().copied() {
        let Some(n) = neighbour(t, side(p).expect("a layout's nodes are on the tile's edges")) else { continue };
        let Some(j) = pick[n] else { continue };
        if layouts[j].nodes.iter().flatten().any(|&q| key(q) == key(across(p))) && breaks(t, i, n, p) {
            bad += 1;
        }
    }
    bad
}

/// Greedily swaps layouts to remove crossings that can be picked badly, accepting a swap only if the regions of the tile and the
/// eight around it that were connected through each other's exits stay so. (Connected anywhere in the area isn't enough: a stream's
/// ford was given up where a bridge far off still joined its banks, and creatures walked round.)
fn remove_bad_crossings(
    layouts: &[Layout],
    regions: &[Regions],
    allowed: &[Vec<usize>],
    mut pick: Vec<Option<usize>>,
    neighbour: &dyn Fn(usize, usize) -> Option<usize>,
    width: usize,
) -> Vec<Option<usize>> {
    let near = |t: usize| -> Vec<usize> {
        let (x, y, height) = (t % width, t / width, regions.len() / width);
        (y.saturating_sub(1)..(y + 2).min(height))
            .flat_map(|j| (x.saturating_sub(1)..(x + 2).min(width)).map(move |i| j * width + i))
            .collect()
    };
    let joined = |pick: &[Option<usize>], tiles: &[usize]| region_graph_of(layouts, regions, pick, neighbour, tiles);
    let keeps = |before: &HashMap<(usize, usize), (usize, usize)>, now: &HashMap<(usize, usize), (usize, usize)>| -> bool {
        // Every component before must still be one component.
        let mut seen: HashMap<(usize, usize), (usize, usize)> = HashMap::new();
        before.iter().all(|(k, root)| now.get(k).is_some_and(|r| seen.entry(*root).or_insert(*r) == r))
    };
    // Whether a crossing can break depends only on the two tiles' walkmeshes and the leaving layout, so it is worked out once; a swap
    // at `t` only changes the crossings out of `t` and its neighbours.
    let cache = std::cell::RefCell::new(HashMap::new());
    let breaks = |t: usize, i: usize, n: usize, p: Pt| -> bool {
        *cache.borrow_mut().entry((t, i, key(p))).or_insert_with(|| crossing_breaks(&layouts[i], &regions[t], &regions[n], p))
    };
    let around = |t: usize| -> Vec<usize> { std::iter::once(t).chain((0..4).filter_map(|s| neighbour(t, s))).collect() };
    let local =
        |pick: &[Option<usize>], t: usize| -> usize { around(t).into_iter().map(|u| bad_from(layouts, pick, neighbour, u, &breaks)).sum() };
    let exits_of = |i: Option<usize>| -> usize { i.map_or(0, |i| layouts[i].nodes.iter().map(Vec::len).sum()) };
    let mut bad: usize = (0..pick.len()).map(|t| bad_from(layouts, &pick, neighbour, t, &breaks)).sum();
    for _round in 0..8 {
        let mut improved = false;
        for t in 0..pick.len() {
            // A rebuilt tile on its original layout meets its kept neighbours as the original tileset did: left so.
            if regions[t].preferred.is_some() && pick[t].map(|i| (layouts[i].letter, layouts[i].orientation)) == regions[t].preferred {
                continue;
            }
            for &i in &allowed[t] {
                if Some(i) == pick[t] {
                    continue;
                }
                let before = local(&pick, t);
                let old = pick[t];
                pick[t] = Some(i);
                let b = bad - before + local(&pick, t);
                let more_exits = exits_of(Some(i)) > exits_of(old);
                let better = b < bad || (b == bad && more_exits);
                let kept = better && {
                    let tiles = near(t);
                    let now = joined(&pick, &tiles);
                    pick[t] = old;
                    let before = joined(&pick, &tiles);
                    pick[t] = Some(i);
                    keeps(&before, &now)
                };
                if kept {
                    bad = b;
                    improved = true;
                } else {
                    pick[t] = old;
                }
            }
        }
        if !improved || bad == 0 {
            break;
        }
    }
    pick
}

#[cfg(test)]
mod tests {
    use super::{Regions, choose, edge_points, layouts, region_graph_of, serve_kept, serve_lone_regions};

    /// A tile of 1 m squares, two faces each, walkable where `walk(x, y)` holds at the square's middle.
    fn tile(walk: impl Fn(f32, f32) -> bool) -> (Vec<[f32; 3]>, Vec<([u32; 3], bool)>) {
        let mut verts = Vec::new();
        for j in 0..=10 {
            for i in 0..=10 {
                verts.push([i as f32, j as f32, 0.0]);
            }
        }
        let mut faces = Vec::new();
        for j in 0..10u32 {
            for i in 0..10u32 {
                let (a, b, c, d) = (j * 11 + i, j * 11 + i + 1, (j + 1) * 11 + i, (j + 1) * 11 + i + 1);
                let w = walk(i as f32 + 0.5, j as f32 + 0.5);
                faces.push(([a, b, d], w));
                faces.push(([a, d, c], w));
            }
        }
        (verts, faces)
    }

    #[test]
    fn a_strip_of_shore_in_a_tile_corner_is_reached_through_crossings() {
        // Water but for the north-east corner: the ground meets the north and east edges only past 7 m, away from every exit
        // a layout of one node has there.
        let (verts, faces) = tile(|x, y| x + y > 16.0);
        let all = layouts();
        let mut regions = vec![Regions::strict(&verts, &faces, &edge_points(all))];
        assert!(!all.iter().any(|l| regions[0].allows(l)), "no layout fits it as it is");
        assert_eq!(serve_lone_regions(all, &mut regions, 1, &[]), 1);
        let allowed: Vec<_> = all.iter().filter(|l| regions[0].allows(l)).collect();
        // H2: one node, exits in the middle of the east and north edges, whose crossings 9 m along land on the strip.
        assert!(allowed.iter().any(|l| l.letter == 'H' && l.orientation == 2), "{allowed:?}");
        assert!(allowed.iter().all(|l| l.nodes.len() == 1));
        for l in &allowed {
            assert!(regions[0].unowned_border_faces(l).is_empty(), "the strip is the layout's own: nothing pruned");
        }
    }

    /// A cliff up through the tile's middle and a cave cut into it, its ground meeting the west edge at `y0..y1` only (its
    /// rock walls off the rest of the ground below the cliff, its back wall at x 7 to 8), the top beside it only past that and at the
    /// north and south edges.
    fn cave_in_a_cliff(y0: f32, y1: f32) -> (Vec<[f32; 3]>, Vec<([u32; 3], bool)>) {
        tile(move |x, y| (x < 7.0 && (y0..y1).contains(&y)) || x > 8.0 || (x > 7.0 && !(1.0..9.0).contains(&y)))
    }

    #[test]
    fn a_caves_door_keeps_its_ground_in_its_tiles_layout() {
        // (the cave's ground meets only W5; the top's node point at (7.5, 5) is in the cave: one-node layouts fit, one each)
        let (verts, faces) = cave_in_a_cliff(4.0, 6.0);
        let all = layouts();
        let mut regions = vec![Regions::strict(&verts, &faces, &edge_points(all))];
        let door = regions[0].region_at((6.0, 5.0));
        let owns = |r: &Regions, i: usize| all[i].nodes.iter().any(|n| r.region(n[0]) == door);
        let fit: Vec<usize> = (0..all.len()).filter(|&i| regions[0].allows(&all[i])).collect();
        assert!(fit.iter().any(|&i| !owns(&regions[0], i)), "a layout that drops the cave's ground fits too");
        regions[0].keep((6.0, 5.0));
        let pick = choose(all, &regions, 1, 1)[0].expect("a layout");
        assert!(owns(&regions[0], pick), "{:?}", all[pick]);
    }

    #[test]
    fn a_caves_ground_meeting_its_tiles_edge_between_exits_is_reached_through_a_crossing() {
        // (at 7.5 and 9 m on the west edge only: no layout's node has those alone)
        let (verts, faces) = cave_in_a_cliff(7.0, 9.0);
        let all = layouts();
        let mut regions = vec![Regions::strict(&verts, &faces, &edge_points(all))];
        let door = regions[0].region_at((6.0, 8.0));
        regions[0].keep((6.0, 8.0));
        assert_eq!(serve_kept(all, &mut regions, 1), 1);
        let pick = choose(all, &regions, 1, 1)[0].expect("a layout");
        assert_eq!(all[pick].nodes.len(), 1);
        assert_eq!(regions[0].region(all[pick].nodes[0][0]), door, "{:?}", all[pick]);
    }

    #[test]
    fn a_tile_with_nothing_walkable_stays_without_a_layout() {
        let (verts, faces) = tile(|_, _| false);
        let all = layouts();
        let mut regions = vec![Regions::strict(&verts, &faces, &edge_points(all))];
        assert_eq!(serve_lone_regions(all, &mut regions, 1, &[]), 0);
        assert!(!all.iter().any(|l| regions[0].allows(l)));
    }

    /// A stream runs aslant over five tiles by four, forded in the second column and bridged in the last: a swap of layouts by the
    /// ford left its banks joined over the bridge alone.
    #[test]
    fn a_ford_stays_a_crossing_where_a_bridge_further_off_joins_its_banks_too() {
        let (all, w, h) = (layouts(), 5, 4);
        let dry = |x: f32, y: f32| (y - 12.0 - 0.5 * x).abs() > 1.0 || (15.0..19.0).contains(&x) || (42.0..48.0).contains(&x);
        let regions: Vec<Regions> = (0..w * h)
            .map(|t| {
                let (verts, faces) = tile(|x, y| dry((t % w) as f32 * 10.0 + x, (t / w) as f32 * 10.0 + y));
                Regions::strict(&verts, &faces, &edge_points(all))
            })
            .collect();
        let neighbour = |t: usize, s: usize| match s {
            0 if t >= w => Some(t - w),
            1 if t % w + 1 < w => Some(t + 1),
            2 if t + w < w * h => Some(t + w),
            3 if !t.is_multiple_of(w) => Some(t - 1),
            _ => None,
        };
        let pick = choose(all, &regions, w, h);
        // (without the bridge's column)
        let tiles: Vec<usize> = (0..w * h).filter(|t| t % w < 4).collect();
        let joined = region_graph_of(all, &regions, &pick, &neighbour, &tiles);
        let bank = |t: usize, y: f32| joined[&(t, regions[t].region_at((5.5, y)).expect("dry ground"))];
        assert_eq!(bank(0, 1.5), bank(3 * w, 8.5), "over the ford");
    }
}
