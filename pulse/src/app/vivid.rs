//! What the chosen program does, as its page shows it: the figures on their way to what they
//! are, and the last minute of each as a line that goes on evenly.

use std::collections::VecDeque;
use std::net::IpAddr;
use std::sync::Arc;

use super::glide::{go, part};
use crate::body::{Did, LOOK, Pace, Part, Past};
use crate::live::{File, Live, Talk};

/// Seconds that a line shows.
pub const SPAN: f64 = 60.0;
/// How long it is said which file it was in, and with whom it talked.
const SAID: f64 = 4.0;
/// Seconds after which a thread that does no more has lost half of its place in the order.
const SLOW: f32 = 3.0;

/// Which program it is, and which process of it.
pub type Who = (Arc<str>, Option<i32>);

/// A figure and its last minute.
#[derive(Clone, Debug, Default)]
pub struct Trail {
    points: VecDeque<(f64, Option<f32>)>,
    /// What is seen of it, and what it is.
    pub seen: f32,
    to: f32,
    /// How much the height of its line stands for, which glides as well.
    high: f32,
}

impl Trail {
    fn push(&mut self, at: f64, value: f32) {
        if self.points.back().is_some_and(|last| at <= last.0) {
            // somebody set the clock back
            self.points.clear();
        }
        if self.points.is_empty() {
            self.seen = value;
        }
        self.points.push_back((at, Some(value)));
        while self.points.front().is_some_and(|first| first.0 < at - SPAN - 5.0) {
            self.points.pop_front();
        }
        self.to = value;
    }

    /// Takes other points, and goes on from what is seen.
    fn fill(&mut self, points: impl Iterator<Item = (f64, Option<f32>)>) {
        self.points.clear();
        self.points.extend(points);
        self.to = self.points.back().and_then(|last| last.1).unwrap_or(0.0);
        if self.high == 0.0 {
            self.seen = self.to;
        }
    }

    /// Shows what was around a moment, where somebody knows it, and goes to what it was then.
    fn recall(&mut self, points: impl Iterator<Item = (f64, Option<f32>)>, at: f64) {
        let fresh = self.high == 0.0;
        self.fill(points);
        self.to = self.at(at).unwrap_or(0.0);
        if fresh {
            self.seen = self.to;
        }
    }

    /// Goes on, with a line that stands for `least` at least. Answers whether it still goes.
    fn follow(&mut self, part: f32, least: f32) -> bool {
        let most = self.points.iter().filter_map(|point| point.1).fold(least, f32::max) * 1.12;
        let fresh = self.high == 0.0;
        let height = go(&mut self.high, most, if fresh { 1.0 } else { part * 0.6 }, most * 2e-3);
        go(&mut self.seen, self.to, part, self.to.abs() * 2e-3 + least * 5e-3) | height
    }

    pub fn high(&self) -> f32 {
        self.high.max(f32::MIN_POSITIVE)
    }

    /// The points of it, each as high as `of` says.
    pub fn points(&self, of: impl Fn(f32) -> f32) -> Vec<(f64, Option<f32>)> {
        self.points.iter().map(|(at, value)| (*at, value.map(&of))).collect()
    }

    /// What it was at a moment.
    pub fn at(&self, at: f64) -> Option<f32> {
        let next = self.points.iter().position(|point| point.0 >= at)?;
        let ((from, a), (to, b)) = (*self.points.get(next.checked_sub(1)?)?, self.points[next]);
        let (a, b) = (a?, b?);
        Some(a + (b - a) * ((at - from) / (to - from)) as f32)
    }

    /// How much more it is than a minute ago, or since it is known.
    pub fn more(&self) -> f32 {
        self.seen - self.points.iter().find_map(|point| point.1).unwrap_or(self.seen)
    }
}

/// Threads of one name.
#[derive(Clone, Debug)]
pub struct Worker {
    pub name: Arc<str>,
    pub count: u32,
    pub share: f32,
    to: f32,
    /// What it did lately: the order goes by that, so that it does not change all the time.
    lately: f32,
}

impl Worker {
    /// It did something lately.
    pub fn works(&self) -> bool {
        self.lately >= 0.0025
    }
}

/// One process of several, its part of a core and its bytes on their way.
#[derive(Clone, Debug)]
pub struct Member {
    pub pid: i32,
    pub share: f32,
    pub held: f32,
    pub paused: bool,
    to: [f32; 2],
}

/// Somebody it talks to.
#[derive(Clone, Debug)]
pub struct Peer {
    pub peer: IpAddr,
    pub count: u32,
    /// What comes and goes, on its way.
    pub pace: [f32; 2],
    to: Pace,
    lately: f32,
}

#[derive(Default)]
pub struct Vivid {
    of: Option<Who>,
    pub beats: Trail,
    pub held: Trail,
    /// Read and written, and received and sent.
    pub disk: [Trail; 2],
    pub links: [Trail; 2],
    pub card: Trail,
    pub waits: Trail,
    pub wakes: Trail,
    /// What can't be told is not known, and what nobody looked for was not recorded.
    pub knows_traffic: bool,
    pub knows_disk: bool,
    pub knows_card: bool,
    pub workers: Vec<Worker>,
    pub members: Vec<Member>,
    pub peers: Vec<Peer>,
    pub connections: u32,
    /// The file it is in, and who it talks to, and when that was.
    file: Option<(f64, File)>,
    peer: Option<(f64, IpAddr)>,
    last: f64,
    /// How much of it is seen: it comes up when something is known.
    pub there: f32,
}

impl Vivid {
    pub fn is_of(&self, who: &Who) -> bool {
        self.of.as_ref() == Some(who)
    }

    /// Somebody is looked at, maybe again, of whom it is known what was in the last minute up to
    /// `last`.
    pub fn begin(&mut self, who: Who, past: &Past, last: f64) {
        if !self.is_of(&who) {
            *self = Self { of: Some(who), ..Self::default() };
        }
        let fill = |trail: &mut Trail, of: &dyn Fn(&Did) -> Option<f32>| {
            let at = |nth: usize| last - (past.len() - 1 - nth) as f64 * LOOK;
            trail.fill(past.iter().enumerate().map(|(nth, did)| (at(nth), of(did))));
        };
        fill(&mut self.beats, &|did| Some(did.beats));
        fill(&mut self.held, &|did| Some(did.held));
        let [read, written] = &mut self.disk;
        fill(read, &|did| Some(did.traffic?.disk.unwrap_or_default().into));
        fill(written, &|did| Some(did.traffic?.disk.unwrap_or_default().out));
        let [received, sent] = &mut self.links;
        fill(received, &|did| Some(did.traffic?.links.into));
        fill(sent, &|did| Some(did.traffic?.links.out));
        // these are only looked at while somebody is there
        for trail in [&mut self.card, &mut self.waits, &mut self.wakes] {
            trail.fill(std::iter::empty());
        }
        if let Some(did) = past.back() {
            let disk = did.traffic.and_then(|traffic| traffic.disk);
            (self.knows_disk, self.last) = (disk.is_some(), last);
            self.knows_traffic = true;
        }
    }

    /// Shows what the record has of the minute before a moment.
    pub fn recall(&mut self, who: Who, trace: &[(f64, Option<Did>)], at: f64) {
        if !self.is_of(&who) {
            *self = Self { of: Some(who), ..Self::default() };
        }
        // some before it and after it: they say how the curve comes in and goes on
        let first = trace.partition_point(|(moment, _)| *moment < at - SPAN).saturating_sub(2);
        let end = trace.partition_point(|(moment, _)| *moment <= at) + 2;
        let trace = &trace[first..end.min(trace.len())];
        let show = |trail: &mut Trail, of: &dyn Fn(Did) -> Option<f32>| {
            trail.recall(trace.iter().map(|(moment, did)| (*moment, did.and_then(of))), at);
        };
        show(&mut self.beats, &|did| Some(did.beats));
        // who holds nothing was not there
        show(&mut self.held, &|did| Some(did.held).filter(|held| *held > 0.0));
        let disk = |did: Did| did.traffic?.disk;
        let [read, written] = &mut self.disk;
        show(read, &|did| Some(disk(did)?.into));
        show(written, &|did| Some(disk(did)?.out));
        let [received, sent] = &mut self.links;
        show(received, &|did| Some(did.traffic?.links.into));
        show(sent, &|did| Some(did.traffic?.links.out));
        self.card.points.clear();
        let known = |of: &dyn Fn(Did) -> bool| trace.iter().any(|(_, did)| did.is_some_and(of));
        self.knows_traffic = known(&|did| did.traffic.is_some());
        self.knows_disk = known(&|did| disk(did).is_some());
        self.last = at;
    }

    /// Hears of a look at a time on the wall, and how many beats it added and bytes it held then.
    pub fn take(&mut self, at: f64, live: Live, beats: f32, held: f32) {
        self.last = at;
        self.beats.push(at, beats);
        self.held.push(at, held);
        (self.knows_disk, self.knows_card) = (live.disk.is_some(), live.card.is_some());
        self.knows_traffic = true;
        for (trails, pace) in
            [(&mut self.disk, live.disk.unwrap_or_default()), (&mut self.links, live.links)]
        {
            trails[0].push(at, pace.into);
            trails[1].push(at, pace.out);
        }
        self.card.push(at, live.card.unwrap_or(0.0));
        self.waits.push(at, live.waits);
        self.wakes.push(at, live.wakes);
        self.connections = live.connections;
        let recent = |since: f64| at - since < SAID;
        self.file = live.files.into_iter().next().map(|file| (at, file)).or(self.file.take());
        // one is to be read before there is another one
        let stays = self.peer.is_some_and(|(since, _)| at - since < SAID / 2.0);
        let talk = live.talks.first().filter(|talk| talk.pace.into + talk.pace.out > 0.0);
        if !stays && let Some(talk) = talk {
            self.peer = Some((at, talk.peer));
        }
        self.talk(&live.talks);
        self.file.take_if(|(since, _)| !recent(*since));
        self.peer.take_if(|(since, _)| !recent(*since));

        let first = self.workers.is_empty();
        for worker in &mut self.workers {
            worker.to = 0.0;
        }
        let mut gone: Vec<bool> = vec![true; self.workers.len()];
        for thread in live.threads {
            match self.workers.iter().position(|worker| worker.name == thread.name) {
                Some(at) => {
                    (self.workers[at].to, self.workers[at].count) = (thread.share, thread.count);
                    gone[at] = false;
                }
                None => {
                    let (share, lately) =
                        if first { (thread.share, thread.share) } else { (0.0, 0.0) };
                    let (name, count, to) = (thread.name, thread.count, thread.share);
                    self.workers.push(Worker { name, count, share, to, lately });
                    gone.push(false);
                }
            }
        }
        let mut gone = gone.into_iter();
        self.workers.retain(|_| !gone.next().unwrap_or(false));
        let keep = 0.5f32.powf(LOOK as f32 / SLOW);
        for worker in &mut self.workers {
            worker.lately = worker.lately * keep + worker.to * (1.0 - keep);
        }
        // one that did hardly more than another one stays below it
        let rank = |worker: &Worker| (worker.lately * 200.0).round() as i32;
        self.workers.sort_by_key(|worker| std::cmp::Reverse(rank(worker)));
    }

    fn talk(&mut self, talks: &[Talk]) {
        self.peers.retain(|peer| talks.iter().any(|talk| talk.peer == peer.peer));
        let keep = 0.5f32.powf(LOOK as f32 / SLOW);
        for talk in talks {
            let all = talk.pace.into + talk.pace.out;
            match self.peers.iter_mut().find(|peer| peer.peer == talk.peer) {
                Some(peer) => {
                    (peer.count, peer.to) = (talk.count, talk.pace);
                    peer.lately = peer.lately * keep + all * (1.0 - keep);
                }
                None => {
                    let Talk { peer, count, pace: to } = *talk;
                    self.peers.push(Peer { peer, count, pace: [0.0; 2], to, lately: all });
                }
            }
        }
        // twice as much is another rank, and what is hardly anything has none
        let rank = |peer: &Peer| (peer.lately / 500.0).max(1.0).log2() as i32;
        self.peers.sort_by_key(|peer| (std::cmp::Reverse(rank(peer)), peer.peer));
    }

    /// Hears what each of its processes does, on so many cores. The largest stands first: that
    /// does not change all the time.
    pub fn gather(&mut self, parts: &[Part], cores: f32) {
        self.members.retain(|member| parts.iter().any(|part| part.pid == member.pid));
        for part in parts {
            let to = [part.share * cores, part.held.all() as f32];
            match self.members.iter_mut().find(|member| member.pid == part.pid) {
                Some(member) => (member.to, member.paused) = (to, part.paused),
                None => {
                    let ([share, held], pid, paused) = (to, part.pid, part.paused);
                    self.members.push(Member { pid, share, held, paused, to });
                }
            }
        }
        // some more or less is no other place
        let rank = |member: &Member| (member.to[1].max(1.0).log2() * 4.0).round() as i32;
        self.members.sort_by_key(|member| (std::cmp::Reverse(rank(member)), member.pid));
    }

    /// Has all figures go on. Answers whether one still goes.
    pub fn follow(&mut self, seconds: f32) -> bool {
        let part = part(seconds);
        let mut moves = self.beats.follow(part, 4.0) | self.held.follow(part, 1e6);
        for trail in self.disk.iter_mut().chain(&mut self.links) {
            moves |= trail.follow(part, 1e3);
        }
        moves |= self.card.follow(part, 0.1) | self.waits.follow(part, 0.05);
        moves |= self.wakes.follow(part, 20.0);
        for worker in &mut self.workers {
            moves |= go(&mut worker.share, worker.to, part, 5e-4);
        }
        for member in &mut self.members {
            moves |= go(&mut member.share, member.to[0], part, 5e-4);
            moves |= go(&mut member.held, member.to[1], part, member.to[1] * 2e-3);
        }
        for peer in &mut self.peers {
            moves |= go(&mut peer.pace[0], peer.to.into, part, 20.0);
            moves |= go(&mut peer.pace[1], peer.to.out, part, 20.0);
        }
        let there = if self.last > 0.0 { 1.0 } else { 0.0 };
        moves | go(&mut self.there, there, 1.0 - (-seconds * 9.0).exp(), 0.01)
    }

    pub fn file(&self) -> Option<&File> {
        self.file.as_ref().map(|(_, file)| file)
    }

    pub fn peer(&self) -> Option<IpAddr> {
        self.peer.map(|(_, peer)| peer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::Thread;

    fn live(shares: &[(&str, f32)]) -> Live {
        let threads = shares.iter().map(|(name, share)| Thread {
            name: (*name).into(),
            count: 1,
            share: *share,
        });
        Live { threads: threads.collect(), ..Live::default() }
    }

    #[test]
    fn threads_change_places_only_when_one_does_more_for_a_while() {
        let mut vivid = Vivid::default();
        let did = |beats: f32| Did { beats, ..Did::default() };
        vivid.begin(("web".into(), None), &Past::from([did(1.0), did(2.0)]), 100.0);
        vivid.take(100.5, live(&[("main", 0.5), ("pool", 0.1)]), 3.0, 1e6);
        let names = |vivid: &Vivid| -> Vec<String> {
            vivid.workers.iter().map(|worker| worker.name.to_string()).collect()
        };
        vivid.take(101.0, live(&[("pool", 0.6), ("main", 0.3)]), 3.0, 1e6);
        assert_eq!(names(&vivid), ["main", "pool"], "one look is no reason");
        for look in 0..20 {
            let at = 101.5 + f64::from(look) * 0.5;
            vivid.take(at, live(&[("pool", 0.6), ("main", 0.3)]), 3.0, 1e6);
        }
        assert_eq!(names(&vivid), ["pool", "main"]);
        vivid.take(120.0, live(&[("main", 0.3)]), 3.0, 1e6);
        assert_eq!(names(&vivid), ["main"]);
        // the beats of the looks before are there from the start, and between two it is in between
        assert_eq!(vivid.beats.at(99.75), Some(1.5));
        assert_eq!(vivid.beats.at(50.0), None);
    }

    #[test]
    fn figures_and_heights_glide() {
        let mut trail = Trail::default();
        trail.push(1.0, 10.0);
        while trail.follow(0.2, 4.0) {}
        assert!((trail.high() - 11.2).abs() < 1e-3 && trail.seen == 10.0);
        trail.push(1.5, 100.0);
        assert!(trail.follow(0.2, 4.0));
        assert!((20.0..40.0).contains(&trail.seen) && trail.high() < 40.0);
        (0..40).for_each(|n| trail.push(2.0 + f64::from(n) * 2.0, 5.0));
        while trail.follow(0.2, 4.0) {}
        assert!((trail.high() - 5.6).abs() < 0.02, "what is out of sight counts no more");
    }
}
