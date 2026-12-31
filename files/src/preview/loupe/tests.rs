use qxtui::render::CellBuffer;
use qxtui::terminal::pictures::{Format, Pictures};
use qxtui::{Color, Rect};

use super::*;

const CELL: [f32; 2] = [1.0, 1.0];

fn room(w: i32, h: i32) -> Room {
    Room { size: Size::new(w, h), home: [w as f32 / 2.0, h as f32 / 2.0], grid: CELL, scale: 1.0 }
}

#[test]
fn a_picture_fits_its_room_and_a_small_one_keeps_its_size() {
    assert_eq!(fitted([4000.0, 2000.0], room(1000, 800)), Size::new(1000, 500));
    assert_eq!(fitted([1000.0, 4000.0], room(1000, 800)), Size::new(200, 800));
    assert_eq!(fitted([300.0, 200.0], room(1000, 800)), Size::new(300, 200));
}

#[test]
fn a_picture_is_as_sharp_as_the_larger_room_it_moves_to() {
    let pictures = Pictures::default();
    pictures.give_up_waiting();
    let (id, frames) = pictures.video(Size::new(8, 8), Format::Rgba);
    // how many changes from dark to bright there are along its second row
    let stripes = || {
        let (mut buffer, all) = (CellBuffer::new(8, 4), Rect::new(0, 0, 8, 4));
        pictures.paint(&mut buffer, all, id, all, Color::rgb(0, 0, 0));
        let bright: Vec<bool> = (0..8).map(|x| buffer.get(x, 1).unwrap().bg.g() > 128).collect();
        bright.windows(2).filter(|two| two[0] != two[1]).count()
    };
    let bytes = (0..64).flat_map(|n| [[0, 0, 0, 255], [255; 4]][n % 2]).collect();
    let level = Level { size: Size::new(8, 8), bytes };
    let small = Loupe::new([8.0, 8.0], room(2, 2), level, Laid::default());
    let loupe = small.moved(room(8, 8));
    let (sender, seen) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(|| loupe.show(frames, move || sender.send(()).unwrap()));
        let is_seen = seen.recv_timeout(Duration::from_secs(5));
        let since = Instant::now();
        while stripes() < 7 && since.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        loupe.stop();
        assert_eq!((is_seen, stripes()), (Ok(()), 7));
    });
}
