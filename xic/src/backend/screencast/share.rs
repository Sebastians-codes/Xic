//! A monitor or a window being shared: its pictures are asked of xic as fast as the
//! viewers want them, each drawn straight into a buffer of theirs.

use std::io;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use layout::Size;
use pipewire::parameter::{self, Agreed, Buffers, Count, Picture};
use pipewire::stream::Names;

use super::memory::{self, Memory};
use super::pace::Pace;
use super::screen::{Heard, Picked, Screen, Shape};
use crate::backend::pipewire::{Feed, News};
use crate::backend::poll::PollSet;

/// How soon a buffer is looked for again after viewers held them all: they
/// give them back without a word.
const AGAIN: Duration = Duration::from_millis(1);
/// The most descriptors one message to PipeWire carries.
const MOST_DESCRIPTORS: i32 = 16;
/// The most buffers of a stream.
const MOST_BUFFERS: i32 = 8;

const NAMES: Names<'static> = Names {
    application: "xic",
    stream: "xic-screen",
};

/// What the caller hears of.
#[derive(Debug, PartialEq, Eq)]
pub enum Said {
    /// Viewers find it as this node.
    Named(u32),
    /// The monitor or the window is gone.
    Over,
}

/// The buffers of a stream, by their index there.
struct Made {
    size: (i32, i32),
    /// Their names with xic.
    buffers: Vec<u32>,
    /// The one being drawn into.
    drawing: Option<usize>,
}

pub struct Share {
    screen: Screen,
    picked: Picked,
    pointer: bool,
    /// Until xic says what its pictures are like.
    pipewire: Option<UnixStream>,
    feed: Option<Feed>,
    shape: Shape,
    memory: Memory,
    /// Planes of a buffer in the layout chosen.
    planes: i32,
    agreed: Option<Agreed>,
    made: Option<Made>,
    pace: Pace,
    running: bool,
    /// This session gave a picture: its next comes only with a change.
    captured: bool,
    /// Every buffer was held when one was last wanted.
    held: bool,
}

fn size((w, h): (i32, i32)) -> Size {
    Size { w, h }
}

impl Share {
    /// Shares what was picked from `screen` with who watches at `pipewire`.
    pub fn new(
        mut screen: Screen,
        picked: Picked,
        pointer: bool,
        pipewire: UnixStream,
    ) -> io::Result<Self> {
        screen.capture_picked(pointer)?;
        Ok(Share {
            screen,
            picked,
            pointer,
            pipewire: Some(pipewire),
            feed: None,
            shape: Shape::default(),
            memory: Memory::default(),
            planes: 1,
            agreed: None,
            made: None,
            pace: Pace::default(),
            running: false,
            captured: false,
            held: false,
        })
    }

    pub fn picked(&self) -> &Picked {
        &self.picked
    }

    pub fn watch(&self, polled: &mut PollSet) {
        polled.watch(self.screen.as_fd(), self.screen.unsent());
        if let Some(feed) = &self.feed {
            feed.watch(polled);
        }
    }

    /// When [`Share::turn`] is wanted though nothing arrives.
    pub fn due(&self, now: Duration) -> Option<Duration> {
        if !self.wants() {
            return None;
        }
        Some(match self.held {
            true => now + AGAIN,
            false => self.pace.due(),
        })
    }

    /// Whether another picture is to be asked for, now or later.
    fn wants(&self) -> bool {
        let fits = |m: &Made| m.size == self.shape.size && m.drawing.is_none();
        self.running && !self.screen.waiting() && self.made.as_ref().is_some_and(fits)
    }

    /// Takes in what arrived and goes on. An error ends the share.
    pub fn turn(&mut self, now: Duration, said: &mut Vec<Said>) -> io::Result<()> {
        self.screen.read()?;
        while let Some(heard) = self.screen.hear() {
            self.captured_or_not(heard, now, said)?;
        }
        if let Some(feed) = &mut self.feed {
            feed.read()?;
        }
        while let Some(news) = self.feed.as_mut().map(Feed::hear).transpose()?.flatten() {
            self.news(news, said)?;
        }
        if let Some(feed) = &mut self.feed {
            feed.wake(now)?;
        }
        self.ask(now)
    }

    fn captured_or_not(
        &mut self,
        heard: Heard,
        now: Duration,
        said: &mut Vec<Said>,
    ) -> io::Result<()> {
        let mut drawn = || self.made.as_mut().and_then(|m| m.drawing.take());
        match heard {
            Heard::Monitors | Heard::Picked(_) | Heard::Cancelled => {}
            Heard::Shape(shape) => self.shaped(shape)?,
            Heard::Ready(shown) => {
                self.captured = true;
                if let (Some(index), Some(feed)) = (drawn(), &mut self.feed) {
                    feed.filled(index, shown, now);
                }
            }
            Heard::Failed => {
                if let (Some(index), Some(feed)) = (drawn(), &mut self.feed) {
                    feed.failed(index);
                }
            }
            Heard::Stopped => said.push(Said::Over),
        }
        Ok(())
    }

    fn shaped(&mut self, shape: Shape) -> io::Result<()> {
        let (w, h) = shape.size;
        let resized = self.shape.size != shape.size;
        let picture = Picture {
            width: w as u32,
            height: h as u32,
            rate: (self.picked.refresh.max(1000) as u32).div_ceil(1000),
        };
        memory::plain(size(shape.size))?;
        self.shape = shape;
        if let Some(feed) = &mut self.feed {
            return match resized {
                true => feed.reshape(picture),
                false => Ok(()),
            };
        }
        let Some(socket) = self.pipewire.take() else {
            return Ok(());
        };
        self.memory = Memory::on(self.shape.device);
        let layouts = match self.memory.is_gpu() {
            true => self.shape.modifiers.clone(),
            false => Vec::new(),
        };
        self.feed = Some(Feed::new(socket, NAMES, picture, layouts)?);
        Ok(())
    }

    fn news(&mut self, news: News, said: &mut Vec<Said>) -> io::Result<()> {
        match news {
            News::Named(node) => said.push(Said::Named(node)),
            News::Choose(layouts) => {
                let chosen = self.memory.choose(size(self.shape.size), &layouts);
                self.planes = chosen.map_or(1, |c| c.1);
                if let Some(feed) = &mut self.feed {
                    feed.settle(chosen.map(|c| c.0))?;
                }
            }
            News::Agreed(agreed) => self.describe(agreed)?,
            News::Make(count) => self.make(count)?,
            News::Unset => self.unmake()?,
            News::Running(running) => {
                self.running = running;
                if running {
                    self.afresh()?;
                }
            }
        }
        Ok(())
    }

    fn describe(&mut self, agreed: Agreed) -> io::Result<()> {
        let of = size((agreed.width as i32, agreed.height as i32));
        let (planes, plain) = match agreed.memory {
            parameter::Memory::Plain => {
                let (stride, bytes) = memory::plain(of)?;
                (1, Some((bytes as i32, stride as i32)))
            }
            _ => (self.planes, None),
        };
        let most = MOST_BUFFERS.min(MOST_DESCRIPTORS / planes);
        let count = Count {
            // One a viewer keeps, one on its way there and one being drawn:
            // with two the rate falls to a third, a fourth adds nothing.
            usual: 3,
            least: 3,
            most,
        };
        self.pace = Pace::new(agreed.rate, self.picked.refresh);
        self.agreed = Some(agreed);
        match &mut self.feed {
            Some(feed) => feed.describe(Buffers {
                count,
                planes,
                plain,
            }),
            None => Ok(()),
        }
    }

    fn make(&mut self, count: usize) -> io::Result<()> {
        self.unmake()?;
        let (Some(agreed), Some(feed)) = (&self.agreed, &mut self.feed) else {
            return Ok(());
        };
        let of = (agreed.width as i32, agreed.height as i32);
        let mut all = Vec::with_capacity(count);
        let mut buffers = Vec::with_capacity(count);
        for _ in 0..count {
            let planes = self.memory.make(size(of), &agreed.memory)?;
            let layout = match agreed.memory {
                parameter::Memory::Dmabuf(layout) => layout,
                _ => 0,
            };
            buffers.push(self.screen.buffer(&planes, of, layout)?);
            all.push(planes);
        }
        self.made = Some(Made {
            size: of,
            buffers,
            drawing: None,
        });
        feed.provide(all)?;
        self.afresh()
    }

    fn unmake(&mut self) -> io::Result<()> {
        let Some(made) = self.made.take() else {
            return Ok(());
        };
        self.screen.cancel()?;
        made.buffers
            .into_iter()
            .try_for_each(|b| self.screen.forget(b))
    }

    /// Viewers that have nothing yet get a picture at once, though nothing
    /// in what is shared changes: a new session's first is made without waiting.
    fn afresh(&mut self) -> io::Result<()> {
        if !std::mem::take(&mut self.captured) {
            return Ok(());
        }
        self.screen.cancel()?;
        if let Some(made) = &mut self.made
            && let (Some(index), Some(feed)) = (made.drawing.take(), &mut self.feed)
        {
            feed.failed(index);
        }
        self.screen.capture_picked(self.pointer)
    }

    fn ask(&mut self, now: Duration) -> io::Result<()> {
        self.held = false;
        if !self.wants() || now < self.pace.due() {
            return Ok(());
        }
        let (Some(made), Some(feed)) = (&mut self.made, &mut self.feed) else {
            return Ok(());
        };
        let Some(index) = feed.take() else {
            self.held = true;
            return Ok(());
        };
        let Some(&buffer) = made.buffers.get(index) else {
            return Err(io::Error::other("a buffer nobody made"));
        };
        made.drawing = Some(index);
        self.pace.asked(now);
        self.screen.ask(buffer)
    }
}

#[cfg(test)]
mod tests;
