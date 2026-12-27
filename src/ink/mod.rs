//! Drawing with a pen: the strokes on one thing, with everything that ever happened to them. No window, no files.
//!
//! A step is one stroke, or one "clear". Every step points at the one before it, so going back and drawing on starts a
//! new version and the old one stays. Steps are never changed. The undo of the board never touches them.

pub mod bar;
pub mod colour;
pub mod layers;
pub mod pen;
pub mod raster;

use crate::palette::Rgb;
use egui::Rect;
use raster::Shape;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock};

pub type InkId = u64;

/// One line, in the units of what it lies on: pixels of a picture, or the board it was drawn on.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Stroke {
    #[serde(default)]
    pub erase: bool,
    pub size: f32,
    /// 0..1, as are the two below.
    pub hard: f32,
    pub opacity: f32,
    pub flow: f32,
    pub colour: Rgb,
    /// x, y and how hard the pen was pressed.
    #[serde(with = "packed")]
    pub points: Vec<[f32; 3]>,
    #[serde(skip)]
    shape: OnceLock<Shape>,
}

impl Stroke {
    pub fn new(erase: bool, size: f32, hard: f32, opacity: f32, flow: f32, colour: Rgb) -> Self {
        Self { erase, size, hard, opacity, flow, colour, points: vec![], shape: OnceLock::new() }
    }
    pub fn shape(&self) -> &Shape {
        self.shape.get_or_init(|| Shape::of(self))
    }
}

/// Points as text: thousands of numbers written one by one would make every save slow.
mod packed {
    use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD as TEXT};
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(points: &[[f32; 3]], s: S) -> Result<S::Ok, S::Error> {
        let bytes: Vec<u8> = points.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        s.serialize_str(&TEXT.encode(bytes))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<[f32; 3]>, D::Error> {
        let bytes = TEXT.decode(String::deserialize(d)?).map_err(D::Error::custom)?;
        let numbers: Vec<f32> = bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        Ok(numbers.as_chunks::<3>().0.iter().copied().filter(|p| p.iter().all(|v| v.is_finite())).collect())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Step {
    /// None = everything was cleared.
    pub stroke: Option<Arc<Stroke>>,
    pub before: Option<usize>,
    pub round: usize,
}

pub type Strokes = Arc<Vec<Arc<Stroke>>>;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Ink {
    /// Kept when the history was deleted. They lie under every step, and there is no going back past them.
    #[serde(default)]
    base: Vec<Arc<Stroke>>,
    steps: Vec<Step>,
    /// When each time with the pen began, in seconds since 1970.
    rounds: Vec<i64>,
    /// What shows now. None = before the first step.
    head: Option<usize>,
    /// The end of the version we are in.
    tip: Option<usize>,
    #[serde(skip)]
    shown: Strokes,
}

impl Ink {
    pub fn with_base(base: Vec<Arc<Stroke>>) -> Self {
        let mut ink = Self { base, ..Self::default() };
        ink.look();
        ink
    }
    /// From a file: ready for use, or empty if it does not hang together.
    pub fn read(mut self) -> Self {
        let n = self.steps.len();
        let sound = self.steps.iter().enumerate().all(|(i, s)| s.before.is_none_or(|b| b < i) && s.round < self.rounds.len());
        if !sound || self.head.is_some_and(|h| h >= n) || self.tip.is_none_or(|t| t >= n) && n > 0 || self.head.is_some() && !self.line().contains(&self.head.unwrap_or(0)) {
            log::warn!("a drawing could not be read whole");
            let all: Vec<_> = self.steps.into_iter().filter_map(|s| s.stroke).collect();
            return Self::with_base(self.base.into_iter().chain(all).collect());
        }
        self.look();
        self
    }
    fn look(&mut self) {
        let mut out = vec![];
        let mut n = self.head;
        while let Some(s) = n.map(|n| &self.steps[n]) {
            let Some(stroke) = &s.stroke else { break };
            out.push(stroke.clone());
            n = s.before;
        }
        if n.is_none() {
            out.extend(self.base.iter().rev().cloned());
        }
        out.reverse();
        self.shown = Arc::new(out);
    }

    /// The strokes that show, first to last. The same list as long as nothing changes.
    pub fn shown(&self) -> &Strokes {
        &self.shown
    }
    pub fn blank(&self) -> bool {
        self.shown.is_empty()
    }
    pub fn head(&self) -> Option<usize> {
        self.head
    }
    pub fn step(&self, n: usize) -> &Step {
        &self.steps[n]
    }
    pub fn began(&self, round: usize) -> i64 {
        self.rounds[round]
    }
    pub fn has_history(&self) -> bool {
        !self.steps.is_empty()
    }
    pub fn has_base(&self) -> bool {
        !self.base.is_empty()
    }
    fn way_to(&self, end: Option<usize>) -> Vec<usize> {
        let mut out: Vec<usize> = std::iter::successors(end, |n| self.steps[*n].before).collect();
        out.reverse();
        out
    }
    /// The steps of the version we are in, also those after `head`.
    pub fn line(&self) -> Vec<usize> {
        self.way_to(self.tip)
    }
    /// How many steps the version has that ends at `end`.
    pub fn length(&self, end: usize) -> usize {
        self.way_to(Some(end)).len()
    }
    /// Around every stroke of this version, so that a frame stays still while one goes back and forth.
    pub fn bounds(&self) -> Option<Rect> {
        let line = self.line();
        let steps = line.iter().filter_map(|n| self.steps[*n].stroke.as_ref());
        crate::board::union(self.base.iter().chain(steps).filter(|s| !s.erase).map(|s| s.shape().bounds))
    }

    /// Each time the pen is taken up is a round of its own.
    pub fn start_round(&mut self, time: i64) -> usize {
        self.rounds.push(time);
        self.rounds.len() - 1
    }
    pub fn add(&mut self, stroke: Option<Arc<Stroke>>, round: usize) {
        self.steps.push(Step { stroke, before: self.head, round });
        self.head = Some(self.steps.len() - 1);
        self.tip = self.head;
        self.look();
    }
    pub fn go_to(&mut self, step: Option<usize>) {
        if step.is_none_or(|n| n < self.steps.len()) {
            self.head = step;
            self.look();
        }
    }
    /// One step back or on. False = there is none.
    pub fn go(&mut self, on: bool) -> bool {
        let line = self.line();
        let at = self.head.and_then(|h| line.iter().position(|n| *n == h)).map_or(0, |n| n + 1);
        let to = if on { at + 1 } else { at.wrapping_sub(1) };
        if to > line.len() {
            return false;
        }
        self.go_to(to.checked_sub(1).map(|n| line[n]));
        true
    }
    /// The other ways it went on from the step before `n`, the newest last.
    pub fn others(&self, n: usize) -> Vec<usize> {
        (0..self.steps.len()).filter(|i| *i != n && self.steps[*i].before == self.steps[n].before).collect()
    }
    /// The last thing done in the version that starts with `n`.
    pub fn end_of(&self, n: usize) -> usize {
        let mut inside = vec![false; self.steps.len()];
        inside[n] = true;
        let mut last = n;
        for i in n + 1..self.steps.len() {
            if self.steps[i].before.is_some_and(|b| inside[b]) {
                inside[i] = true;
                last = i;
            }
        }
        last
    }
    pub fn enter(&mut self, n: usize) {
        self.tip = Some(self.end_of(n));
        self.go_to(self.tip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn dot(x: f32) -> Arc<Stroke> {
        let mut s = Stroke::new(false, 4.0, 1.0, 1.0, 1.0, [255, 0, 0]);
        s.points = vec![[x, 0.0, 1.0], [x + 10.0, 0.0, 1.0]];
        Arc::new(s)
    }
    fn at(ink: &Ink) -> Vec<f32> {
        ink.shown().iter().map(|s| s.points[0][0]).collect()
    }

    #[test]
    fn going_back_and_drawing_on_keeps_the_old_version() {
        let mut ink = Ink::default();
        let first = ink.start_round(1);
        for x in [1.0, 2.0, 3.0] {
            ink.add(Some(dot(x)), first);
        }
        assert!(ink.go(false) && ink.go(false));
        assert_eq!((at(&ink), ink.line().len()), (vec![1.0], 3));
        let second = ink.start_round(2);
        ink.add(Some(dot(9.0)), second);
        assert_eq!((at(&ink), ink.line()), (vec![1.0, 9.0], vec![0, 3]));
        assert!(!ink.go(true), "nothing comes after the newest");
        let others = ink.others(3);
        assert_eq!(others, [1]);
        ink.enter(others[0]);
        assert_eq!(at(&ink), [1.0, 2.0, 3.0]);
        while ink.go(false) {}
        assert!(ink.blank() && ink.head().is_none());
        assert!(ink.go(true));
        assert_eq!(at(&ink), [1.0]);
    }

    #[test]
    fn clearing_is_a_step_and_what_was_kept_stays_under_the_history() {
        let mut ink = Ink::with_base(vec![dot(5.0)]);
        assert!(!ink.go(false) && !ink.go(true));
        let r = ink.start_round(1);
        ink.add(Some(dot(6.0)), r);
        assert_eq!(at(&ink), [5.0, 6.0]);
        ink.add(None, r);
        assert!(ink.blank());
        ink.add(Some(dot(7.0)), r);
        assert_eq!(at(&ink), [7.0]);
        while ink.go(false) {}
        assert_eq!(at(&ink), [5.0]);
    }

    #[test]
    fn it_reads_back_as_it_was_written() {
        let mut ink = Ink::default();
        let r = ink.start_round(1_700_000_000);
        ink.add(Some(dot(1.25)), r);
        ink.add(None, r);
        ink.go(false);
        let back: Ink = serde_json::from_str(&serde_json::to_string(&ink).unwrap()).unwrap();
        let back = back.read();
        assert_eq!((at(&back), back.line(), back.head()), (vec![1.25], vec![0, 1], Some(0)));
        assert_eq!(back.shown()[0].points, ink.shown()[0].points);
        // a file that does not hang together still shows what was drawn
        let odd = r#"{"steps":[{"stroke":null,"before":7,"round":0}],"rounds":[],"head":3,"tip":3}"#;
        assert!(serde_json::from_str::<Ink>(odd).unwrap().read().blank());
    }
}
