use super::*;
use crate::gate::Lamp;

/// A machine with made-up clocks: a picture costs `cpu_per` seconds of the thread's processor time and `wall_per` of wall time
/// (a busy machine: ten times as much), the screen takes `paint` seconds to put it on, and the shell's timer looks at the lamp
/// ten times a second. The thread is the real loop: only the clocks, the sleep and the screen are made up.
struct Machine {
    wall: f32,
    cpu: f32,
    cpu_per: f32,
    wall_per: f32,
    paint: f32,
    until: f32,
    percent: Box<dyn Fn(f32) -> i32>,
    lamp: Lamp,
    out_at: Option<f32>,
    waiting: bool,
    painted: Option<f32>,
    /// The UI thread is stuck: it takes a picture only this long after it was sent.
    stuck: f32,
    sent_at: f32,
    shots: Vec<(f32, bool)>,
}

impl Machine {
    fn new(cpu_per: f32, wall_per: f32, paint: f32, until: f32) -> Machine {
        Machine { wall: 0.0, cpu: 0.0, cpu_per, wall_per, paint, until, percent: Box::new(|t| (t / 2.0).min(90.0) as i32), lamp: Lamp::new(), out_at: None, waiting: false, painted: None, stuck: 0.0, sent_at: 0.0, shots: vec![] }
    }

    fn elapse(&mut self, wall: f32, cpu: f32) {
        let steps = (wall / 0.1).ceil().max(1.0) as usize;
        for _ in 0..steps {
            self.wall += wall / steps as f32;
            self.cpu += cpu / steps as f32;
            if !self.lamp.tick(self.wall) && self.out_at.is_none() && self.lamp.is_dead() {
                self.out_at = Some(self.wall);
            }
        }
    }

    fn pictures(&self) -> usize {
        self.shots.len()
    }
}

impl Env for Machine {
    fn wall(&self) -> f32 {
        self.wall
    }
    fn cpu(&self) -> f32 {
        self.cpu
    }
    fn sleep(&mut self, secs: f32) {
        self.elapse(secs, 0.0);
    }
    fn stop(&self) -> bool {
        self.wall >= self.until || self.out_at.is_some()
    }
    fn percent(&self) -> i32 {
        (self.percent)(self.wall)
    }
    fn failed(&self) -> bool {
        false
    }
    fn pending(&mut self) -> bool {
        if !self.waiting {
            return false;
        }
        // The first picture is taken at once (the lamp is on); the second finds the UI thread stuck, the rest do not.
        if self.shots.len() == 2 && self.wall - self.sent_at < self.stuck {
            return true;
        }
        // The screen takes the picture and paints it.
        self.elapse(self.paint, 0.0);
        self.lamp.picture(self.wall);
        self.painted = Some(self.paint);
        self.waiting = false;
        true
    }
    fn show(&mut self, shot: &Shot) -> bool {
        self.elapse(self.wall_per, self.cpu_per);
        self.lamp.posted(self.wall);
        self.waiting = true;
        self.sent_at = self.wall;
        self.shots.push((self.wall, shot.pixels.is_some()));
        true
    }
    fn paint(&mut self) -> Option<f32> {
        self.painted.take()
    }
    fn resting(&mut self, until: f32) {
        self.lamp.resting(until);
    }
}

fn light(reduce: bool) -> Light {
    Light::new("Maya", 160, 100, reduce)
}

#[test]
fn on_a_busy_machine_the_light_stays_on() {
    // The review's machine: unsquashfs on every core, a picture is 0.18 s of the thread's own time and 1.8 s of the wall's.
    let mut m = Machine::new(0.18, 1.8, 0.054, 120.0);
    let end = drive(&mut light(false), &mut m);
    assert_eq!(end, End::Told);
    assert!(m.out_at.is_none(), "the lamp went out at {:?} after {} pictures", m.out_at, m.pictures());
    assert!(m.pictures() >= 20, "{}", m.pictures());
    assert!(m.cpu / m.wall <= 0.25, "never more than a quarter of a core: {}", m.cpu / m.wall);
}

#[test]
fn a_picture_that_takes_ten_times_its_processor_time_is_not_a_slow_one() {
    // 30 ms of processor time and 0.3 s of wall: slow by the wall's clock, quick by the thread's.
    let mut m = Machine::new(0.03, 0.3, 0.054, 100.0);
    assert_eq!(drive(&mut light(false), &mut m), End::Told);
    assert!(m.out_at.is_none() && m.pictures() > 50, "{} pictures", m.pictures());
}

#[test]
fn ten_slow_pictures_of_the_threads_own_time_end_the_light() {
    let mut m = Machine::new(0.3, 0.3, 0.054, 1000.0);
    assert_eq!(drive(&mut light(false), &mut m), End::GaveUp);
    assert_eq!(m.pictures(), 10);
}

#[test]
fn the_rest_is_of_both_sides_and_speeds_up_by_itself_when_the_screen_does() {
    let rate = |cpu: f32, paint: f32| {
        let mut m = Machine::new(cpu, cpu, paint, 60.0);
        assert_eq!(drive(&mut light(false), &mut m), End::Told);
        assert!(m.out_at.is_none());
        m.pictures() as f32 / 60.0
    };
    // 14 ms and 54 ms: three or four pictures a second (#2004 is on the screen's 54 ms).
    let now = rate(0.014, 0.054);
    assert!((3.0..=4.5).contains(&now), "{now} a second");
    // The screen at 6 ms: the light's own 14 ms is the pace of before, near twelve a second.
    let then = rate(0.014, 0.006);
    assert!(then > 8.0 && then <= 12.2, "{then} a second");
}

#[test]
fn a_name_that_cannot_be_written_is_the_plain_progress_and_no_picture_is_drawn() {
    let mut m = Machine::new(0.01, 0.01, 0.01, 30.0);
    let mut none = Light::new("Ma\u{10FFFF}", 160, 100, false);
    assert_eq!(drive(&mut none, &mut m), End::NoName);
    assert_eq!(m.pictures(), 0, "not dust without a name");
}

#[test]
fn with_reduce_motion_the_same_still_picture_is_not_sent_again() {
    let hold = |t: f32| if t < 5.0 { 0 } else { 50 };
    let run = |reduce: bool| {
        let mut m = Machine::new(0.01, 0.01, 0.01, 90.0);
        m.percent = Box::new(hold);
        assert_eq!(drive(&mut light(reduce), &mut m), End::Told);
        assert!(m.out_at.is_none(), "a still light is not a dead one: out at {:?}", m.out_at);
        m
    };
    let still = run(true);
    // The writing goes to 50 % in about 13 s, and then nothing moves: from 30 s on, no picture is sent.
    let late = still.shots.iter().filter(|(t, pixels)| *t > 30.0 && *pixels).count();
    assert_eq!(late, 0, "a picture that is the same as the last is sent {late} times");
    assert!(still.shots.iter().any(|(_, pixels)| *pixels), "the first picture is sent");
    assert!(still.shots.first().is_some_and(|(_, pixels)| *pixels));
    // With motion the water goes on, and so do the pictures.
    let moving = run(false);
    assert!(moving.shots.iter().filter(|(t, pixels)| *t > 30.0 && *pixels).count() > 50);
}

#[test]
fn the_end_is_a_picture_with_the_name_whole() {
    let mut m = Machine::new(0.01, 0.01, 0.01, 200.0);
    m.percent = Box::new(|_| 100);
    assert_eq!(drive(&mut light(false), &mut m), End::Whole);
    assert!(m.shots.last().is_some_and(|(_, pixels)| *pixels));
    assert!(m.wall < 12.0, "{}", m.wall);
}

#[test]
fn a_light_that_is_told_to_stop_stops_before_the_next_picture() {
    let mut m = Machine::new(0.01, 0.01, 0.01, 0.0);
    assert_eq!(drive(&mut light(false), &mut m), End::Told);
    assert_eq!(m.pictures(), 0);
}

#[test]
fn with_a_stuck_ui_thread_one_picture_waits_for_as_long_as_it_takes_and_no_second_is_handed_over() {
    // The UI thread takes the second picture 40 s late: nothing is sent behind it (it was a new 4 MB picture every 2 s).
    let mut m = Machine::new(0.014, 0.014, 0.054, 30.0);
    m.stuck = 40.0;
    assert_eq!(drive(&mut light(false), &mut m), End::Told);
    assert_eq!(m.pictures(), 2, "{} pictures, the last at {:?}", m.pictures(), m.shots.last());
    assert!(m.wall >= 30.0 && m.out_at.is_none(), "{} {:?}", m.wall, m.out_at);
}

#[test]
fn and_the_light_goes_on_when_the_ui_thread_is_free_again() {
    let mut m = Machine::new(0.014, 0.014, 0.054, 60.0);
    m.stuck = 10.0;
    assert_eq!(drive(&mut light(false), &mut m), End::Told);
    assert!(m.out_at.is_none(), "{:?}", m.out_at);
    assert!(m.pictures() > 20, "{}", m.pictures());
}
