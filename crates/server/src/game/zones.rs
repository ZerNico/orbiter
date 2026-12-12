//! Preferred and avoided zones: a map cut
//! into `resolution` × `resolution` cells, whichever are set. Cells are proportions of the map,
//! so a grid fits a map of any size.

use crate::api::ZoneGrid;

/// A cell by its column and row.
pub type Cell = (u32, u32);

impl ZoneGrid {
    /// An empty grid of `resolution` cells per side.
    pub fn new(resolution: u32) -> Self {
        Self {
            resolution: resolution.max(1),
            cells: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    fn index(&self, (x, y): Cell) -> Option<u32> {
        (x < self.resolution && y < self.resolution).then_some(x + y * self.resolution)
    }

    pub fn get(&self, cell: Cell) -> bool {
        self.index(cell)
            .is_some_and(|i| self.cells.binary_search(&i).is_ok())
    }

    /// Sets (or clears) every cell from `a` to `b`, both included.
    pub fn paint(&mut self, a: Cell, b: Cell, on: bool) {
        for x in a.0.min(b.0)..=a.0.max(b.0) {
            for y in a.1.min(b.1)..=a.1.max(b.1) {
                let Some(i) = self.index((x, y)) else {
                    continue;
                };
                match (self.cells.binary_search(&i), on) {
                    (Err(at), true) => self.cells.insert(at, i),
                    (Ok(at), false) => {
                        self.cells.remove(at);
                    }
                    _ => {}
                }
            }
        }
    }

    /// The set cells, row by row.
    pub fn cells(&self) -> impl Iterator<Item = Cell> + '_ {
        let r = self.resolution.max(1);
        self.cells.iter().map(move |i| (i % r, i / r))
    }

    /// Whether the map point `p` is in a set cell, on a map of `size`.
    pub fn contains(&self, (px, py): (i32, i32), (w, h): (i32, i32)) -> bool {
        if px < 0 || py < 0 || px > w || py > h || w <= 0 || h <= 0 {
            return false;
        }
        let r = self.resolution.max(1);
        let column =
            |p: i32, size: i32| ((f64::from(p) / f64::from(size) * f64::from(r)) as u32).min(r - 1);
        self.get((column(px, w), column(py, h)))
    }

    /// A cell's corners on a map of `size`: left, top, right, bottom.
    pub fn rect(&self, (x, y): Cell, (w, h): (i32, i32)) -> (f64, f64, f64, f64) {
        let r = f64::from(self.resolution.max(1));
        let (cw, ch) = (f64::from(w) / r, f64::from(h) / r);
        let (left, top) = (f64::from(x) * cw, f64::from(y) * ch);
        (left, top, left + cw, top + ch)
    }

    /// The point `x`/`y` of the way into a cell, both 0 to 1.
    pub fn inner_point(&self, cell: Cell, (x, y): (f64, f64), size: (i32, i32)) -> (i32, i32) {
        let (left, top, right, bottom) = self.rect(cell, size);
        (
            (left + (right - left) * x) as i32,
            (top + (bottom - top) * y) as i32,
        )
    }

    /// The middle of the set cells: the mean of their centres. None for an empty grid.
    pub fn middle(&self, size: (i32, i32)) -> Option<(i32, i32)> {
        let (mut n, mut x, mut y) = (0.0, 0.0, 0.0);
        for cell in self.cells() {
            let (cx, cy) = self.inner_point(cell, (0.5, 0.5), size);
            (n, x, y) = (n + 1.0, x + f64::from(cx), y + f64::from(cy));
        }
        (n > 0.0).then(|| ((x / n) as i32, (y / n) as i32))
    }

    /// The set cells as rectangles, each row's runs of neighbouring cells joined into one.
    pub fn rects(&self, size: (i32, i32)) -> Vec<(f64, f64, f64, f64)> {
        let mut rects = Vec::new();
        let mut cells = self.cells().peekable();
        while let Some((x, y)) = cells.next() {
            let mut end = x;
            while cells.peek() == Some(&(end + 1, y)) {
                end += 1;
                cells.next();
            }
            let (left, top, _, bottom) = self.rect((x, y), size);
            let (_, _, right, _) = self.rect((end, y), size);
            rects.push((left, top, right, bottom));
        }
        rects
    }

    /// The set cells in the order of a short round through them (nearest
    /// neighbour then 2-opt).
    pub fn sorted(&self) -> Vec<Cell> {
        let cells: Vec<Cell> = self.cells().collect();
        if cells.len() <= 2 {
            return cells;
        }
        let d = |a: Cell, b: Cell| {
            (f64::from(a.0) - f64::from(b.0)).hypot(f64::from(a.1) - f64::from(b.1))
        };
        let mut left = cells.clone();
        let mut tour = vec![left.remove(0)];
        while !left.is_empty() {
            let last = *tour.last().expect("not empty");
            let (i, _) = (left.iter().enumerate())
                .min_by(|a, b| d(last, *a.1).total_cmp(&d(last, *b.1)))
                .expect("not empty");
            tour.push(left.remove(i));
        }
        // 2-opt on the round: reverse a stretch whenever that makes it shorter.
        let n = tour.len();
        let mut better = true;
        let mut passes = 0;
        while better && passes < 50 {
            better = false;
            passes += 1;
            for i in 0..n - 1 {
                for j in i + 2..n {
                    let (a, b, c, e) = (tour[i], tour[i + 1], tour[j], tour[(j + 1) % n]);
                    if d(a, c) + d(b, e) + 1e-9 < d(a, b) + d(c, e) {
                        tour[i + 1..=j].reverse();
                        better = true;
                    }
                }
            }
        }
        tour
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_cover_the_map_in_proportion() {
        let mut grid = ZoneGrid::new(10);
        grid.paint((2, 3), (3, 3), true);
        let size = crate::game::atlas::NORMAL_MAP;
        // Cell 2/3 is x 4200..6300, y 4050..5400.
        assert!(grid.contains((5000, 4500), size));
        assert!(grid.contains((8000, 5000), size));
        assert!(!grid.contains((8500, 5000), size));
        assert!(!grid.contains((5000, 3000), size));
        // The far edge belongs to the last cell.
        let mut edge = ZoneGrid::new(10);
        edge.paint((9, 9), (9, 9), true);
        assert!(edge.contains(size, size));
        // One row's neighbours make one rectangle.
        assert_eq!(grid.rects(size), [(4200.0, 4050.0, 8400.0, 5400.0)]);
        let p = grid.inner_point((2, 3), (0.5, 0.5), size);
        assert_eq!(p, (5250, 4725));
        // Cells 2 and 3 of row 3: between their centres.
        assert_eq!(grid.middle(size), Some((6300, 4725)));
        assert_eq!(ZoneGrid::new(10).middle(size), None);
    }

    #[test]
    fn a_default_grid_of_no_resolution_contains_nothing() {
        let grid = ZoneGrid::default();
        assert!(!grid.contains((5000, 4000), crate::game::atlas::NORMAL_MAP));
        assert_eq!(grid.rect((0, 0), (100, 50)), (0.0, 0.0, 100.0, 50.0));
    }

    #[test]
    fn painting_and_erasing_cells_ignores_those_outside_the_grid() {
        let mut grid = ZoneGrid::new(30);
        grid.paint((5, 5), (3, 3), true);
        assert_eq!(grid.cells().count(), 9);
        grid.paint((4, 4), (4, 4), false);
        assert_eq!(grid.cells().count(), 8);
        assert!(!grid.get((4, 4)) && grid.get((3, 3)));
        // Out of the grid is ignored.
        grid.paint((40, 40), (41, 41), true);
        assert_eq!(grid.cells().count(), 8);
    }

    #[test]
    fn a_sorted_round_visits_neighbours_in_turn() {
        let mut grid = ZoneGrid::new(10);
        for x in [0, 9, 1, 8] {
            grid.paint((x, 0), (x, 0), true);
        }
        let round = grid.sorted();
        assert_eq!(round.len(), 4);
        // Neighbours come one after the other: no zig-zag across the map.
        let jumps = (0..4)
            .filter(|&i| round[i].0.abs_diff(round[(i + 1) % 4].0) > 1)
            .count();
        assert_eq!(jumps, 2);
    }
}
