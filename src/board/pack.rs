//! New things on a canvas that has something on it already: close around that, in rows, in about the shape of a window.

use super::{GAP, middle_height, union};
use egui::{Pos2, Rect, Vec2, pos2};

/// As much wider than high as rows are elsewhere.
const WIDER: f32 = 1.6;
/// So many of those that are next are tried for a gap, so that the order holds more or less.
const TRIED: usize = 24;

/// Middles for things of these sizes, in order, beside and below what is there. None of what is there moves.
pub fn pack(there: &[Rect], sizes: &[Vec2]) -> Vec<Pos2> {
    let mut out = vec![Pos2::ZERO; sizes.len()];
    let start = union(there.iter().copied()).unwrap_or(Rect::from_min_size(Pos2::ZERO, Vec2::ZERO));
    let room = |s: Vec2| (s.x + GAP) * (s.y + GAP);
    let used = there.iter().map(|r| room(r.size())).sum::<f32>().min(room(start.size()));
    let widest = sizes.iter().map(|s| s.x).fold(start.width(), f32::max);
    let right = start.min.x + widest.max(((used + sizes.iter().map(|s| room(*s)).sum::<f32>()) * WIDER).sqrt());

    let mut taken = there.to_vec();
    let mut left: Vec<usize> = (0..sizes.len()).collect();
    // a row can begin at the top and under everything
    let mut tops: Vec<f32> = there.iter().map(|r| r.max.y + GAP).chain([start.min.y]).collect();
    let mut last = f32::NEG_INFINITY;
    while !left.is_empty() {
        let Some(n) = (0..tops.len()).min_by(|a, b| tops[*a].total_cmp(&tops[*b])) else { break };
        let y = tops.swap_remove(n);
        if y < last + 0.5 {
            continue;
        }
        last = y;
        let tall = left.iter().map(|i| sizes[*i].y).fold(0.0, f32::max);
        // what reaches into the row, with the edge of the canvas as the last
        let mut blocks: Vec<(f32, f32)> =
            taken.iter().filter(|r| r.min.y < y + tall + GAP - 0.5 && r.max.y + GAP - 0.5 > y).map(|r| (r.min.x - GAP, r.max.x + GAP)).chain([(right, f32::INFINITY)]).collect();
        blocks.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut x = start.min.x;
        for (from, to) in blocks {
            while let Some(n) = left.iter().take(TRIED).position(|i| x + sizes[*i].x <= from + 0.5) {
                let i = left.remove(n);
                let r = Rect::from_min_size(pos2(x, y), sizes[i]);
                out[i] = r.center();
                taken.push(r);
                tops.push(r.max.y + GAP);
                x = r.max.x + GAP;
            }
            x = x.max(to);
        }
    }
    out
}

/// What makes something of this size as large as the pictures that are there.
pub fn as_large_as(there: &[Rect], size: Vec2) -> f32 {
    if there.is_empty() {
        return 1.0;
    }
    let height = middle_height(there.iter().map(|r| r.height()));
    super::import_scale(size.x, size.y) * height / super::IMPORT_HEIGHT
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    #[test]
    fn many_new_ones_lie_close_and_cover_nothing() {
        let there = [Rect::from_min_size(pos2(0.0, 35.0), vec2(283.0, 283.0)), Rect::from_min_size(pos2(315.0, 0.0), vec2(286.0, 368.0))];
        for n in [1, 8, 60, 800] {
            let sizes: Vec<Vec2> = (0..n).map(|i| vec2([250.0, 368.0, 540.0, 276.0][i % 4], 368.0)).collect();
            let new: Vec<Rect> = pack(&there, &sizes).iter().zip(&sizes).map(|(c, s)| Rect::from_center_size(*c, *s)).collect();
            let all: Vec<Rect> = there.iter().copied().chain(new).collect();
            for (i, a) in all.iter().enumerate() {
                assert!(all[..i].iter().all(|b| !a.shrink(0.5).intersects(*b)), "{n}: number {i} covers another");
            }
            let b = union(all.iter().copied()).unwrap();
            let full = all.iter().map(|r| r.area()).sum::<f32>() / b.area();
            if n >= 8 {
                assert!((0.9..2.4).contains(&(b.width() / b.height())) && full > 0.6, "{n}: {:?} {full}", b.size());
            }
        }
    }

    #[test]
    fn one_after_the_other_they_fill_the_rows_too() {
        let mut all = vec![Rect::from_min_size(Pos2::ZERO, vec2(200.0, 200.0))];
        for _ in 0..15 {
            let c = pack(&all, &[vec2(200.0, 200.0)])[0];
            all.push(Rect::from_center_size(c, vec2(200.0, 200.0)));
        }
        let b = union(all.iter().copied()).unwrap();
        assert!((0.7..2.4).contains(&(b.width() / b.height())), "{:?}", b.size());
    }
}
