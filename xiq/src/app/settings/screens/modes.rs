//! The size and rate of a screen: what is offered to choose from, and how the
//! page shows it. What is chosen is on trial first ([`super::trial`]).

use super::*;

const CHIP_GAP: u32 = 6;
/// What a name is left of its row at least; chips that need more of it go on
/// lines of their own.
const NAME_W: u32 = 260;

/// A size and rate that is on trial, as the page shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Tried {
    /// Which of the page's screens has it.
    pub screen: usize,
    pub size: (u32, u32),
    pub rate: i32,
    /// Seconds until the one before is back.
    pub left: u64,
    /// The screen has it already.
    pub there: bool,
}

/// What a size is called.
fn called((w, h): (u32, u32)) -> String {
    format!("{w} \u{00d7} {h}")
}

/// The sizes there are, each once, in the order they are told.
pub fn sizes(all: &[ScreenMode]) -> Vec<(u32, u32)> {
    let mut found = Vec::new();
    for mode in all {
        if !found.contains(&mode.size) {
            found.push(mode.size);
        }
    }
    found
}

/// The rates of that size, the fastest first. Of two that are called the same
/// it is the one the screen has, or is to have by itself.
pub fn rates(all: &[ScreenMode], size: (u32, u32)) -> Vec<ScreenMode> {
    let mut of: Vec<ScreenMode> = all.iter().filter(|m| m.size == size).copied().collect();
    of.sort_by_key(|m| (!m.current, !m.usual));
    let mut found: Vec<ScreenMode> = Vec::new();
    for mode in of {
        if !found.iter().any(|m| hertz(m.rate) == hertz(mode.rate)) {
            found.push(mode);
        }
    }
    found.sort_by_key(|m| -m.rate);
    found
}

/// What that size is tried at: the rate that the screen has, if that size has
/// it too, else its fastest.
pub fn at_size(all: &[ScreenMode], size: (u32, u32), rate: i32) -> Option<ScreenMode> {
    let of = rates(all, size);
    of.iter().find(|m| hertz(m.rate) == hertz(rate)).or(of.first()).copied()
}

/// What is lit: the one on trial, or the one it has.
pub fn chosen(pv: &PageView, sel: usize) -> Option<((u32, u32), i32)> {
    let tried = pv.trial.as_ref().filter(|t| t.screen == sel).map(|t| (t.size, t.rate));
    let has = || pv.outs.get(sel)?.modes.iter().find(|m| m.current).map(|m| (m.size, m.rate));
    tried.or_else(has)
}

/// The rows of the screen that is chosen.
pub fn rows(c: &mut Ctx, pv: &PageView, sel: usize) {
    let Some(one) = pv.outs.get(sel) else { return };
    let Some((size, rate)) = chosen(pv, sel).filter(|_| pv.moded) else { return only(c, pv, one) };
    let all = sizes(&one.modes);
    let names: Vec<String> = all.iter().map(|s| called(*s)).collect();
    let usual = one.modes.iter().find(|m| m.usual).map(|m| format!("the screen's own is {}", called(m.size)));
    chips(c, ("Resolution", &usual.unwrap_or_default()), &names, all.iter().position(|s| *s == size), &|k| Act::ScreenSize(k as u8));
    c.also("screen size mode pixels width height 1080p 1440p 4k");

    let all = rates(&one.modes, size);
    let names: Vec<String> = all.iter().map(|m| hertz(m.rate)).collect();
    let on = all.iter().position(|m| hertz(m.rate) == hertz(rate));
    chips(c, ("Refresh rate", "how many pictures a second it shows"), &names, on, &|k| Act::ScreenRate(k as u8));
    c.also("hz hertz fps frames mode 60 120 144 165 240");

    if let Some(tried) = pv.trial.as_ref().filter(|t| t.screen == sel) {
        question(c, tried);
    }
}

/// A screen that can have no other, or an xic that cannot be told.
fn only(c: &mut Ctx, pv: &PageView, one: &One) {
    let y = c.y;
    c.label(y, "Resolution and refresh rate", if pv.moded { "it can have no other" } else { "to choose one needs the newer xic" });
    c.also("hz hertz fps frames screen size mode");
    let said = format!("{}, {}", called(one.px), hertz(one.rate));
    let w = c.fonts.measure(Family::Sans, &said, 13.0, 0.0) + 4;
    c.beside(c.x1 - w, y, ROW_H);
    if let Some(r) = c.vr(c.x1 - w, y, w, ROW_H) {
        c.text(r, &said, N::fg(), 13.0, 0.0, HAlign::Right);
    }
    c.y += ROW_I;
}

/// The name of the row that asks, by which it is brought into sight.
pub const ASKS: &str = "Is it right like this?";

/// Whether it stays. Until the screen has it there is nothing to keep.
fn question(c: &mut Ctx, tried: &Tried) {
    let y = c.y;
    let left = format!("the one before is back in {} s", tried.left);
    c.label(y, ASKS, &left);
    c.button(c.x1 - 100, c.mid(y), 100, SEG_H, "Go back", Act::ScreenBack);
    if tried.there {
        c.button(c.x1 - 100 - 8 - 90, c.mid(y), 90, SEG_H, "Keep it", Act::ScreenKeep);
    }
    c.y += ROW_I;
}

/// One of many, each as wide as its name: beside the row's name if there is
/// room for them, else on lines under it.
fn chips(c: &mut Ctx, (name, sub): (&str, &str), names: &[String], on: Option<usize>, act: &dyn Fn(usize) -> Act) {
    let y = c.y;
    c.label(y, name, sub);
    c.y += ROW_I;
    let wide: Vec<u32> = names.iter().map(|n| c.fonts.measure(Family::Sans, n, 13.0, 0.0) + 24).collect();
    let whole = wide.iter().sum::<u32>() + CHIP_GAP * (wide.len() as u32).saturating_sub(1);
    let beside = whole + NAME_W <= c.x1 - c.x0;
    let (mut x, mut top) = if beside { (c.x1 - whole, c.mid(y)) } else { (c.x0, c.y) };
    for (k, (name, w)) in names.iter().zip(wide).enumerate() {
        if x + w > c.x1 {
            (x, top) = (c.x0, top + (SEG_H + CHIP_GAP) as i32);
        }
        chip(c, Rect::new(x, 0, w, SEG_H), top, name, on == Some(k), act(k));
        x += w + CHIP_GAP;
    }
    if !beside {
        c.y = top + SEG_H as i32 + 10;
    }
}

/// One of them, at `at` but for its top, which may be scrolled away.
fn chip(c: &mut Ctx, at: Rect, top: i32, name: &str, on: bool, act: Act) {
    c.beside(at.x, top, SEG_H);
    let t = act.target();
    let lit = c.anim.get(key_switch(t), on as u8 as f32);
    let Some(r) = c.vr(at.x, top, at.w, at.h) else { return };
    let rest = if c.hover == Some(t) { N::sel_tint() } else { N::track() };
    c.items.push(Item::Panel { rect: r, style: Style::default().bg(mix(rest, N::accent(), lit)).radius(10.0), tag: None });
    c.text(r, name, mix(N::dim_on(&[N::track()]), N::on_accent(), lit), 13.0, 0.0, HAlign::Center);
    c.hit(r, t);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(size: (u32, u32), rate: i32, state: u8) -> ScreenMode {
        ScreenMode { size, rate, current: state & 1 > 0, usual: state & 2 > 0 }
    }

    const FULL: (u32, u32) = (1920, 1080);
    const LOW: (u32, u32) = (1280, 720);

    fn offered() -> Vec<ScreenMode> {
        vec![mode(FULL, 60_000, 3), mode(FULL, 143_981, 0), mode(FULL, 59_940, 0), mode(FULL, 59_939, 0), mode(LOW, 50_000, 0), mode(LOW, 60_000, 0)]
    }

    #[test]
    fn each_size_is_there_once_and_its_rates_from_the_fastest() {
        assert_eq!(sizes(&offered()), [FULL, LOW]);
        let of = |size| rates(&offered(), size).iter().map(|m| m.rate).collect::<Vec<_>>();
        assert_eq!(of(FULL), [143_981, 60_000, 59_940], "two that are called the same are one");
        assert_eq!(of(LOW), [60_000, 50_000]);
        assert!(of((1, 1)).is_empty());
    }

    #[test]
    fn of_two_rates_called_the_same_it_is_the_one_the_screen_has() {
        let all = [mode(FULL, 59_940, 0), mode(FULL, 59_939, 1)];
        assert_eq!(rates(&all, FULL), [all[1]]);
    }

    #[test]
    fn another_size_keeps_the_rate_if_it_has_it() {
        let at = |rate| at_size(&offered(), LOW, rate).map(|m| m.rate);
        assert_eq!((at(50_000), at(60_000), at(143_981)), (Some(50_000), Some(60_000), Some(60_000)));
        assert_eq!(at_size(&offered(), (1, 1), 60_000), None);
    }
}
