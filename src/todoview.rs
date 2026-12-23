//! The "Дела" tab: the nearest events (a big card with the next one, a list, a box where a phrase like "завтра 15:30 Созвон"
//! is typed) and the list of tasks and notes (round check boxes, a box for a new one).
//!
//! Platform independent. The Windows layer gives the keyboard to the boxes (characters and keys), keeps the files
//! (`todos_text`, `events_text`) and plays the sound of a reminder. The layout, the colours and the animations come from the
//! PowerShell island (the `mTodo` grid of `Island.xaml`, `New-EventRow`, `New-TodoRow`, `Refresh-Hero` ...).

use crate::calendar::*;
use crate::draw::*;
use crate::field::{Field, FieldOut, Key, Mods, BOX_H};
use crate::text::Fonts;
use crate::tween::{Ease, Tween};
use crate::widgets::*;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use tiny_skia::*;

pub const W: f32 = 608.0;
pub const H: f32 = 436.0;

const ASC: f32 = 1.079;
const LINE: f32 = 1.33;

// ---- layout (DIP, from the top left corner of the section): two columns of 296 with 16 between them ----
const LABEL_H: f32 = 10.5 * LINE;
const COL_W: f32 = 296.0;
const COL2_X: f32 = 312.0;
const TOP: f32 = LABEL_H + 8.0;
/// the big card: border 1, padding 18 / 14 / 18 / 15, three lines of text
const HERO_H: f32 = 1.0 + 14.0 + 12.0 * LINE + 4.0 + 19.0 * LINE + 3.0 + 11.5 * LINE + 15.0 + 1.0;
const EV_Y: f32 = TOP + HERO_H + 10.0;
const IN_Y: f32 = H - BOX_H;
const EV_H: f32 = IN_Y - 8.0 - EV_Y;
const EV_IN: Rect4 = (0.0, IN_Y, COL_W, BOX_H);
const TD_IN: Rect4 = (COL2_X, IN_Y, COL_W, BOX_H);
const TD_CARD: Rect4 = (COL2_X, TOP, COL_W, IN_Y - 8.0 - TOP);
/// the list inside the card: border 1 + padding 8 / 8 / 8 / 4
const TD_L: Rect4 = (COL2_X + 9.0, TOP + 9.0, COL_W - 18.0, IN_Y - 8.0 - TOP - 14.0);
const WHEEL_STEP: f32 = 48.0;

/// a row of an event: padding 8 + a line of 12.5, and 5 under it
const EV_ROW_H: f32 = 16.0 + 12.5 * LINE;
const EV_STEP: f32 = EV_ROW_H + 5.0;
const EV_X: Rect4 = (COL_W - 6.0 - 22.0, (EV_ROW_H - 22.0) / 2.0, 22.0, 22.0);
const EV_WHEN_W: f32 = 86.0;
/// the check box, the text and the "x" of a task
const CHK: f32 = 30.0;
const TD_TXT_W: f32 = COL_W - 18.0 - CHK - 24.0 - 12.0;
const MAX_EVENTS: usize = 60;
const MAX_TODOS: usize = 80;
const SHOWN_EVENTS: usize = 10;

const GREEN: [u8; 3] = [48, 209, 88];
const ORANGE: [u8; 4] = [255, 159, 10, 255];
const RED: [u8; 4] = [255, 69, 58, 255];

fn inside(r: Rect4, x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

fn q(v: f32) -> i32 {
    (v * 512.0).round() as i32
}

/// What the pointer is over in this tab.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TodoHit {
    EvField,
    TdField,
    /// the round box of a task
    Check(usize),
    /// the "x" of a task
    TdDel(usize),
    /// the "x" of an event
    EvDel(usize),
}

/// What the tab asks the rest of the island to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TodoEvent {
    /// tasks or events changed: they have to be written to the disk
    Save,
    /// text for the clipboard
    Clip(String),
    /// the user is done typing (Esc in an empty box): the keyboard goes back to the program that had it
    Release,
}

/// A reminder that is due: the text for the pill and whether the event starts right now (a louder sound).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reminder {
    pub text: String,
    pub now: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    Ev,
    Td,
}

struct TRow {
    id: String,
    text: String,
    done: bool,
    /// the text cut into lines of the width of the column
    lines: Vec<String>,
    y: f32,
    h: f32,
    /// 0 = open, 1 = done (the green fill, the check, the pale text)
    done_a: Tween,
    alpha: Tween,
    dy: Tween,
    dx: Tween,
    gone: Option<f32>,
    chk: Btn,
    del: Btn,
    x_a: Tween,
    hov: bool,
}

/// Where an event comes from: typed here, or the calendar by link (with a time, or the whole day).
const OWN: u8 = 0;
const TIMED: u8 = 1;
const ALL_DAY: u8 = 2;

fn row_key(t: Mins, name: &str, from: u8) -> String {
    format!("{}|{}|{}", to_text(t), name, from)
}

fn row_when(t: Mins, from: u8, now: Mins) -> String {
    if from == ALL_DAY {
        fmt_day(t, now)
    } else {
        fmt_short(t, now)
    }
}

struct ERow {
    /// `OWN`, `TIMED` or `ALL_DAY`: only our own events have the "x"
    from: u8,
    key: String,
    t: Mins,
    name: String,
    when: String,
    y: f32,
    alpha: Tween,
    dy: Tween,
    dx: Tween,
    gone: Option<f32>,
    del: Btn,
    x_a: Tween,
    hov: bool,
}

#[derive(Clone, PartialEq)]
struct Hero {
    key: String,
    head: String,
    head_col: [u8; 4],
    title: String,
    when: String,
}

pub struct TodoView {
    todos: Vec<TRow>,
    /// our own events, sorted by time
    events: Vec<(Mins, String)>,
    /// the events of the calendar by link: time, name, whole day (not saved, cannot be removed here)
    imported: Vec<(Mins, String, bool)>,
    ev_rows: Vec<ERow>,
    hero: Hero,
    hero_a: Tween,
    hero_k: Tween,
    /// the error in the big card is shown until this time (seconds of `clock`)
    err_until: f32,
    ev_in: Field,
    td_in: Field,
    focus: Option<Which>,
    ev_scroll: f32,
    td_scroll: f32,
    now: Option<Now>,
    clock: f32,
    resort: Option<f32>,
    next_id: u64,
    notified: HashSet<String>,
    out: Vec<TodoEvent>,
}

// ------------------------------------------------------------------------------------------------ files

fn one_line(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_string()
}

impl TodoView {
    pub fn new() -> TodoView {
        TodoView {
            todos: Vec::new(),
            events: Vec::new(),
            imported: Vec::new(),
            ev_rows: Vec::new(),
            hero: Hero { key: "#".into(), head: String::new(), head_col: [255, 255, 255, 160], title: String::new(), when: String::new() },
            hero_a: Tween::new(1.0),
            hero_k: Tween::new(1.0),
            err_until: 0.0,
            ev_in: Field::new(160),
            td_in: Field::new(160),
            focus: None,
            ev_scroll: 0.0,
            td_scroll: 0.0,
            now: None,
            clock: 0.0,
            resort: None,
            next_id: 1,
            notified: HashSet::new(),
            out: Vec::new(),
        }
    }

    /// What is kept in the file of tasks: `id <tab> 1 or 0 <tab> text`, one per line.
    pub fn todos_text(&self) -> String {
        let mut s = String::new();
        for r in self.todos.iter().filter(|r| r.gone.is_none()) {
            s.push_str(&format!("{}\t{}\t{}\n", r.id, if r.done { 1 } else { 0 }, one_line(&r.text)));
        }
        s
    }

    /// What is kept in the file of events: `2026-12-17T15:30 <tab> name`, one per line.
    pub fn events_text(&self) -> String {
        let mut s = String::new();
        for (t, n) in &self.events {
            s.push_str(&format!("{}\t{}\n", to_text(*t), one_line(n)));
        }
        s
    }

    /// Reads the two files (a broken line is skipped).
    pub fn load(&mut self, fonts: &mut Fonts, todos: &str, events: &str) {
        self.todos.clear();
        for l in todos.lines() {
            let mut p = l.splitn(3, '\t');
            let (Some(id), Some(d), Some(t)) = (p.next(), p.next(), p.next()) else { continue };
            let t = one_line(t);
            if t.is_empty() || id.is_empty() {
                continue;
            }
            if let Ok(n) = u64::from_str_radix(id, 16) {
                self.next_id = self.next_id.max(n + 1);
            }
            let row = TRow::new(fonts, id.to_string(), t.chars().take(160).collect(), d == "1");
            self.todos.push(row);
        }
        self.todos.truncate(MAX_TODOS);
        self.layout_todos();
        self.events.clear();
        for l in events.lines() {
            let Some((t, n)) = l.split_once('\t') else { continue };
            let (Some(t), n) = (from_text(t), one_line(n)) else { continue };
            if !n.is_empty() {
                self.events.push((t, n));
            }
        }
        self.events.sort();
        let cut = self.events.len().saturating_sub(MAX_EVENTS);
        self.events.drain(..cut);
        self.sync_events(false);
        self.refresh_hero(false);
    }

    fn new_id(&mut self) -> String {
        let id = format!("{:08x}", self.next_id);
        self.next_id += 1;
        id
    }

    // ------------------------------------------------------------------------------------------ time, events, reminders

    /// The local time (once a second). Returns the reminders that are due.
    pub fn set_now(&mut self, n: Now) -> Vec<Reminder> {
        let changed = self.now != Some(n);
        self.now = Some(n);
        if !changed {
            return Vec::new();
        }
        self.sync_events(false);
        self.refresh_hero(true);
        self.reminders(n)
    }

    /// The events of the calendar by link (an empty list = no calendar).
    pub fn set_imported(&mut self, list: Vec<(Mins, String, bool)>) {
        if list == self.imported {
            return;
        }
        self.imported = list;
        self.sync_events(false);
        self.refresh_hero(true);
    }

    /// 5 minutes before an event and at its start.
    fn reminders(&mut self, now: Now) -> Vec<Reminder> {
        let mut out = Vec::new();
        let timed = self.imported.iter().filter(|e| !e.2).map(|e| (&e.0, &e.1));
        for (t, n) in self.events.iter().map(|e| (&e.0, &e.1)).chain(timed) {
            let secs = (*t - now.mins) * 60 - now.secs as i64;
            let mins = secs as f32 / 60.0;
            if mins > 5.5 || mins < -3.0 {
                continue;
            }
            let name: String = if n.chars().count() > 26 { n.chars().take(25).collect::<String>() + "…" } else { n.clone() };
            let key = format!("{}|{}", to_text(*t), n);
            if mins <= 0.0 {
                if self.notified.insert(format!("{}|now", key)) {
                    out.push(Reminder { text: format!("Сейчас · {}", name), now: true });
                }
            } else if mins <= 5.0 && self.notified.insert(format!("{}|pre", key)) {
                out.push(Reminder { text: format!("Через {} мин · {}", mins.ceil() as i32, name), now: false });
            }
        }
        if self.notified.len() > 300 {
            self.notified.clear();
        }
        out
    }

    /// The events that are still to come, the nearest first: time, name, where from.
    fn coming(&self) -> Vec<(Mins, String, u8)> {
        let Some(n) = self.now else {
            return Vec::new();
        };
        let own = self.events.iter().filter(|(t, _)| upcoming(*t, n.mins)).map(|(t, name)| (*t, name.clone(), OWN));
        let today = n.mins.div_euclid(1440);
        let other = self
            .imported
            .iter()
            .filter(|(t, _, whole)| if *whole { t.div_euclid(1440) >= today } else { upcoming(*t, n.mins) })
            .map(|(t, name, whole)| (*t, name.clone(), if *whole { ALL_DAY } else { TIMED }));
        let mut all: Vec<_> = own.chain(other).collect();
        all.sort();
        all
    }

    /// Brings the list of rows in line with the events: our own events that ended 6 hours ago are forgotten, the nearest one
    /// lives in the big card, the next ten are rows. New rows pop in, the ones that are not needed slide out.
    fn sync_events(&mut self, pop_all: bool) {
        let Some(now) = self.now else {
            return;
        };
        let before = self.events.len();
        self.events.retain(|(t, _)| *t > now.mins - 360);
        if self.events.len() != before {
            self.out.push(TodoEvent::Save);
        }
        let want: Vec<(Mins, String, u8)> = self.coming().into_iter().skip(1).take(SHOWN_EVENTS).collect();
        let keys: Vec<String> = want.iter().map(|(t, n, f)| row_key(*t, n, *f)).collect();
        for r in self.ev_rows.iter_mut() {
            if r.gone.is_none() && !keys.contains(&r.key) {
                r.leave();
            }
        }
        let mut fresh = 0;
        for ((t, n, from), key) in want.iter().zip(&keys) {
            if let Some(r) = self.ev_rows.iter_mut().find(|r| r.gone.is_none() && r.key == *key) {
                r.when = row_when(*t, *from, now.mins);
                continue;
            }
            let mut row = ERow::new(key.clone(), *t, n.clone(), row_when(*t, *from, now.mins));
            row.from = *from;
            if pop_all || self.hero.key != "#" {
                row.pop(fresh);
            }
            fresh += 1;
            self.ev_rows.push(row);
        }
        self.ev_rows.sort_by(|a, b| (a.t, &a.name).cmp(&(b.t, &b.name)));
        let mut y = 0.0;
        for r in self.ev_rows.iter_mut() {
            r.y = y;
            y += EV_STEP;
        }
        self.ev_scroll = self.ev_scroll.clamp(0.0, self.ev_max_scroll());
    }

    fn ev_max_scroll(&self) -> f32 {
        (self.ev_rows.len() as f32 * EV_STEP - EV_H).max(0.0)
    }

    fn td_max_scroll(&self) -> f32 {
        let total: f32 = self.todos.iter().map(|r| r.h + 2.0).sum();
        (total - TD_L.3).max(0.0)
    }

    /// The big card: the next event, or what to do about having none.
    fn refresh_hero(&mut self, animate: bool) {
        if self.err_until > self.clock {
            return;
        }
        let Some(now) = self.now else {
            return;
        };
        let next = self.coming().into_iter().next();
        let green = [GREEN[0], GREEN[1], GREEN[2], 255];
        let hero = match next {
            Some((t, n, ALL_DAY)) => {
                let days = t.div_euclid(1440) - now.mins.div_euclid(1440);
                Hero {
                    key: row_key(t, &n, ALL_DAY),
                    head: match days {
                        0 => "Сегодня весь день".to_string(),
                        1 => "Завтра".to_string(),
                        d => format!("Через {d} дн."),
                    },
                    head_col: green,
                    title: n,
                    when: format!("{} · весь день", fmt_day(t, now.mins)),
                }
            }
            Some((t, n, from)) => {
                let soon = (t - now.mins) < 60 && mins_left(t, now) < 60;
                Hero {
                    key: row_key(t, &n, from),
                    head: fmt_in(t, now),
                    head_col: if soon { ORANGE } else { green },
                    title: n,
                    when: fmt_when(t, now.mins),
                }
            }
            None => Hero {
                key: "none".into(),
                head: "Свободно".into(),
                head_col: [255, 255, 255, 160],
                title: "Событий пока нет".into(),
                when: "Добавь первое ниже: «завтра 15:30 Созвон»".into(),
            },
        };
        let changed_key = hero.key != self.hero.key;
        self.hero = hero;
        if changed_key && animate {
            self.hero_a.set(0.0);
            self.hero_a.go(1.0, 0.30, Ease::Linear);
            self.hero_k.set(0.965);
            self.hero_k.go(1.0, 0.46, Ease::BackOut(0.6));
        }
    }

    fn hero_error(&mut self, msg: &str) {
        self.err_until = self.clock + 3.2;
        self.hero.head = "Не понял время".into();
        self.hero.head_col = RED;
        self.hero.when = msg.to_string();
        self.hero_k.set(0.97);
        self.hero_k.go(1.0, 0.38, Ease::BackOut(0.6));
    }

    // ------------------------------------------------------------------------------------------ tasks

    fn layout_todos(&mut self) {
        let mut y = 0.0;
        for r in self.todos.iter_mut() {
            r.y = y;
            y += r.h + 2.0;
        }
        self.td_scroll = self.td_scroll.clamp(0.0, self.td_max_scroll());
    }

    fn live_todos(&self) -> impl Iterator<Item = &TRow> {
        self.todos.iter().filter(|r| r.gone.is_none())
    }

    fn count_text(&self) -> String {
        let all = self.live_todos().count();
        if all == 0 {
            return String::new();
        }
        format!("Осталось {} из {}", self.live_todos().filter(|r| !r.done).count(), all)
    }

    fn add_todo(&mut self, fonts: &mut Fonts) {
        let t = one_line(&self.td_in.text());
        if t.is_empty() {
            return;
        }
        let id = self.new_id();
        let mut row = TRow::new(fonts, id, t.chars().take(160).collect(), false);
        row.pop(0);
        // the newest is first among the open ones
        self.todos.insert(0, row);
        let live: Vec<usize> = (0..self.todos.len()).filter(|i| self.todos[*i].gone.is_none()).collect();
        if live.len() > MAX_TODOS {
            let drop = live[MAX_TODOS..].to_vec();
            for i in drop.into_iter().rev() {
                self.todos.remove(i);
            }
        }
        self.td_in.clear();
        self.td_scroll = 0.0;
        self.layout_todos();
        self.out.push(TodoEvent::Save);
    }

    fn toggle(&mut self, i: usize) {
        let Some(r) = self.todos.get_mut(i) else { return };
        if r.gone.is_some() {
            return;
        }
        r.done = !r.done;
        r.done_a.go(if r.done { 1.0 } else { 0.0 }, 0.24, Ease::Linear);
        // after a moment the finished ones go below the open ones
        self.resort = Some(0.56);
        self.out.push(TodoEvent::Save);
    }

    fn remove_todo(&mut self, i: usize) {
        if let Some(r) = self.todos.get_mut(i) {
            if r.gone.is_none() {
                r.leave();
                self.out.push(TodoEvent::Save);
            }
        }
    }

    fn add_event(&mut self) {
        let text = self.ev_in.text();
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let Some(now) = self.now else {
            return;
        };
        let Some((t, n)) = parse_event(text, now.mins) else {
            self.hero_error("Напиши время: «завтра 15:30 Созвон», «через 20 мин чай»");
            return;
        };
        self.events.push((t, n));
        self.events.sort();
        let cut = self.events.len().saturating_sub(MAX_EVENTS);
        self.events.drain(..cut);
        self.ev_in.clear();
        self.err_until = 0.0;
        self.out.push(TodoEvent::Save);
        self.sync_events(false);
        self.refresh_hero(true);
    }

    fn remove_event(&mut self, i: usize) {
        let Some(r) = self.ev_rows.get_mut(i) else { return };
        if r.gone.is_some() {
            return;
        }
        let key = r.key.clone();
        r.leave();
        if let Some(p) = self.events.iter().position(|(t, n)| row_key(*t, n, OWN) == key) {
            self.events.remove(p);
        }
        self.out.push(TodoEvent::Save);
    }

    // ------------------------------------------------------------------------------------------ the tab opens and closes

    /// The tab is shown: the rows pop in one after another.
    pub fn enter(&mut self) {
        self.ev_rows.clear();
        self.ev_scroll = 0.0;
        self.td_scroll = 0.0;
        self.sync_events(true);
        let mut i = 0;
        for r in self.todos.iter_mut().filter(|r| r.gone.is_none()) {
            r.pop(i);
            i += 1;
        }
        self.todos.retain(|r| r.gone.is_none());
        self.layout_todos();
        self.hero.key = "#".into();
        self.refresh_hero(true);
    }

    /// The tab is left (or the island closes): the keyboard is let go, what was half typed is forgotten.
    pub fn leave(&mut self) {
        self.blur();
        self.ev_in.clear();
        self.td_in.clear();
        self.err_until = 0.0;
    }

    // ------------------------------------------------------------------------------------------ keyboard

    pub fn wants_keyboard(&self) -> bool {
        self.focus.is_some()
    }

    fn field(&mut self) -> Option<&mut Field> {
        match self.focus {
            Some(Which::Ev) => Some(&mut self.ev_in),
            Some(Which::Td) => Some(&mut self.td_in),
            None => None,
        }
    }

    fn focus_on(&mut self, w: Option<Which>) {
        if self.focus == w {
            return;
        }
        self.ev_in.set_focus(w == Some(Which::Ev));
        self.td_in.set_focus(w == Some(Which::Td));
        self.focus = w;
    }

    /// Another window got the keyboard (or the island closes): the boxes calm down.
    pub fn blur(&mut self) {
        self.focus_on(None);
        self.ev_in.release();
        self.td_in.release();
    }

    pub fn key_down(&mut self, fonts: &mut Fonts, k: Key, m: Mods) {
        let which = self.focus;
        let Some(f) = self.field() else { return };
        f.key(k, m);
        for o in f.take_out() {
            match o {
                FieldOut::Submit => match which {
                    Some(Which::Ev) => self.add_event(),
                    Some(Which::Td) => self.add_todo(fonts),
                    None => {}
                },
                FieldOut::Release => {
                    self.blur();
                    self.out.push(TodoEvent::Release);
                }
                FieldOut::Clip(t) => self.out.push(TodoEvent::Clip(t)),
            }
        }
    }

    /// Typed or pasted characters.
    pub fn text(&mut self, s: &str) {
        if let Some(f) = self.field() {
            f.insert(s);
        }
    }

    pub fn take_events(&mut self) -> Vec<TodoEvent> {
        std::mem::take(&mut self.out)
    }

    // ------------------------------------------------------------------------------------------ the pointer

    /// What is under the pointer (`x`, `y` in DIP from the corner of the section).
    pub fn hit_test(&self, x: f32, y: f32) -> Option<TodoHit> {
        if inside(EV_IN, x, y) {
            return Some(TodoHit::EvField);
        }
        if inside(TD_IN, x, y) {
            return Some(TodoHit::TdField);
        }
        if inside((0.0, EV_Y, COL_W, EV_H), x, y) {
            for (i, r) in self.ev_rows.iter().enumerate() {
                if r.gone.is_some() || r.from != OWN {
                    continue;
                }
                let ry = EV_Y + r.y - self.ev_scroll;
                if inside((EV_X.0, ry + EV_X.1, EV_X.2, EV_X.3), x, y) {
                    return Some(TodoHit::EvDel(i));
                }
            }
        }
        if inside(TD_L, x, y) {
            for (i, r) in self.todos.iter().enumerate() {
                if r.gone.is_some() {
                    continue;
                }
                let ry = TD_L.1 + r.y - self.td_scroll;
                if inside((TD_L.0, ry, CHK, CHK), x, y) {
                    return Some(TodoHit::Check(i));
                }
                if inside((TD_L.0 + TD_L.2 - 24.0, ry + 4.0, 22.0, 22.0), x, y) {
                    return Some(TodoHit::TdDel(i));
                }
            }
        }
        None
    }

    /// The row of the lists under the pointer (the "x" of it shows up).
    fn row_under(&self, x: f32, y: f32) -> (Option<usize>, Option<usize>) {
        let mut ev = None;
        let mut td = None;
        if inside((0.0, EV_Y, COL_W, EV_H), x, y) {
            ev = self.ev_rows.iter().position(|r| r.gone.is_none() && y >= EV_Y + r.y - self.ev_scroll && y < EV_Y + r.y - self.ev_scroll + EV_ROW_H);
        }
        if inside(TD_L, x, y) {
            td = self.todos.iter().position(|r| r.gone.is_none() && y >= TD_L.1 + r.y - self.td_scroll && y < TD_L.1 + r.y - self.td_scroll + r.h);
        }
        (ev, td)
    }

    pub fn press(&mut self, fonts: &mut Fonts, h: TodoHit, x: f32, shift: bool) {
        match h {
            TodoHit::EvField => {
                self.focus_on(Some(Which::Ev));
                self.ev_in.press(fonts, x - EV_IN.0, shift);
            }
            TodoHit::TdField => {
                self.focus_on(Some(Which::Td));
                self.td_in.press(fonts, x - TD_IN.0, shift);
            }
            _ => {}
        }
    }

    pub fn dragging(&self) -> bool {
        self.ev_in.dragging() || self.td_in.dragging()
    }

    pub fn drag_to(&mut self, fonts: &mut Fonts, x: f32) {
        if self.ev_in.dragging() {
            self.ev_in.drag(fonts, x - EV_IN.0);
        }
        if self.td_in.dragging() {
            self.td_in.drag(fonts, x - TD_IN.0);
        }
    }

    pub fn release(&mut self) {
        self.ev_in.release();
        self.td_in.release();
    }

    /// The button went down and up on the same thing.
    pub fn click(&mut self, h: TodoHit) {
        match h {
            TodoHit::Check(i) => self.toggle(i),
            TodoHit::TdDel(i) => self.remove_todo(i),
            TodoHit::EvDel(i) => self.remove_event(i),
            _ => {}
        }
    }

    /// The wheel over a list scrolls it. Returns false when it is not over a list that can move.
    pub fn wheel(&mut self, x: f32, y: f32, notches: f32) -> bool {
        if inside((0.0, EV_Y, COL_W, EV_H), x, y) && self.ev_max_scroll() > 0.0 {
            self.ev_scroll = (self.ev_scroll - notches * WHEEL_STEP).clamp(0.0, self.ev_max_scroll());
            return true;
        }
        if inside(TD_L, x, y) && self.td_max_scroll() > 0.0 {
            self.td_scroll = (self.td_scroll - notches * WHEEL_STEP).clamp(0.0, self.td_max_scroll());
            return true;
        }
        false
    }

    // ------------------------------------------------------------------------------------------ time moves

    /// Moves the animations. `pos` is the pointer in the section, `down` what the button went down on. Returns true while
    /// something moves.
    pub fn step(&mut self, dt: f32, pos: Option<(f32, f32)>, down: Option<TodoHit>) -> bool {
        self.clock += dt;
        let mut busy = false;
        let hover = pos.and_then(|(x, y)| self.hit_test(x, y));
        let (ev_row, td_row) = match pos {
            Some((x, y)) => self.row_under(x, y),
            None => (None, None),
        };
        busy |= self.hero_a.step(dt);
        busy |= self.hero_k.step(dt);
        if self.err_until > 0.0 && self.clock >= self.err_until + 0.1 {
            self.err_until = 0.0;
            self.hero.key = "#".into();
            self.refresh_hero(true);
        }
        busy |= self.ev_in.step(dt) | self.td_in.step(dt);
        for (i, r) in self.todos.iter_mut().enumerate() {
            let over = hover == Some(TodoHit::Check(i));
            r.chk.update(Kind::Ico, over, over && down == Some(TodoHit::Check(i)));
            let over = hover == Some(TodoHit::TdDel(i));
            r.del.update(Kind::Ico, over, over && down == Some(TodoHit::TdDel(i)));
            let want = td_row == Some(i) || hover == Some(TodoHit::TdDel(i));
            if want != r.hov {
                r.hov = want;
                r.x_a.go(if want { 1.0 } else { 0.0 }, if want { 0.14 } else { 0.2 }, Ease::Linear);
            }
            busy |= r.chk.step(dt) | r.del.step(dt);
            for t in [&mut r.done_a, &mut r.alpha, &mut r.dy, &mut r.dx, &mut r.x_a] {
                busy |= t.step(dt);
            }
            if let Some(t) = r.gone.as_mut() {
                *t += dt;
                busy = true;
            }
        }
        for (i, r) in self.ev_rows.iter_mut().enumerate() {
            let over = hover == Some(TodoHit::EvDel(i));
            r.del.update(Kind::Ico, over, over && down == Some(TodoHit::EvDel(i)));
            let want = ev_row == Some(i) || over;
            if want != r.hov {
                r.hov = want;
                r.x_a.go(if want { 1.0 } else { 0.0 }, if want { 0.14 } else { 0.2 }, Ease::Linear);
            }
            busy |= r.del.step(dt);
            for t in [&mut r.alpha, &mut r.dy, &mut r.dx, &mut r.x_a] {
                busy |= t.step(dt);
            }
            if let Some(t) = r.gone.as_mut() {
                *t += dt;
                busy = true;
            }
        }
        // rows that have slid out are taken away (the ones under them jump up)
        let (nt, ne) = (self.todos.len(), self.ev_rows.len());
        self.todos.retain(|r| r.gone.map_or(true, |t| t < 0.19));
        self.ev_rows.retain(|r| r.gone.map_or(true, |t| t < 0.19));
        if self.todos.len() != nt {
            self.layout_todos();
            busy = true;
        }
        if self.ev_rows.len() != ne {
            self.sync_events(false);
            self.refresh_hero(true);
            busy = true;
        }
        if let Some(t) = self.resort.as_mut() {
            *t -= dt;
            busy = true;
            if *t <= 0.0 {
                self.resort = None;
                // open ones first, each group in the order it was
                let (open, done): (Vec<TRow>, Vec<TRow>) = std::mem::take(&mut self.todos).into_iter().partition(|r| !r.done);
                self.todos = open;
                self.todos.extend(done);
                self.layout_todos();
            }
        }
        busy
    }

    // ---- where things are (for the tests and the preview): points in the section, DIP

    pub fn ev_field_point() -> (f32, f32) {
        (EV_IN.0 + EV_IN.2 / 2.0, EV_IN.1 + EV_IN.3 / 2.0)
    }

    pub fn td_field_point() -> (f32, f32) {
        (TD_IN.0 + TD_IN.2 / 2.0, TD_IN.1 + TD_IN.3 / 2.0)
    }

    /// The round box of the i-th task.
    pub fn check_point(&self, i: usize) -> (f32, f32) {
        (TD_L.0 + CHK / 2.0, TD_L.1 + self.todos[i].y - self.td_scroll + CHK / 2.0)
    }

    /// The "x" of the i-th task.
    pub fn td_del_point(&self, i: usize) -> (f32, f32) {
        (TD_L.0 + TD_L.2 - 13.0, TD_L.1 + self.todos[i].y - self.td_scroll + 15.0)
    }

    /// The "x" of the i-th row of events.
    pub fn ev_del_point(&self, i: usize) -> (f32, f32) {
        (EV_X.0 + EV_X.2 / 2.0, EV_Y + self.ev_rows[i].y - self.ev_scroll + EV_X.1 + EV_X.3 / 2.0)
    }

    /// A point on the i-th row of events, away from its "x".
    pub fn ev_row_point(&self, i: usize) -> (f32, f32) {
        (100.0, EV_Y + self.ev_rows[i].y - self.ev_scroll + EV_ROW_H / 2.0)
    }

    pub fn task_count(&self) -> usize {
        self.live_todos().count()
    }

    pub fn open_task_count(&self) -> usize {
        self.live_todos().filter(|r| !r.done).count()
    }

    pub fn task_texts(&self) -> Vec<(String, bool)> {
        self.live_todos().map(|r| (r.text.clone(), r.done)).collect()
    }

    pub fn event_rows(&self) -> usize {
        self.ev_rows.iter().filter(|r| r.gone.is_none()).count()
    }

    /// The three lines of the big card: how soon, what, when.
    pub fn hero_lines(&self) -> (String, String, String) {
        (self.hero.head.clone(), self.hero.title.clone(), self.hero.when.clone())
    }

    /// Is the keyboard caret blinking (the tab has to be drawn about four times a second then)?
    pub fn blinking(&self) -> bool {
        self.focus.is_some()
    }

    // ------------------------------------------------------------------------------------------ the picture

    /// What the tab looks like (it is drawn again when this changes).
    pub fn key(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (q(self.ev_scroll / 4.0), q(self.td_scroll / 4.0), q(self.hero_a.v), q(self.hero_k.v)).hash(&mut h);
        (&self.hero.head, &self.hero.title, &self.hero.when, self.hero.head_col).hash(&mut h);
        (self.ev_in.key_state(), self.td_in.key_state(), self.live_todos().count()).hash(&mut h);
        for r in &self.todos {
            (&r.id, r.done, r.gone.is_some(), q(r.done_a.v), q(r.alpha.v), q(r.dy.v), q(r.dx.v), q(r.x_a.v)).hash(&mut h);
            (q(r.chk.hov.v), q(r.chk.sc.v), q(r.del.hov.v), q(r.del.sc.v)).hash(&mut h);
        }
        for r in &self.ev_rows {
            (&r.key, &r.when, r.gone.is_some(), q(r.alpha.v), q(r.dy.v), q(r.dx.v), q(r.x_a.v), q(r.del.hov.v), q(r.del.sc.v)).hash(&mut h);
        }
        h.finish()
    }

    pub fn draw(&mut self, fonts: &mut Fonts, s: f32) -> Pixmap {
        let mut pm = Pixmap::new((W * s).round().max(1.0) as u32, (H * s).round().max(1.0) as u32).expect("pixmap");
        let label = white(0.5);

        // ---- the left column
        fonts.draw(&mut pm, "БЛИЖАЙШИЕ СОБЫТИЯ", 2.0 * s, ASC * 10.5 * s, 10.5 * s, label, true);
        self.draw_hero(fonts, &mut pm, s);
        let mut list = Pixmap::new((COL_W * s).round().max(1.0) as u32, (EV_H * s).round().max(1.0) as u32).expect("pixmap");
        for r in &self.ev_rows {
            let y = r.y - self.ev_scroll;
            if y + EV_ROW_H < 0.0 || y > EV_H || r.alpha.v < 0.003 {
                continue;
            }
            let a = r.alpha.v.clamp(0.0, 1.0);
            if a >= 0.997 && r.dy.v.abs() < 0.01 && r.dx.v.abs() < 0.01 {
                draw_event(fonts, &mut list, s, r, y);
            } else if let Some(mut tmp) = Pixmap::new((COL_W * s).round().max(1.0) as u32, (EV_ROW_H * s).ceil().max(1.0) as u32) {
                draw_event(fonts, &mut tmp, s, r, 0.0);
                let paint = PixmapPaint { opacity: a, ..PixmapPaint::default() };
                list.draw_pixmap((r.dx.v * s).round() as i32, ((y + r.dy.v) * s).round() as i32, tmp.as_ref(), &paint, Transform::identity(), None);
            }
        }
        pm.draw_pixmap(0, (EV_Y * s).round() as i32, list.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        self.ev_in.draw(&mut pm, fonts, s, EV_IN, "завтра 15:30 Созвон");

        // ---- the right column
        fonts.draw(&mut pm, "ДЕЛА И ЗАМЕТКИ", (COL2_X + 2.0) * s, ASC * 10.5 * s, 10.5 * s, label, true);
        let count = self.count_text();
        if !count.is_empty() {
            fonts.draw_right(&mut pm, &count, (COL2_X + COL_W) * s, ASC * 10.5 * s, 10.5 * s, white(160.0 / 255.0), false);
        }
        card(&mut pm, s, TD_CARD, 22.0);
        let mut list = Pixmap::new((TD_L.2 * s).round().max(1.0) as u32, (TD_L.3 * s).round().max(1.0) as u32).expect("pixmap");
        for r in &self.todos {
            let y = r.y - self.td_scroll;
            if y + r.h < 0.0 || y > TD_L.3 || r.alpha.v < 0.003 {
                continue;
            }
            let a = r.alpha.v.clamp(0.0, 1.0);
            if a >= 0.997 && r.dy.v.abs() < 0.01 && r.dx.v.abs() < 0.01 {
                draw_todo(fonts, &mut list, s, r, y);
            } else if let Some(mut tmp) = Pixmap::new((TD_L.2 * s).round().max(1.0) as u32, (r.h * s).ceil().max(1.0) as u32) {
                draw_todo(fonts, &mut tmp, s, r, 0.0);
                let paint = PixmapPaint { opacity: a, ..PixmapPaint::default() };
                list.draw_pixmap((r.dx.v * s).round() as i32, ((y + r.dy.v) * s).round() as i32, tmp.as_ref(), &paint, Transform::identity(), None);
            }
        }
        pm.draw_pixmap((TD_L.0 * s).round() as i32, (TD_L.1 * s).round() as i32, list.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        if self.live_todos().next().is_none() {
            let lines = fonts.wrap("Всё сделано. Запиши новую задачу или заметку", 12.0 * s, false, 200.0 * s, 4);
            let total = 34.0 * LINE + 6.0 + lines.len() as f32 * 12.0 * LINE;
            let top = TD_L.1 + (TD_L.3 - total) / 2.0;
            let cx = (TD_L.0 + TD_L.2 / 2.0) * s;
            fonts.draw_center(&mut pm, "✓", cx, (top + ASC * 34.0) * s, 34.0 * s, white(48.0 / 255.0), false);
            for (k, l) in lines.iter().enumerate() {
                fonts.draw_center(&mut pm, l, cx, (top + 34.0 * LINE + 6.0 + k as f32 * 12.0 * LINE + ASC * 12.0) * s, 12.0 * s, white(0.5), false);
            }
        }
        self.td_in.draw(&mut pm, fonts, s, TD_IN, "Новая задача или заметка");
        pm
    }

    /// The big card with the next event. It fades in and swells a little when the event changes.
    fn draw_hero(&self, fonts: &mut Fonts, pm: &mut Pixmap, s: f32) {
        let moving = self.hero_a.v < 0.997 || (self.hero_k.v - 1.0).abs() > 0.001;
        if !moving {
            self.hero_body(fonts, pm, s, 0.0, TOP);
            return;
        }
        let (w, h) = ((COL_W * s).ceil() as u32 + 2, (HERO_H * s).ceil() as u32 + 2);
        if let Some(mut tmp) = Pixmap::new(w, h) {
            self.hero_body(fonts, &mut tmp, s, 0.0, 0.0);
            let k = self.hero_k.v;
            let (cx, cy) = ((COL_W / 2.0) * s, (TOP + HERO_H / 2.0) * s);
            let tf = Transform::identity().post_translate(-cx, -cy).post_scale(k, k).post_translate(cx, cy);
            let paint = PixmapPaint { opacity: self.hero_a.v.clamp(0.0, 1.0), quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
            pm.draw_pixmap(0, (TOP * s).round() as i32, tmp.as_ref(), &paint, tf, None);
        }
    }

    fn hero_body(&self, fonts: &mut Fonts, pm: &mut Pixmap, s: f32, x0: f32, y0: f32) {
        card(pm, s, (x0, y0, COL_W, HERO_H), 22.0);
        let x = x0 + 1.0 + 18.0;
        let tw = COL_W - 2.0 - 36.0;
        let mut y = y0 + 1.0 + 14.0;
        fonts.draw(pm, &self.hero.head, x * s, (y + ASC * 12.0) * s, 12.0 * s, self.hero.head_col, true);
        y += 12.0 * LINE + 4.0;
        let title = fonts.fit(&self.hero.title, 19.0 * s, true, tw * s);
        fonts.draw(pm, &title, x * s, (y + ASC * 19.0) * s, 19.0 * s, white(1.0), true);
        y += 19.0 * LINE + 3.0;
        let when = fonts.fit(&self.hero.when, 11.5 * s, false, tw * s);
        fonts.draw(pm, &when, x * s, (y + ASC * 11.5) * s, 11.5 * s, white(160.0 / 255.0), false);
    }
}

/// A pale card: fill and a hair-thin border.
fn card(pm: &mut Pixmap, s: f32, r: Rect4, radius: f32) {
    if let Some(p) = rrect(r.0 * s, r.1 * s, r.2 * s, r.3 * s, radius * s) {
        fill(pm, &p, [255, 255, 255, 20], None);
    }
    if let Some(p) = rrect((r.0 + 0.5) * s, (r.1 + 0.5) * s, (r.2 - 1.0) * s, (r.3 - 1.0) * s, (radius - 0.5) * s) {
        stroke(pm, &p, [255, 255, 255, 28], s, false, None);
    }
}

/// The little "x" button of a row; `a` is how visible it is.
fn x_button(pm: &mut Pixmap, s: f32, r: Rect4, mut b: Btn, a: f32) {
    if a < 0.003 {
        return;
    }
    b.hov.v *= a;
    icon_button(pm, s, r, b, 34.0 / 255.0 * a, 11.0);
    let (cx, cy) = ((r.0 + r.2 / 2.0) * s, (r.1 + r.3 / 2.0) * s);
    let d = 3.5 * b.sc.v * s;
    let mut p = PathBuilder::new();
    p.move_to(cx - d, cy - d);
    p.line_to(cx + d, cy + d);
    p.move_to(cx + d, cy - d);
    p.line_to(cx - d, cy + d);
    if let Some(p) = p.finish() {
        stroke(pm, &p, white(a), 1.6 * s, true, None);
    }
}

/// A row of an event, its top is at `y0` DIP.
fn draw_event(fonts: &mut Fonts, pm: &mut Pixmap, s: f32, r: &ERow, y0: f32) {
    if let Some(p) = rrect(0.0, y0 * s, COL_W * s, EV_ROW_H * s, 14.0 * s) {
        fill(pm, &p, [255, 255, 255, 16], None);
    }
    let when = fonts.fit(&r.when, 10.5 * s, false, EV_WHEN_W * s);
    fonts.draw(pm, &when, 12.0 * s, (y0 + (EV_ROW_H - 10.5 * LINE) / 2.0 + ASC * 10.5) * s, 10.5 * s, white(160.0 / 255.0), false);
    let own = r.from == OWN;
    let name = fonts.fit(&r.name, 12.5 * s, false, (COL_W - 12.0 - 12.0 - EV_WHEN_W - if own { 24.0 } else { 0.0 }) * s);
    fonts.draw(pm, &name, (12.0 + EV_WHEN_W) * s, (y0 + (EV_ROW_H - 12.5 * LINE) / 2.0 + ASC * 12.5) * s, 12.5 * s, white(1.0), false);
    if own {
        x_button(pm, s, (EV_X.0, y0 + EV_X.1, EV_X.2, EV_X.3), r.del, r.x_a.v);
    }
}

/// A row of a task, its top is at `y0` DIP.
fn draw_todo(fonts: &mut Fonts, pm: &mut Pixmap, s: f32, r: &TRow, y0: f32) {
    let d = r.done_a.v.clamp(0.0, 1.0);
    icon_button(pm, s, (0.0, y0, CHK, CHK), r.chk, 0.0, 12.0);
    // the round box: a ring that turns green and fills, a check that fades in
    let (cx, cy) = (CHK / 2.0 * s, (y0 + CHK / 2.0) * s);
    let k = r.chk.sc.v;
    let rad = 9.15 * k * s;
    let lerp = |a: f32, b: f32| (a + (b - a) * d).round() as u8;
    if d > 0.003 {
        if let Some(p) = rrect(cx - rad, cy - rad, rad * 2.0, rad * 2.0, rad) {
            fill(pm, &p, [GREEN[0], GREEN[1], GREEN[2], lerp(0.0, 255.0)], None);
        }
    }
    if let Some(p) = rrect(cx - rad, cy - rad, rad * 2.0, rad * 2.0, rad) {
        stroke(pm, &p, [lerp(255.0, GREEN[0] as f32), lerp(255.0, GREEN[1] as f32), lerp(255.0, GREEN[2] as f32), lerp(153.0, 255.0)], 1.7 * k * s, false, None);
    }
    if d > 0.003 {
        let (ox, oy) = (cx - 10.0 * k * s, cy - 10.0 * k * s);
        let mut p = PathBuilder::new();
        p.move_to(ox + 5.5 * k * s, oy + 10.5 * k * s);
        p.line_to(ox + 8.8 * k * s, oy + 13.8 * k * s);
        p.line_to(ox + 14.8 * k * s, oy + 6.8 * k * s);
        if let Some(p) = p.finish() {
            stroke(pm, &p, white(d), 2.0 * k * s, true, None);
        }
    }
    // the text (pale and struck through when done)
    let ta = 1.0 - 0.55 * d;
    for (i, l) in r.lines.iter().enumerate() {
        let x = (CHK + 6.0) * s;
        let base = (y0 + 6.0 + i as f32 * 13.0 * LINE + ASC * 13.0) * s;
        let w = fonts.draw(pm, l, x, base, 13.0 * s, white(ta), false);
        if r.done {
            if let Some(p) = rrect(x, (base - 0.30 * 13.0 * s).round(), w, s.max(1.0).round(), 0.0) {
                fill(pm, &p, white(ta), None);
            }
        }
    }
    x_button(pm, s, (TD_L.2 - 24.0, y0 + 4.0, 22.0, 22.0), r.del, r.x_a.v);
}

impl TRow {
    fn new(fonts: &mut Fonts, id: String, text: String, done: bool) -> TRow {
        let lines = fonts.wrap(&text, 13.0, false, TD_TXT_W, 8);
        let h = (12.0 + lines.len().max(1) as f32 * 13.0 * LINE).max(CHK);
        TRow {
            id,
            text,
            done,
            lines,
            y: 0.0,
            h,
            done_a: Tween::new(if done { 1.0 } else { 0.0 }),
            alpha: Tween::new(1.0),
            dy: Tween::new(0.0),
            dx: Tween::new(0.0),
            gone: None,
            chk: Btn::new(),
            del: Btn::new(),
            x_a: Tween::new(0.0),
            hov: false,
        }
    }

    /// Appears: fades in while it slides up 7 px; the i-th row of a list is a little later.
    fn pop(&mut self, i: usize) {
        let delay = (0.034 * i as f32).min(0.42);
        self.alpha.set(0.0);
        self.alpha.go_after(1.0, 0.32, delay, Ease::Linear);
        self.dy.set(7.0);
        self.dy.go_after(0.0, 0.32, delay, Ease::CubicOut);
    }

    fn leave(&mut self) {
        self.gone = Some(0.0);
        self.alpha.go(0.0, 0.17, Ease::Linear);
        self.dx.go(14.0, 0.17, Ease::CubicOut);
    }
}

impl ERow {
    fn new(key: String, t: Mins, name: String, when: String) -> ERow {
        ERow {
            from: OWN,
            key,
            t,
            name,
            when,
            y: 0.0,
            alpha: Tween::new(1.0),
            dy: Tween::new(0.0),
            dx: Tween::new(0.0),
            gone: None,
            del: Btn::new(),
            x_a: Tween::new(0.0),
            hov: false,
        }
    }

    fn pop(&mut self, i: usize) {
        let delay = (0.034 * i as f32).min(0.42);
        self.alpha.set(0.0);
        self.alpha.go_after(1.0, 0.32, delay, Ease::Linear);
        self.dy.set(7.0);
        self.dy.go_after(0.0, 0.32, delay, Ease::CubicOut);
    }

    fn leave(&mut self) {
        self.gone = Some(0.0);
        self.alpha.go(0.0, 0.17, Ease::Linear);
        self.dx.go(14.0, 0.17, Ease::CubicOut);
    }
}
