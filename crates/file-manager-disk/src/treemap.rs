use crate::tree::{DiskTree, FileNode, NodeId};

/// Compact legend categories displayed alongside the Treemap header bar.
pub const TREEMAP_LEGEND_ITEMS: [(&str, u32); 7] = [
    ("Video", 0x4f46e5),
    ("Images", 0x0d9488),
    ("Archives", 0xd97706),
    ("Binaries", 0x0284c7),
    ("Code", 0x059669),
    ("Docs", 0x7c3aed),
    ("Disk/Sys", 0xdc2626),
];

/// A single positioned rectangle in the squarified Treemap.
#[derive(Debug, Clone, Copy)]
pub struct TreemapRect {
    pub node_id: NodeId,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color_hex: u32,
    pub depth: u8,
    pub is_dir: bool,
}

/// Inline header bar reserved at the top of prominent depth-1 folder containers.
#[derive(Debug, Clone, Copy)]
pub struct TreemapHeader {
    pub node_id: NodeId,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Precomputed Treemap layout ready for single-pass GPU canvas painting and hit-testing.
#[derive(Debug, Clone, Default)]
pub struct TreemapLayout {
    pub root_id: NodeId,
    pub width: f32,
    pub height: f32,
    /// Folder container plates (depth 1 and depth 2) rendered underneath leaves.
    pub frames: Vec<TreemapRect>,
    /// Inline folder headers painted at the top of large depth-1 containers.
    pub headers: Vec<TreemapHeader>,
    /// Leaf tiles (files or collapsed small directories) rendered on top.
    pub leaves: Vec<TreemapRect>,
}

const MAX_RENDER_DEPTH: u8 = 4;
const MAX_TILES: usize = 6_000;
const MIN_TILE_SIDE: f32 = 3.0;
const MIN_SPLIT_SIDE: f32 = 16.0;
const HEADER_H: f32 = 18.0;
const MIN_HEADER_W: f32 = 64.0;
const MIN_HEADER_CONTAINER_H: f32 = 42.0;

impl TreemapLayout {
    /// Computes a nested Squarified Treemap layout for `root_id` inside `width x height`.
    pub fn compute(
        tree: &DiskTree,
        root_id: NodeId,
        width: f32,
        height: f32,
        show_hidden: bool,
    ) -> Self {
        let mut layout = Self {
            root_id,
            width,
            height,
            frames: Vec::with_capacity(256),
            headers: Vec::with_capacity(64),
            leaves: Vec::with_capacity(1024),
        };
        if width < 4.0 || height < 4.0 {
            return layout;
        }
        let Some(root_node) = tree.get(root_id) else {
            return layout;
        };
        if root_node.removed || root_node.logical_size == 0 {
            return layout;
        }

        let full = Area {
            x: 0.0,
            y: 0.0,
            w: width,
            h: height,
        };
        layout.layout_dir(tree, root_id, full, 0, show_hidden);
        layout
    }

    /// Hit-tests local `(x, y)` inside the canvas, returning the deepest tile or header node.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<NodeId> {
        for hdr in &self.headers {
            if x >= hdr.x && x <= hdr.x + hdr.w && y >= hdr.y && y <= hdr.y + hdr.h {
                return Some(hdr.node_id);
            }
        }
        for tile in self.leaves.iter().rev() {
            if x >= tile.x && x <= tile.x + tile.w && y >= tile.y && y <= tile.y + tile.h {
                return Some(tile.node_id);
            }
        }
        for frame in self.frames.iter().rev() {
            if x >= frame.x && x <= frame.x + frame.w && y >= frame.y && y <= frame.y + frame.h {
                return Some(frame.node_id);
            }
        }
        None
    }

    /// Finds the best bounding rectangle to highlight for `node_id` (falling back to nearest
    /// rendered ancestor if `node_id` is deeper than `MAX_RENDER_DEPTH`).
    pub fn highlight_rect_for_node(&self, tree: &DiskTree, node_id: NodeId) -> Option<TreemapRect> {
        let mut cursor = Some(node_id);
        while let Some(cid) = cursor {
            if let Some(r) = self.leaves.iter().find(|r| r.node_id == cid) {
                return Some(*r);
            }
            if let Some(r) = self.frames.iter().find(|r| r.node_id == cid) {
                return Some(*r);
            }
            if cid == self.root_id {
                break;
            }
            cursor = tree.get(cid).and_then(|n| n.parent);
        }
        None
    }

    fn layout_dir(
        &mut self,
        tree: &DiskTree,
        dir_id: NodeId,
        area: Area,
        depth: u8,
        show_hidden: bool,
    ) {
        if self.leaves.len() >= MAX_TILES || area.w < MIN_TILE_SIDE || area.h < MIN_TILE_SIDE {
            return;
        }

        let items = sized_children(tree, dir_id, show_hidden);
        if items.is_empty() {
            return;
        }
        // Saturating like the rollups: sparse files can claim sizes that add up past u64.
        let total_size = items
            .iter()
            .fold(0u64, |sum, (_, s)| sum.saturating_add(*s));

        let mut positioned: Vec<(NodeId, Area)> = Vec::with_capacity(items.len());
        squarify_into(&items, total_size, area, &mut positioned);

        let child_depth = depth.saturating_add(1);
        for (cid, tile) in positioned {
            if self.leaves.len() >= MAX_TILES {
                break;
            }
            if tile.w < MIN_TILE_SIDE || tile.h < MIN_TILE_SIDE {
                continue;
            }
            let Some(node) = tree.get(cid) else {
                continue;
            };
            if node.is_dir() && opens_inside(tree, cid, tile, child_depth, show_hidden) {
                self.layout_subdir(tree, cid, tile, child_depth, show_hidden);
            } else {
                let color = color_for_node(tree, cid);
                self.leaves
                    .push(tile.rect(cid, color, child_depth, node.is_dir()));
            }
        }
    }

    /// Lays out folder `dir_id` inside `tile`: a frame (top two levels), a name header (top
    /// level, when it fits) and its children inset by padding. A folder none of whose children
    /// can be drawn becomes a single leaf.
    fn layout_subdir(
        &mut self,
        tree: &DiskTree,
        dir_id: NodeId,
        tile: Area,
        depth: u8,
        show_hidden: bool,
    ) {
        let has_header = depth == 1 && tile.w >= MIN_HEADER_W && tile.h >= MIN_HEADER_CONTAINER_H;

        if depth <= 2 {
            let color = if depth == 1 { 0x131317 } else { 0x19191f };
            self.frames.push(tile.rect(dir_id, color, depth, true));
        }

        if has_header {
            self.headers.push(TreemapHeader {
                node_id: dir_id,
                x: tile.x + 1.0,
                y: tile.y + 1.0,
                w: (tile.w - 2.0).max(0.0),
                h: HEADER_H,
            });
        }
        let inner = subdir_inner_area(tile, depth, has_header);

        let before_leaves = self.leaves.len();
        self.layout_dir(tree, dir_id, inner, depth, show_hidden);
        if self.leaves.len() == before_leaves {
            let tile = Area {
                w: inner.w.max(1.0),
                h: inner.h.max(1.0),
                ..inner
            };
            let color = color_for_node(tree, dir_id);
            self.leaves.push(tile.rect(dir_id, color, depth, true));
        }
    }
}

/// The part of folder `tile` at `depth` its children fill: inset by padding (2 at the top
/// level, else 1), and below the name header when it has one.
fn subdir_inner_area(tile: Area, depth: u8, has_header: bool) -> Area {
    let pad = if depth == 1 { 2.0 } else { 1.0 };
    let (y, h) = if has_header {
        (
            tile.y + HEADER_H + 1.0,
            (tile.h - HEADER_H - pad - 1.0).max(0.0),
        )
    } else {
        (tile.y + pad, (tile.h - pad * 2.0).max(0.0))
    };
    Area {
        x: tile.x + pad,
        y,
        w: (tile.w - pad * 2.0).max(0.0),
        h,
    }
}

/// Whether folder `dir_id`, given `tile` at `depth`, shows its children instead of one tile:
/// not too deep, large enough to split, and with a child that gets a tile.
fn opens_inside(tree: &DiskTree, dir_id: NodeId, tile: Area, depth: u8, show_hidden: bool) -> bool {
    depth < MAX_RENDER_DEPTH
        && tile.w >= MIN_SPLIT_SIDE
        && tile.h >= MIN_SPLIT_SIDE
        && tree
            .children(dir_id)
            .any(|cid| is_laid_out(&tree.nodes[cid as usize], show_hidden))
}

/// The children of `dir_id` that get a tile, with their sizes, largest first.
fn sized_children(tree: &DiskTree, dir_id: NodeId, show_hidden: bool) -> Vec<(NodeId, u64)> {
    let mut items: Vec<(NodeId, u64)> = tree
        .children(dir_id)
        .filter_map(|cid| {
            let n = tree.get(cid)?;
            is_laid_out(n, show_hidden).then_some((cid, n.logical_size))
        })
        .collect();
    items.sort_unstable_by_key(|a| std::cmp::Reverse(a.1));
    items
}

/// Whether node `n` gets a tile: present, non-empty, and visible under `show_hidden`.
fn is_laid_out(n: &FileNode, show_hidden: bool) -> bool {
    !n.removed && n.logical_size > 0 && (show_hidden || !n.is_hidden())
}

/// A rectangle in canvas coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Area {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Area {
    /// A drawn tile of node `node_id` covering this area.
    fn rect(self, node_id: NodeId, color_hex: u32, depth: u8, is_dir: bool) -> TreemapRect {
        TreemapRect {
            node_id,
            x: self.x,
            y: self.y,
            w: self.w,
            h: self.h,
            color_hex,
            depth,
            is_dir,
        }
    }
}

/// Squarified layout of `items` (sorted largest first, sizes summing to `total_size`) inside
/// `area`, appended to `out`.
fn squarify_into(
    items: &[(NodeId, u64)],
    total_size: u64,
    mut area: Area,
    out: &mut Vec<(NodeId, Area)>,
) {
    let scale = f64::from(area.w) * f64::from(area.h) / (total_size as f64);
    let mut rest = items;
    let mut row: Vec<(NodeId, f64)> = Vec::with_capacity(32);

    while !rest.is_empty() && area.w > 0.5 && area.h > 0.5 {
        let short_side = f64::from(area.w.min(area.h));
        let (row_area, taken) = fill_row(rest, scale, short_side, &mut row);
        rest = &rest[taken..];
        if row.is_empty() || row_area <= 0.0 {
            break;
        }
        place_row(&row, row_area, &mut area, out);
    }
}

/// Fills `row` with the next items, as many as keep its worst aspect ratio from getting
/// worse along `short_side`. Items with no area are skipped. Returns the row's area and how
/// many items it used (skipped ones included).
fn fill_row(
    items: &[(NodeId, u64)],
    scale: f64,
    short_side: f64,
    row: &mut Vec<(NodeId, f64)>,
) -> (f64, usize) {
    row.clear();
    let mut row_area = 0.0f64;
    let mut idx = 0usize;
    while idx < items.len() {
        let (nid, size) = items[idx];
        let item_area = (size as f64) * scale;
        if item_area <= 0.0 {
            idx += 1;
            continue;
        }
        // The row takes the item while its worst aspect does not get worse (a NaN ratio ends it).
        let fits = row.is_empty() || {
            let cur_worst = worst_aspect(row, row_area, short_side);
            let next_worst = worst_aspect_with(row, item_area, row_area + item_area, short_side);
            next_worst <= cur_worst
        };
        if !fits {
            break;
        }
        row.push((nid, item_area));
        row_area += item_area;
        idx += 1;
    }
    (row_area, idx)
}

/// Lays `row` out as a strip along the short side of `area` (a column when `area` is wider
/// than tall, else a row) and shrinks `area` to what is left.
fn place_row(row: &[(NodeId, f64)], row_area: f64, area: &mut Area, out: &mut Vec<(NodeId, Area)>) {
    let column = area.w >= area.h;
    // `start`/`length`: the strip's own axis; `depth`: room across it.
    let (start, length, depth) = if column {
        (area.y, area.h, area.w)
    } else {
        (area.x, area.w, area.h)
    };
    let thickness = ((row_area / f64::from(length)) as f32).min(depth);
    let denom = row_area.max(1e-9);
    let mut pos = start;
    for (i, &(nid, item_area)) in row.iter().enumerate() {
        let size = if i + 1 == row.len() {
            (start + length - pos).max(0.0)
        } else {
            ((item_area / denom) * f64::from(length)) as f32
        };
        out.push((nid, strip_tile(area, column, pos, size, thickness)));
        pos += size;
    }
    if column {
        area.x += thickness;
        area.w = (area.w - thickness).max(0.0);
    } else {
        area.y += thickness;
        area.h = (area.h - thickness).max(0.0);
    }
}

/// The tile at `pos` along a strip of `thickness` at the start of `area`, `size` long: a
/// column strip runs down the left edge, a row strip along the top.
fn strip_tile(area: &Area, column: bool, pos: f32, size: f32, thickness: f32) -> Area {
    if column {
        Area {
            x: area.x,
            y: pos,
            w: thickness,
            h: size,
        }
    } else {
        Area {
            x: pos,
            y: area.y,
            w: size,
            h: thickness,
        }
    }
}

#[inline]
fn worst_aspect(row: &[(NodeId, f64)], row_area: f64, side: f64) -> f64 {
    let mut min_a = f64::INFINITY;
    let mut max_a = 0.0f64;
    for &(_, a) in row {
        if a < min_a {
            min_a = a;
        }
        if a > max_a {
            max_a = a;
        }
    }
    aspect_ratio(min_a, max_a, row_area, side)
}

#[inline]
fn worst_aspect_with(row: &[(NodeId, f64)], extra: f64, row_area: f64, side: f64) -> f64 {
    let mut min_a = extra;
    let mut max_a = extra;
    for &(_, a) in row {
        if a < min_a {
            min_a = a;
        }
        if a > max_a {
            max_a = a;
        }
    }
    aspect_ratio(min_a, max_a, row_area, side)
}

#[inline]
fn aspect_ratio(min_a: f64, max_a: f64, sum_a: f64, side: f64) -> f64 {
    if min_a <= 0.0 || sum_a <= 0.0 || side <= 0.0 {
        return f64::INFINITY;
    }
    let s2 = side * side;
    let r2 = sum_a * sum_a;
    let a = (s2 * max_a) / r2;
    let b = r2 / (s2 * min_a);
    a.max(b)
}

/// Maps a node (extension or folder) to a curated high-contrast flat color hex.
pub fn color_for_node(tree: &DiskTree, id: NodeId) -> u32 {
    let Some(node) = tree.get(id) else {
        return 0x52525b;
    };
    if node.is_dir() {
        let hash = fnv1a_hash(node.name.as_bytes());
        const DIR_PALETTE: [u32; 6] = [0x2d4a66, 0x3b3f6b, 0x26544d, 0x5c4632, 0x4b3863, 0x3f4c59];
        return DIR_PALETTE[(hash as usize) % DIR_PALETTE.len()];
    }
    let ext = tree.ext_str(id);
    color_for_extension(ext)
}

pub fn color_for_extension(ext: &str) -> u32 {
    match ext {
        // Video
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "flv" | "m4v" | "m2ts" => 0x4f46e5,
        // Audio
        "mp3" | "wav" | "flac" | "ogg" | "aac" | "m4a" | "opus" | "wma" => 0x2563eb,
        // Images & design
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg" | "ico" | "psd" | "tif"
        | "tiff" | "raw" | "heic" | "avif" => 0x0d9488,
        // Archives & packages
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "zst" | "bz2" | "cab" | "msi" | "msix"
        | "nupkg" | "whl" | "apk" => 0xd97706,
        // Disk images, VM & system
        "iso" | "img" | "vhd" | "vhdx" | "vmdk" | "vdi" | "qcow2" | "wim" | "esd" | "sys"
        | "dmp" | "hiberfil" | "pagefile" => 0xdc2626,
        // Executables & libraries
        "exe" | "dll" | "so" | "dylib" | "pdb" | "lib" | "rlib" | "obj" | "o" | "a" | "wasm"
        | "bin" | "pak" | "uasset" | "cas" => 0x0284c7,
        // Source code & config
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "c" | "cpp" | "cc" | "h" | "hpp"
        | "cs" | "java" | "kt" | "swift" | "rb" | "php" | "lua" | "sh" | "ps1" | "bat" | "json"
        | "toml" | "yaml" | "yml" | "xml" | "html" | "css" | "scss" | "sql" => 0x059669,
        // Documents & databases
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "rtf" | "csv"
        | "db" | "sqlite" | "sqlite3" | "parquet" | "log" => 0x7c3aed,
        // Fallback neutral slate
        _ => 0x52525b,
    }
}

#[inline]
fn fnv1a_hash(bytes: &[u8]) -> u32 {
    let mut h = 0x811c_9dc5u32;
    for &b in bytes {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::tree::NodeFlags;

    /// Sparse files can claim sizes that add up past u64; the layout still fits the area.
    #[test]
    fn sizes_that_add_up_past_u64_still_lay_out() {
        let mut tree = DiskTree::new_root("/", PathBuf::from("/"), false);
        for name in ["a.img", "b.img"] {
            tree.add_node(tree.root, name, u64::MAX / 2 + 1, 0, 0, NodeFlags::empty());
        }
        tree.finalize_rollups();
        let layout = TreemapLayout::compute(&tree, tree.root, 800.0, 400.0, true);
        assert_eq!(layout.leaves.len(), 2);
        for rect in &layout.leaves {
            assert!(rect.w.is_finite() && rect.h.is_finite() && rect.w > 0.0);
            assert!(rect.x + rect.w <= 800.5 && rect.y + rect.h <= 400.5);
        }
    }

    /// The walk up to a drawn tile stopped after 64 levels, so a selected item deeper than
    /// that got no highlight.
    #[test]
    fn a_very_deep_item_highlights_its_nearest_drawn_folder() {
        let mut tree = DiskTree::new_root("/", PathBuf::from("/"), false);
        let top = tree.add_node(tree.root, "top", 0, 0, 0, NodeFlags::DIR);
        let mut parent = top;
        for _ in 0..80 {
            parent = tree.add_node(parent, "d", 0, 0, 0, NodeFlags::DIR);
        }
        let deep = tree.add_node(parent, "f", 100, 4_096, 0, NodeFlags::empty());
        tree.finalize_rollups();
        let layout = TreemapLayout::compute(&tree, tree.root, 800.0, 400.0, true);
        let drawn = layout
            .highlight_rect_for_node(&tree, deep)
            .expect("an ancestor is drawn");
        assert!(drawn.node_id != deep);
    }

    #[test]
    fn squarified_layout_stays_within_bounds_and_hit_tests() {
        let mut tree = DiskTree::new_root("/", PathBuf::from("/"), false);
        let dir = tree.add_node(tree.root, "Videos", 0, 0, 0, NodeFlags::DIR);
        let big = tree.add_node(dir, "capture.mp4", 600, 600, 0, NodeFlags::empty());
        let med = tree.add_node(tree.root, "archive.7z", 300, 300, 0, NodeFlags::empty());
        let sml = tree.add_node(tree.root, "main.rs", 100, 100, 0, NodeFlags::empty());
        tree.finalize_rollups();

        let layout = TreemapLayout::compute(&tree, tree.root, 800.0, 400.0, true);
        assert_eq!(layout.leaves.len(), 3);
        for rect in &layout.leaves {
            assert!(rect.x >= -0.5 && rect.y >= -0.5);
            assert!(rect.x + rect.w <= 800.5 && rect.y + rect.h <= 400.5);
        }

        let big_rect = layout.leaves.iter().find(|r| r.node_id == big).unwrap();
        assert_eq!(
            layout.hit_test(big_rect.x + big_rect.w * 0.5, big_rect.y + big_rect.h * 0.5),
            Some(big)
        );
        assert!(layout.highlight_rect_for_node(&tree, dir).is_some());
        let area = |id| {
            let r = layout.leaves.iter().find(|r| r.node_id == id).unwrap();
            r.w * r.h
        };
        // Sibling tiles get area in proportion to size (300 : 100).
        let ratio = area(med) / area(sml);
        assert!((ratio - 3.0).abs() < 0.05, "med/sml area ratio {ratio}");
    }
}
