//! Where the icons of the dock stand, at rest and while they grow under the pointer.

/// Below an icon; the dot of a running program goes here.
pub const FOOT: f32 = 11.0;
const GAP: f32 = 8.0;
const PAD: f32 = 9.0;
/// Extra room for a dividing line.
const LINE: f32 = 13.0;
const REACH: f32 = 130.0;
const GROW: f32 = 0.55;

/// Height of the glass that icons of this size stand on.
pub fn shelf(icon: f32) -> f32 {
    icon + 18.0
}

pub struct Row {
    /// Left edge and side of every icon.
    pub at: Vec<(f32, f32)>,
    pub width: f32,
}

/// `breaks`: there is a line before these.
pub fn row(scales: &[f32], breaks: &[usize], icon: f32) -> Row {
    let mut x = PAD;
    let mut at = vec![];
    for (i, s) in scales.iter().enumerate() {
        if i > 0 {
            // The gap grows with an icon that is just coming.
            x += GAP * s.min(1.0) + if breaks.contains(&i) { LINE } else { 0.0 };
        }
        at.push((x, icon * s));
        x += icon * s;
    }
    Row { at, width: x + PAD }
}

/// How large an icon is that rests this far from the pointer.
pub fn size(distance: f32) -> f32 {
    let near = (1.0 - distance.abs() / REACH).max(0.0);
    1.0 + GROW * near * near * (3.0 - 2.0 * near)
}

/// Where the point `p` of the resting row is now. The dock is moved so that this stays under
/// the pointer: what one points at never slides away.
pub fn carry(rest: &Row, now: &Row, p: f32) -> f32 {
    let mut moved = 0.0;
    for (r, n) in rest.at.iter().zip(&now.at) {
        if p < r.0 {
            return n.0 - (r.0 - p);
        }
        if p <= r.0 + r.1 {
            return n.0 + (p - r.0) * n.1 / r.1;
        }
        moved = n.0 + n.1 - r.0 - r.1;
    }
    p + moved
}

#[cfg(test)]
mod tests {
    use super::*;
    const ICON: f32 = 44.0;
    #[test]
    fn icons_grow_around_the_pointer_without_jumps() {
        let rest = row(&[1.0; 6], &[4], ICON);
        assert_eq!(rest.width, 2.0 * PAD + 6.0 * ICON + 5.0 * GAP + LINE);
        assert_eq!(carry(&rest, &rest, 123.0), 123.0);
        let mut last = f32::MIN;
        for p in 0..rest.width as i32 {
            let p = p as f32;
            let scales: Vec<f32> = rest.at.iter().map(|a| size(a.0 + a.1 / 2.0 - p)).collect();
            let now = row(&scales, &[4], ICON);
            assert!(now.width >= rest.width);
            // The icon under the pointer at rest is still the one under it.
            let q = carry(&rest, &now, p);
            for (r, n) in rest.at.iter().zip(&now.at) {
                assert_eq!(p >= r.0 && p <= r.0 + r.1, q >= n.0 - 0.001 && q <= n.0 + n.1 + 0.001);
            }
            // The left edge of the dock moves smoothly.
            let left = p - q;
            assert!(last == f32::MIN || (left - last).abs() < 1.5, "{left} {last}");
            last = left;
        }
        assert!((size(0.0) - 1.55).abs() < 1e-6 && size(500.0) == 1.0);
    }
}
