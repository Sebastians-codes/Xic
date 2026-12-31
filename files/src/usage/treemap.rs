//! Sizes as tiles that fill a box, each as close to a square as they allow.

use qxtui::Rect;

/// A tile of the area for each of `sizes`, which come the largest first. A row counts for two
/// columns, as a cell is about twice as tall as wide. Sizes too small get an empty tile.
pub fn squarify(sizes: &[u64], area: Rect) -> Vec<Rect> {
    let mut tiles = vec![Rect::new(area.x, area.y, 0, 0); sizes.len()];
    let (mut x, mut y) = (f64::from(area.x), f64::from(area.y) * 2.0);
    let (mut w, mut h) = (f64::from(area.w.max(0)), f64::from(area.h.max(0)) * 2.0);
    let mut left: f64 = sizes.iter().map(|&s| s as f64).sum();
    let mut first = 0;
    while first < sizes.len() && left > 0.0 && w >= 0.5 && h >= 0.5 {
        let scale = w * h / left;
        let side = w.min(h);
        // the worst of a row's tiles, by how far it is from a square
        let worst = |sum: f64, largest: f64, smallest: f64| {
            let (sum, side) = (sum * scale, side * side);
            (side * largest * scale / (sum * sum)).max(sum * sum / (side * smallest * scale))
        };
        let largest = sizes[first] as f64;
        let (mut end, mut sum) = (first + 1, largest);
        while end < sizes.len() && sizes[end] > 0 {
            let next = sizes[end] as f64;
            if worst(sum + next, largest, next) > worst(sum, largest, sizes[end - 1] as f64) {
                break;
            }
            sum += next;
            end += 1;
        }
        let thick = sum * scale / side;
        let mut at = 0.0;
        for n in first..end {
            let long = sizes[n] as f64 * scale / thick;
            let (tx, ty, tw, th) =
                if w >= h { (x, y + at, thick, long) } else { (x + at, y, long, thick) };
            let (left, top) = (tx.round() as i32, (ty / 2.0).round() as i32);
            let (right, bottom) = ((tx + tw).round() as i32, ((ty + th) / 2.0).round() as i32);
            tiles[n] = Rect::new(left, top, right - left, bottom - top);
            at += long;
        }
        if w >= h {
            (x, w) = (x + thick, w - thick);
        } else {
            (y, h) = (y + thick, h - thick);
        }
        left -= sum;
        first = end;
    }
    tiles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_cover_the_box_without_overlap() {
        let area = Rect::new(3, 2, 40, 20);
        let tiles = squarify(&[60, 30, 20, 10, 5, 3, 1, 1], area);
        let mut covered = vec![0; 40 * 20];
        for t in &tiles {
            for y in t.y..t.y + t.h {
                for x in t.x..t.x + t.w {
                    covered[((y - 2) * 40 + x - 3) as usize] += 1;
                }
            }
        }
        assert!(covered.iter().all(|&n| n == 1), "{tiles:?}");
        assert!(tiles[0].w * tiles[0].h > tiles[1].w * tiles[1].h);
    }

    #[test]
    fn nothing_and_no_room_give_empty_tiles() {
        assert!(squarify(&[], Rect::new(0, 0, 9, 9)).is_empty());
        assert_eq!(squarify(&[0, 0], Rect::new(0, 0, 9, 9))[0].w, 0);
        assert_eq!(squarify(&[5], Rect::new(0, 0, 0, 9))[0].w, 0);
    }
}
