//! The countdown and the pomodoro of the tab "Ещё": 25 min of focus, 5 of rest, every fourth rest is a long one (15 min).
//! Platform independent: the island feeds it the time that passed.

/// The pause between the end of a pomodoro phase and the start of the next one (the pill shows "Перерыв!" meanwhile).
const NEXT_AFTER: f32 = 2.9;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Pomo {
    Work,
    Short,
    Long,
}

impl Pomo {
    fn secs(self) -> u32 {
        match self {
            Pomo::Work => 25 * 60,
            Pomo::Short => 5 * 60,
            Pomo::Long => 15 * 60,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TimerEvent {
    /// the time is up: the text for the pill
    Done(&'static str),
    /// the next phase of the pomodoro started by itself
    Started,
}

#[derive(Default)]
pub struct Timer {
    /// seconds left; `None` = no timer
    left: Option<f32>,
    paused: bool,
    pomo: Option<Pomo>,
    /// finished rounds of focus
    round: u32,
    next: Option<(f32, Pomo)>,
}

impl Timer {
    pub fn new() -> Timer {
        Timer::default()
    }

    /// A plain timer.
    pub fn start(&mut self, secs: u32) {
        self.begin(secs, None);
    }

    pub fn start_pomo(&mut self) {
        self.round = 0;
        self.begin(Pomo::Work.secs(), Some(Pomo::Work));
    }

    fn begin(&mut self, secs: u32, pomo: Option<Pomo>) {
        self.left = Some(secs as f32);
        self.paused = false;
        self.pomo = pomo;
        self.next = None;
    }

    pub fn toggle_pause(&mut self) {
        if self.left.is_some() {
            self.paused = !self.paused;
        }
    }

    pub fn stop(&mut self) {
        self.left = None;
        self.paused = false;
        self.pomo = None;
        self.next = None;
    }

    pub fn running(&self) -> bool {
        self.left.is_some()
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    /// Something will happen without the user: the interface has to keep looking.
    pub fn counting(&self) -> bool {
        (self.left.is_some() && !self.paused) || self.next.is_some()
    }

    pub fn rounds(&self) -> u32 {
        self.round
    }

    /// Whole seconds left, rounded up.
    pub fn secs(&self) -> Option<u32> {
        self.left.map(|l| (l - 0.001).ceil().max(1.0) as u32)
    }

    /// The word in front of the time on the pill.
    pub fn prefix(&self) -> &'static str {
        match self.pomo {
            Some(Pomo::Work) => "Фокус ",
            Some(_) => "Отдых ",
            None => "",
        }
    }

    /// The line over the big digits, and whether it is a rest (green) or focus (orange).
    pub fn title(&self) -> (String, bool) {
        match self.pomo {
            Some(Pomo::Work) => (format!("ФОКУС · КРУГ {} ИЗ 4", self.round % 4 + 1), false),
            Some(Pomo::Long) => ("ДЛИННЫЙ ПЕРЕРЫВ".to_string(), true),
            Some(Pomo::Short) => ("ПЕРЕРЫВ".to_string(), true),
            None => (String::new(), false),
        }
    }

    pub fn step(&mut self, dt: f32) -> Option<TimerEvent> {
        if let Some((wait, phase)) = self.next {
            if wait - dt > 0.0 {
                self.next = Some((wait - dt, phase));
                return None;
            }
            self.begin(phase.secs(), Some(phase));
            return Some(TimerEvent::Started);
        }
        let left = self.left?;
        if self.paused {
            return None;
        }
        if left - dt > 0.0005 {
            self.left = Some(left - dt);
            return None;
        }
        self.left = None;
        let text = match self.pomo {
            None => "Готово",
            Some(Pomo::Work) => {
                self.round += 1;
                if self.round % 4 == 0 {
                    self.next = Some((NEXT_AFTER, Pomo::Long));
                    "Длинный перерыв!"
                } else {
                    self.next = Some((NEXT_AFTER, Pomo::Short));
                    "Перерыв!"
                }
            }
            Some(_) => {
                self.next = Some((NEXT_AFTER, Pomo::Work));
                "Снова в фокус!"
            }
        };
        self.pomo = None;
        Some(TimerEvent::Done(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pass(t: &mut Timer, secs: f32) -> Vec<TimerEvent> {
        let mut out = Vec::new();
        let mut left = secs;
        while left > 0.0 {
            out.extend(t.step(left.min(0.25)));
            left -= 0.25;
        }
        out
    }

    #[test]
    fn a_plain_timer_counts_down_pauses_and_ends_once() {
        let mut t = Timer::new();
        t.start(60);
        assert_eq!(t.secs(), Some(60));
        assert!(pass(&mut t, 1.0).is_empty());
        assert_eq!(t.secs(), Some(59));
        t.toggle_pause();
        pass(&mut t, 100.0);
        assert_eq!(t.secs(), Some(59));
        assert!(!t.counting());
        t.toggle_pause();
        assert_eq!(pass(&mut t, 70.0), vec![TimerEvent::Done("Готово")]);
        assert!(!t.running() && !t.counting());
    }

    #[test]
    fn the_pomodoro_goes_round_and_every_fourth_rest_is_long() {
        let mut t = Timer::new();
        t.start_pomo();
        assert_eq!((t.secs(), t.prefix()), (Some(1500), "Фокус "));
        for round in 1..=4 {
            let want = if round == 4 { "Длинный перерыв!" } else { "Перерыв!" };
            assert_eq!(pass(&mut t, 1500.0), vec![TimerEvent::Done(want)]);
            assert_eq!(pass(&mut t, 3.0), vec![TimerEvent::Started]);
            assert_eq!(t.prefix(), "Отдых ");
            let rest = if round == 4 { 900.0 } else { 300.0 };
            assert_eq!(pass(&mut t, rest), vec![TimerEvent::Done("Снова в фокус!")]);
            assert_eq!(pass(&mut t, 3.0), vec![TimerEvent::Started]);
        }
        assert_eq!(t.rounds(), 4);
        t.stop();
        assert!(!t.counting());
        assert!(pass(&mut t, 2000.0).is_empty());
    }
}
