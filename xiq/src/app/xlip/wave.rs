//! Sound alone, where a clip has pictures: all of it as a wave among the
//! others, on the strip as loud as it is made, and in the player the moments
//! around where one is, to cut between two words. Pure.

use super::mixer::{bar, height, loudest};
use super::view::{Page, Shape};
use super::*;
use crate::ui::render::film::Bars;
use crate::ui::render::path::Icon;
use crate::ui::scene::Item;

/// So much of it is seen in the player, in seconds, and how wide a bar is.
const CLOSE: f64 = 4.0;
const WIDE: u32 = 5;
/// The wave there is no higher.
const HIGH: u32 = 260;

impl Panel {
    /// What is open is sound alone.
    pub(super) fn is_sound(&self) -> bool {
        self.source().is_some_and(|of| of.is_sound())
    }
}

/// Whether that is about what is seen: a picture, or how large its copy is.
pub fn needs_a_picture(act: Act) -> bool {
    let about = matches!(act, Act::Crop | Act::Shape(_) | Act::Whole | Act::FrameBy(_) | Act::AddZoom | Act::Ease(_) | Act::AddText | Act::Write);
    about || matches!(act, Act::Share | Act::Height(_) | Act::Rate(_) | Act::Size(_) | Act::Bits(_) | Act::Exact(_) | Act::TypeSize)
}

/// How loud the edit is from `a` to `b`, all of its tracks together.
fn loud(edit: &Edit, waves: &Waves, length: f64, (a, b): (f64, f64)) -> f32 {
    let each = waves.iter().zip(&edit.voices).filter(|(w, _)| !w.is_empty());
    each.map(|(wave, voice)| height(loudest(wave, a / length, b / length), voice.level((a + b) / 2.0, length))).fold(0.0, f32::max)
}

/// The bars that `span` shows on something `w` wide, each of `wide` seconds
/// from the beginning on: they stay with their places, however it is moved.
fn bars(span: Span, w: u32, wide: f64, length: f64, of: impl Fn(f64, f64) -> (f32, N::Rgba)) -> Bars {
    let px = |seconds: f64| (seconds / span.length() * w as f64) as f32;
    let first = (span.0.max(0.0) / wide).floor();
    let last = (span.1.min(length) / wide - 1e-6).ceil();
    let each = (first as u64..last.max(first) as u64).map(|n| of(n as f64 * wide, (n + 1) as f64 * wide)).collect();
    Bars { from: px(first * wide - span.0), wide: px(wide), each }
}

/// The strip's, in place of small pictures.
pub fn strip(page: &mut Page, p: &Panel, of: &Source, shape: &Shape) {
    let Some(waves) = p.waves() else { return };
    let (edit, span, r) = (p.edit(of), shape.span(of), shape.strip);
    let inner = Rect::new(r.x, r.y + 2, r.w, r.h.saturating_sub(4));
    let bars = bars(span, r.w, bar(span, of.length), of.length, |a, b| (loud(&edit, &waves, of.length, (a, b)), N::accent()));
    page.items.push(Item::Bars { rect: inner, bars });
}

/// All of it at `r`; `far` is how much of it was played.
pub fn small(page: &mut Page, wave: &[f32], r: Rect, far: f64) {
    let wide = r.w as f32 / wave.len().max(1) as f32;
    let color = |k: usize| if (k as f64) < far * wave.len() as f64 { N::accent() } else { N::dot() };
    let each = wave.iter().enumerate().map(|(k, high)| (*high, color(k))).collect();
    page.items.push(Item::Bars { rect: r, bars: Bars { from: 0.0, wide, each } });
}

/// One among the clips, of which `r` is seen; `whole` is how high it is.
pub fn card(page: &mut Page, wave: &[f32], r: Rect, whole: u32) {
    // Not see-through to the rim behind it.
    page.panel(r, N::solid(N::bg()), 10.0);
    page.panel(r, N::hover_tint(), 10.0);
    let high = (whole / 2).min(r.h);
    small(page, wave, Rect::new(r.x + 12, r.y + (r.h - high) / 2, r.w.saturating_sub(24), high), 1.0);
    if r.h == whole && r.w > 90 {
        page.items.push(Item::Icon { rect: Rect::new(r.x + 9, r.y + 9, 14, 14), icon: Icon::Notes, color: N::dim() });
    }
}

/// What the player has at `r`: in the editor the moments around where one is,
/// or looks, else all of it.
pub fn player(page: &mut Page, p: &Panel, of: &Source, r: Rect) {
    page.panel(r, N::hover_tint(), 12.0);
    let high = (r.h * 3 / 5).min(HIGH);
    let band = Rect::new(r.x + 16, r.y + (r.h - high) / 2, r.w - 32, high);
    if !p.has_timeline() {
        if let Some(Some((_, Look::Wave(wave)))) = p.path().and_then(|path| p.found.get(path)) {
            small(page, wave, band, if p.at > 0.0 { p.place() / of.length } else { 1.0 });
        }
        return;
    }
    let (edit, at) = (p.edit(of), p.looked_at());
    let span = Span(at - CLOSE / 2.0, at + CLOSE / 2.0);
    let left_out = blocks::left_out(&edit, of);
    if let Some(waves) = p.waves() {
        let color = |t: f64| match left_out.iter().any(|(a, b)| (*a..*b).contains(&t)) {
            true => N::track(),
            false if t < at => N::accent(),
            false => N::dim(),
        };
        let wide = CLOSE * WIDE as f64 / band.w as f64;
        let bars = bars(span, band.w, wide, of.length, |a, b| (loud(&edit, &waves, of.length, (a, b)), color((a + b) / 2.0)));
        page.items.push(Item::Bars { rect: band, bars });
    }
    let x = |t: f64| band.x + ((t - span.0) / CLOSE * band.w as f64).round().clamp(0.0, band.w as f64) as u32;
    for edge in edit.edges().into_iter().filter(|e| (span.0..span.1).contains(e)) {
        page.panel(Rect::new(x(edge), band.y - 8, 1, band.h + 16), N::accent(), 0.0);
    }
    page.panel(Rect::new(x(at).max(1) - 1, band.y - 14, 2, band.h + 28), N::fg(), 1.0);
}

#[cfg(test)]
mod tests {
    use super::super::tests::{apart, app, drawn, hit, reached, recorded_sound};
    use super::*;
    use crate::services::xlip::sound::Sound;

    fn panel(app: &mut AppState) -> &mut Panel {
        app.xlip.panel.as_mut().unwrap()
    }

    /// One sound of 10 s beside a clip, open in the editor.
    fn editing() -> AppState {
        let mut app = app(1);
        recorded_sound(panel(&mut app));
        app.select_clip(1);
        app.xlip_act(Tab::Edit.act());
        app
    }

    #[test]
    fn it_is_cut_and_mixed_as_a_clip_and_nothing_of_a_picture_is_offered() {
        let mut app = editing();
        let hits = drawn(&app, 1600);
        let there = |act: Act| hits.iter().any(|h| h.target == Target::Clip(act));
        for act in [Act::Strip, Act::Split, Act::Speed(0), Act::Opens(true), Act::AddClips, Act::AddMusic, Act::Lane(0), Act::Board, Act::Copy, Act::Make, Act::Player] {
            assert!(there(act), "{act:?}");
        }
        for act in [Act::Crop, Act::AddZoom, Act::AddText, Act::Share, Act::Blocks(Sort::Texts), Act::Blocks(Sort::Zooms)] {
            assert!(!there(act), "{act:?}");
        }
        let of = panel(&mut app).source().unwrap();
        for key in ["p", "t", "1"] {
            app.xlip_key(Key::Text(key.into()));
            let p = panel(&mut app);
            assert!(p.edit(&of).is_none(&of) && p.pick == Pick::Nothing && p.note.contains("sound alone"), "{key}: {}", p.note);
        }
        panel(&mut app).at = 4.0;
        app.xlip_key(Key::Text("i".into()));
        let p = panel(&mut app);
        assert_eq!((p.edit(&of).start, p.edit(&of).bytes(&of)), (4.0, 6 * 24_000));
        // The board gets it as it was edited, too.
        let (clip, name) = p.sounding().unwrap();
        assert_eq!((clip.edit.kept(), name.as_str()), (vec![(4.0, 10.0)], "Sound"));
        // It ends with what it is, and lies beside what was recorded.
        p.sounds = Some("/m/Recordings".into());
        assert_eq!(app.xlip.place(Goal::Save), Some("/m/Recordings/Shared".into()));
        assert_eq!(free_name(Path::new("/nowhere"), "Sound cut", of.kind()), Path::new("/nowhere/Sound cut.mp3"));
    }

    /// On every screen, wherever xlip stands, with one track or many.
    #[test]
    fn all_of_it_is_inside_and_can_be_reached() {
        for sw in [1280, 1600, 2560] {
            for tracks in [1, 2, 8] {
                let mut app = editing();
                let p = panel(&mut app);
                p.found.values_mut().flatten().for_each(|f| f.0.tracks = (0..tracks).map(|k| format!("Program {k}")).collect());
                p.change(|e, of| {
                    e.cut(5.0, 6.0);
                    e.split(3.0);
                    e.add_song(Path::new("/m/Night Drive.mp3"), 200.0, 3.0, of);
                    e.add_song(Path::new("/m/Dawn.mp3"), 200.0, 4.0, of);
                });
                for pick in [Pick::Nothing, Pick::Part(3.0, 5.0), Pick::Parts(Many::of([0, 1])), Pick::Cut(0), Pick::Cut(1), Pick::Block(Sort::Songs, 0), Pick::Track(0)] {
                    panel(&mut app).pick = pick;
                    let shape = panel(&mut app).shape((sw, 1200), &Default::default());
                    let at = format!("{sw} {tracks} {pick:?}");
                    let hits = drawn(&app, sw);
                    reached(&shape, &hits, &at);
                    apart(&hits, &at);
                }
            }
        }
    }

    #[test]
    fn it_is_joined_with_sound_and_not_with_a_clip() {
        let mut app = editing();
        app.join_act(Act::AddClips);
        panel(&mut app).pick_added(0);
        assert!(panel(&mut app).note.contains("sound alone"));
        app.join_act(Act::AddNone);
        app.select_clip(0);
        app.join_act(Act::AddClips);
        panel(&mut app).pick_added(1);
        let p = panel(&mut app);
        assert!(p.note.contains("music") && p.adding.is_some());
        assert_eq!(p.adding.as_ref().unwrap().number(&p.clips[1].path), None);
    }

    /// The player shows where the pointer is on the strip.
    #[test]
    fn close_up_the_place_looked_at_is_in_the_middle_and_what_is_cut_out_is_dark() {
        let mut app = editing();
        let p = panel(&mut app);
        let path = p.path().unwrap().clone();
        p.heard.put(path, Sound { waves: Arc::new(vec![vec![1.0; 2000]]), loud: Vec::new().into(), beats: Arc::new([]) });
        p.change(|e, _| {
            e.cut(5.0, 6.0);
        });
        p.skim.look(5.0);
        let of = p.source().unwrap();
        let fonts = super::super::tests::fonts();
        let mut page = Page::new(None, &fonts);
        player(&mut page, p, &of, Rect::new(0, 0, 832, 400));
        let bars = page.items.iter().find_map(|i| if let Item::Bars { bars, .. } = i { Some(bars) } else { None }).unwrap();
        let color = |k: usize| bars.each[k].1;
        let middle = bars.each.len() / 2;
        assert_eq!((bars.each.len(), color(middle - 2), color(middle + 2), color(bars.each.len() - 1)), (160, N::accent(), N::track(), N::dim()));
        // At the very beginning there is nothing before it.
        p.skim.look(0.0);
        let mut page = Page::new(None, &fonts);
        player(&mut page, p, &of, Rect::new(0, 0, 832, 400));
        let bars = page.items.iter().find_map(|i| if let Item::Bars { bars, .. } = i { Some(bars) } else { None }).unwrap();
        assert_eq!((bars.each.len(), bars.from), (80, 400.0));
    }

    #[test]
    fn among_the_clips_it_plays_where_it_is_opened() {
        let mut app = editing();
        app.xlip_act(Tab::Clips.act());
        let hits = drawn(&app, 1600);
        assert!(hits.iter().any(|h| h.target == Target::Clip(Act::Board)) && !hits.iter().any(|h| matches!(h.target, Target::Clip(Act::Size(_) | Act::Height(_)))));
        hit(&app, Act::Player);
        assert_eq!(keep::days_left(&panel(&mut app).clips[1], Rules { days: Some(1), gigabytes: None }, u64::MAX / 2), None);
    }
}
