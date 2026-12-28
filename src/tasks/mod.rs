//! Task lists: a card on the board with things to do and how far along they are. Here is what a list is and what can
//! be done to it; how it looks is in `card`, what the mouse does in `hand` and the writing in `write`.
//! Its name is the name of the item.

mod card;
mod hand;
mod write;
pub use card::Spot;
pub use hand::{Hand, widening};
pub use write::{Caret, typing, untouched};

use crate::board::ItemId;
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// What a list without a name is called.
pub const NAMELESS: &str = "Tasks";

/// The number of a task in its list, from 1. The name of the list is written like a task, as number 0.
pub type TaskId = u32;
pub const NAME: TaskId = 0;

/// The picture a task is about. An item with this number and another file in it is not the one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub item: ItemId,
    pub hash: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: TaskId,
    pub text: String,
    #[serde(default)]
    pub done: bool,
    /// Belongs to the nearest one above that is not a subtask.
    #[serde(default)]
    pub sub: bool,
    #[serde(default)]
    pub picture: Option<Link>,
}
impl Task {
    pub fn blank(&self) -> bool {
        self.text.trim().is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Tasks {
    pub tasks: Vec<Task>,
    /// Those that are done are not shown.
    #[serde(default)]
    pub hide: bool,
}

/// A line of text that is pasted in.
#[derive(Debug, PartialEq)]
pub struct Pasted {
    pub text: String,
    pub done: bool,
    pub sub: bool,
}

impl Tasks {
    pub fn at(&self, id: TaskId) -> Option<usize> {
        self.tasks.iter().position(|t| t.id == id)
    }
    pub fn get(&self, id: TaskId) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }
    pub fn get_mut(&mut self, id: TaskId) -> Option<&mut Task> {
        self.tasks.iter_mut().find(|t| t.id == id)
    }
    /// A task with a number of its own, not in the list yet.
    fn fresh(&self, text: String) -> Task {
        Task { id: self.tasks.iter().map(|t| t.id).max().unwrap_or(NAME) + 1, text, ..Default::default() }
    }
    /// Where the subtasks of the task at `n` are.
    fn subs(&self, n: usize) -> Range<usize> {
        let from = n + 1;
        if self.tasks[n].sub {
            return from..from;
        }
        from..from + self.tasks[from..].iter().take_while(|t| t.sub).count()
    }
    /// How many of the subtasks are done, and of how many.
    pub fn parts(&self, n: usize) -> (usize, usize) {
        let subs = self.tasks[self.subs(n)].iter().filter(|t| !t.blank());
        subs.fold((0, 0), |(done, all), t| (done + usize::from(t.done), all + 1))
    }
    /// A task with subtasks is done when they all are, and the first one is never a subtask.
    pub fn tidy(&mut self) {
        if let Some(t) = self.tasks.first_mut() {
            t.sub = false;
        }
        for n in 0..self.tasks.len() {
            let (done, all) = self.parts(n);
            if all > 0 {
                self.tasks[n].done = done == all;
            }
        }
    }
    /// How many are done, and of how many. Counted is what can be done: a task with subtasks counts as those.
    pub fn count(&self) -> (usize, usize) {
        let counted = (0..self.tasks.len()).filter(|n| !self.tasks[*n].blank() && self.parts(*n).1 == 0);
        counted.fold((0, 0), |(done, all), n| (done + usize::from(self.tasks[n].done), all + 1))
    }
    /// How far along it is, 0..1.
    pub fn part(&self) -> f32 {
        let (done, all) = self.count();
        done as f32 / all.max(1) as f32
    }
    /// Its subtasks follow. Gives what changed.
    pub fn toggle(&mut self, id: TaskId) -> Vec<TaskId> {
        let Some(n) = self.at(id) else { return vec![] };
        let to = !self.tasks[n].done;
        let before: Vec<bool> = self.tasks.iter().map(|t| t.done).collect();
        let end = self.subs(n).end;
        for t in &mut self.tasks[n..end] {
            t.done = to;
        }
        self.tidy();
        self.tasks.iter().zip(before).filter(|(t, was)| t.done != *was).map(|(t, _)| t.id).collect()
    }
    /// Take a task out, with its subtasks.
    pub fn take(&mut self, id: TaskId) -> Vec<Task> {
        let Some(n) = self.at(id) else { return vec![] };
        let end = self.subs(n).end;
        let out = self.tasks.drain(n..end).collect();
        self.tidy();
        out
    }
    /// Put in what was taken, here or in another list, above `before` or at the end.
    pub fn put(&mut self, mut block: Vec<Task>, before: Option<TaskId>) {
        let mut n = before.and_then(|b| self.at(b)).unwrap_or(self.tasks.len());
        if block.len() > 1 {
            // never between a task and its subtasks
            while self.tasks.get(n).is_some_and(|t| t.sub) {
                n += 1;
            }
        } else if let Some(t) = block.first_mut() {
            let above = n > 0 && self.tasks[n - 1].sub;
            t.sub = self.tasks.get(n).is_some_and(|t| t.sub) || t.sub && above;
        }
        for t in &mut block {
            if t.id == NAME || self.at(t.id).is_some() {
                t.id = self.fresh(String::new()).id;
            }
            self.tasks.insert(n, std::mem::take(t));
            n += 1;
        }
        self.tidy();
    }
    /// One place up or down, with its subtasks.
    pub fn shift(&mut self, id: TaskId, up: bool) {
        let Some(n) = self.at(id) else { return };
        let (sub, len) = (self.tasks[n].sub, self.subs(n).end - n);
        let to = if up {
            let Some(above) = n.checked_sub(1) else { return };
            // over a whole task with what belongs to it
            if sub { above } else { (0..=above).rev().find(|k| !self.tasks[*k].sub).unwrap_or(0) }
        } else {
            if n + len >= self.tasks.len() {
                return;
            }
            n + if sub { 1 } else { self.subs(n + len).end - (n + len) }
        };
        let block: Vec<Task> = self.tasks.drain(n..n + len).collect();
        self.tasks.splice(to..to, block);
        self.tidy();
    }
    /// In or out, where that is possible.
    pub fn indent(&mut self, id: TaskId, sub: bool) {
        if let Some(n) = self.at(id).filter(|n| *n > 0)
            && (!sub || self.subs(n).is_empty())
        {
            self.tasks[n].sub = sub;
            self.tidy();
        }
    }
    /// Enter: what stands after `at` letters goes to a new task below. At the start of a text there is a new one above.
    /// Gives the one to write in.
    pub fn split(&mut self, id: TaskId, at: usize) -> TaskId {
        let new = self.fresh(String::new());
        let Some(n) = self.at(id) else {
            // from the name to the top of the list
            let first = new.id;
            self.tasks.insert(0, new);
            return first;
        };
        let (head, tail) = cut(&self.tasks[n].text, at);
        if head.is_empty() && !tail.is_empty() {
            let sub = self.tasks[n].sub;
            self.tasks.insert(n, Task { sub, ..new });
            return id;
        }
        let sub = self.tasks[n].sub || !self.subs(n).is_empty();
        let next = new.id;
        self.tasks[n].text = head;
        self.tasks.insert(n + 1, Task { text: tail, sub, ..new });
        self.tidy();
        next
    }
    /// Backspace at the start: it joins the one above, `to`. Gives where in that text the two met.
    pub fn join(&mut self, id: TaskId, to: TaskId) -> usize {
        let Some(n) = self.at(id) else { return 0 };
        let gone = self.tasks.remove(n);
        let Some(t) = self.get_mut(to) else { return 0 };
        let met = t.text.chars().count();
        t.text += &gone.text;
        t.picture = t.picture.take().or(gone.picture);
        self.tidy();
        met
    }
    /// Lines pasted in after `at` letters: the first goes on there, the others are tasks. Gives where to write on.
    pub fn paste(&mut self, id: TaskId, at: usize, lines: Vec<Pasted>) -> (TaskId, usize) {
        let mut lines = lines.into_iter();
        let (Some(n), Some(first)) = (self.at(id), lines.next()) else { return (id, at) };
        let (head, tail) = cut(&self.tasks[n].text, at);
        let sub = self.tasks[n].sub || !self.subs(n).is_empty();
        if head.is_empty() && tail.is_empty() {
            self.tasks[n].done = first.done;
        }
        self.tasks[n].text = head + &first.text;
        let mut last = n;
        for l in lines {
            let new = Task { done: l.done, sub: l.sub || sub, ..self.fresh(l.text) };
            last += 1;
            self.tasks.insert(last, new);
        }
        let end = self.tasks[last].text.chars().count();
        self.tasks[last].text += &tail;
        let last = self.tasks[last].id;
        self.tidy();
        (last, end)
    }
    pub fn clear_done(&mut self) {
        self.tasks.retain(|t| !t.done);
        self.tidy();
    }
    /// Without what nobody wrote anything in.
    pub fn without_blanks(&self) -> Self {
        let keep = (0..self.tasks.len()).filter(|n| !self.tasks[*n].blank() || self.parts(*n).1 > 0);
        let mut out = Self { tasks: keep.map(|n| self.tasks[n].clone()).collect(), hide: self.hide };
        out.tidy();
        out
    }
    /// Nobody has written anything here yet.
    pub fn untouched(&self, name: &str) -> bool {
        name.trim().is_empty() && self.tasks.iter().all(Task::blank)
    }
    /// For other programs.
    pub fn as_text(&self, name: &str) -> String {
        let name = Some(name.trim()).filter(|n| !n.is_empty()).map(str::to_string);
        let line = |t: &Task| format!("{}- [{}] {}", if t.sub { "  " } else { "" }, if t.done { 'x' } else { ' ' }, t.text);
        name.into_iter().chain(self.tasks.iter().filter(|t| !t.blank()).map(line)).collect::<Vec<_>>().join("\n")
    }
}

/// Before and after the letter `at`.
pub fn cut(text: &str, at: usize) -> (String, String) {
    let byte = text.char_indices().nth(at).map_or(text.len(), |c| c.0);
    (text[..byte].to_string(), text[byte..].to_string())
}

/// The tasks in a text from elsewhere: a line each, without what lists are marked with there.
pub fn lines(text: &str) -> Vec<Pasted> {
    let line = |l: &str| {
        let rest = l.trim_start();
        let sub = l.len() - rest.len() > 1 || l.starts_with('\t');
        let number = rest.find(|c: char| !c.is_ascii_digit()).filter(|n| (1..4).contains(n));
        let rest = rest.strip_prefix(['-', '*', '•']).or_else(|| rest[number?..].strip_prefix(['.', ')'])).filter(|r| r.starts_with([' ', '\t'])).map_or(rest, str::trim_start);
        let (rest, done) = match rest.get(..3) {
            Some("[ ]") => (&rest[3..], false),
            Some("[x]" | "[X]") => (&rest[3..], true),
            _ => (rest, false),
        };
        Pasted { text: rest.trim().to_string(), done, sub }
    };
    text.lines().filter(|l| !l.trim().is_empty()).map(line).filter(|l| !l.text.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "a", ">b" is a subtask, "xc" is done.
    fn list(what: &[&str]) -> Tasks {
        let mut out = Tasks::default();
        for (n, t) in what.iter().enumerate() {
            let (sub, t) = t.strip_prefix('>').map_or((false, *t), |t| (true, t));
            let (done, t) = t.strip_prefix('x').map_or((false, t), |t| (true, t));
            out.tasks.push(Task { id: n as TaskId + 1, text: t.into(), done, sub, picture: None });
        }
        out.tidy();
        out
    }
    fn seen(l: &Tasks) -> String {
        l.tasks.iter().map(|t| format!("{}{}{}", if t.sub { ">" } else { "" }, if t.done { "x" } else { "" }, t.text)).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn a_task_with_subtasks_counts_as_those() {
        let mut l = list(&["xa", "b", ">xc", ">d", "", "e"]);
        assert_eq!(l.count(), (2, 4));
        assert_eq!(l.parts(1), (1, 2));
        assert_eq!(l.toggle(4), [2, 4], "the last subtask takes the task along");
        assert_eq!(l.count(), (3, 4));
        l.toggle(2);
        assert_eq!(seen(&l), "xa b >c >d  e");
        l.toggle(2);
        assert_eq!(seen(&l), "xa xb >xc >xd  e");
        assert_eq!(Tasks::default().count(), (0, 0));
    }

    #[test]
    fn a_task_moves_with_its_subtasks_and_never_into_another() {
        let mut l = list(&["a", ">b", "c", ">d", "e"]);
        l.shift(3, true);
        assert_eq!(seen(&l), "c >d a >b e");
        l.shift(3, true);
        assert_eq!(seen(&l), "c >d a >b e");
        l.shift(1, false);
        assert_eq!(seen(&l), "c >d e a >b");
        l.shift(1, false);
        assert_eq!(seen(&l), "c >d e a >b");
        let block = l.take(1);
        l.put(block, Some(4));
        assert_eq!(seen(&l), "c >d a >b e");
        let e = l.take(5);
        l.put(e, Some(4));
        assert_eq!(seen(&l), "c >e >d a >b", "one alone becomes a subtask there");
        let e = l.take(5);
        l.put(e, Some(3));
        assert_eq!(seen(&l), "e c >d a >b");
    }

    #[test]
    fn a_task_from_another_list_gets_a_number_of_its_own() {
        let (mut a, mut b) = (list(&["a", ">b"]), list(&["c", "d"]));
        b.put(a.take(1), None);
        assert_eq!((seen(&a), seen(&b)), (String::new(), "c d a >b".into()));
        assert_eq!(b.tasks.iter().map(|t| t.id).collect::<Vec<_>>(), [1, 2, 3, 4]);
    }

    #[test]
    fn enter_splits_and_backspace_joins() {
        let mut l = list(&["øret", "b"]);
        let new = l.split(1, 1);
        assert_eq!(seen(&l), "ø ret b");
        assert_eq!(l.join(new, 1), 1);
        assert_eq!(seen(&l), "øret b");
        assert_eq!(l.split(1, 0), 1, "at the start there is a new one above, and one writes on in the same");
        assert_eq!(seen(&l), " øret b");
        let mut l = list(&["a", ">b"]);
        l.split(1, 1);
        assert_eq!(seen(&l), "a > >b", "below a task with subtasks comes another of those");
        let mut l = list(&["a"]);
        assert_eq!(l.split(NAME, 3), 2);
        assert_eq!(seen(&l), " a");
        let end = l.split(1, 1);
        assert_eq!(l.at(end), Some(2));
    }

    #[test]
    fn tab_makes_a_subtask_where_that_is_possible() {
        let mut l = list(&["a", "b", ">c"]);
        l.indent(1, true);
        l.indent(2, true);
        assert_eq!(seen(&l), "a b >c", "not the first, and not one with subtasks");
        l.indent(3, false);
        l.indent(2, true);
        assert_eq!(seen(&l), "a >b c");
    }

    #[test]
    fn pasted_lines_are_tasks() {
        let got = lines("- [x] one\n\n- [ ] two\n    * three\n12. four\n-5 degrees\n3D model\nåtte");
        let short: Vec<_> = got.iter().map(|p| (p.text.as_str(), p.done, p.sub)).collect();
        let want = [
            ("one", true, false),
            ("two", false, false),
            ("three", false, true),
            ("four", false, false),
            ("-5 degrees", false, false),
            ("3D model", false, false),
            ("åtte", false, false),
        ];
        assert_eq!(short, want);
        let mut l = list(&["head tail"]);
        assert_eq!(l.paste(1, 5, lines("one\n  two")), (2, 3));
        assert_eq!(seen(&l), "head one >twotail");
        let mut l = list(&["a", "b"]);
        let text = l.as_text(" Name ");
        assert_eq!(text, "Name\n- [ ] a\n- [ ] b");
        l.toggle(1);
        l.clear_done();
        assert_eq!(seen(&l), "b");
    }

    #[test]
    fn pasting_below_a_task_leaves_it_its_subtasks() {
        let mut l = list(&["a", ">b"]);
        l.paste(1, 1, lines("1\n2"));
        assert_eq!(seen(&l), "a1 >2 >b");
        let mut l = list(&["a", ">xb", "c"]);
        let text = l.as_text("");
        let mut again = Tasks::default();
        let first = again.split(NAME, 0);
        again.paste(first, 0, lines(&text));
        assert_eq!(seen(&again), seen(&l), "what is copied can be pasted");
        l.join(3, 2);
        assert_eq!(seen(&l), "xa >xbc");
    }

    #[test]
    fn a_block_from_another_list_goes_after_the_subtasks_there() {
        let (mut a, mut b) = (list(&["a", ">b", ">c"]), list(&["d", ">e", "f"]));
        b.put(a.take(1), Some(2));
        assert_eq!(seen(&b), "d >e a >b >c f");
        let ids: std::collections::HashSet<_> = b.tasks.iter().map(|t| t.id).collect();
        assert_eq!(ids.len(), 6);
    }

    #[test]
    fn blank_tasks_are_not_kept_and_old_files_can_be_read() {
        let l = list(&["a", " ", "", ">b"]);
        assert_eq!(seen(&l.without_blanks()), "a  >b", "the one its subtask belongs to stays");
        assert!(list(&["", " "]).untouched(" ") && !l.untouched("") && !list(&[]).untouched("Name"));
        let read: Tasks = serde_json::from_str(r#"{"tasks":[{"id":1,"text":"a"}]}"#).unwrap();
        assert_eq!(seen(&read), "a");
        let all = serde_json::to_string(&l).unwrap();
        assert_eq!(serde_json::from_str::<Tasks>(&all).unwrap(), l);
    }
}
