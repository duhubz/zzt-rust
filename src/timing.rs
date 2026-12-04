//! Reference DOS timing constants shared by the game loop and the sound clock.
//!
//! ZZT's game loop and sound player both hang off the 18.2065 Hz PIT timer
//! (`SoundTimerHandler`, `SRC/SOUNDS.PAS:184-216`) and DOS hundredths
//! (`SoundHasTimeElapsed`, `SRC/SOUNDS.PAS:156-182`). The PIT period is
//! `65536 / 1193182` seconds, i.e. about 54.9255 ms. [`TickTimeCounter`] is the
//! foreground PIT timer, and [`BoardClock`] is the injectable DOS wall clock
//! behind the board-time limit (DIV-092, ADR 0056).

use std::time::{Duration, Instant};

/// One PIT timer tick (`65536 / 1193182` seconds).
pub const PIT_TICK: Duration = Duration::from_nanos(54_925_490);

/// The PIT period in whole microseconds, for sample-clock arithmetic.
pub const PIT_TICK_MICROS: u64 = 54_925;

/// The number of PIT ticks needed to accumulate `hundredths` DOS hundredths.
///
/// `SoundHasTimeElapsed` compares against DOS hundredths, which advance in
/// 5/6-hundredth steps once per PIT tick. The steady-state `GetTime` path (after
/// `SoundCheckTimeIntr` switches `UseSystemTimeForElapsed`, `SOUNDS.PAS:144-182`)
/// increments by 5 then 6 after a boundary, so a duration of `d` hundredths
/// needs the first `k` where `5, 11, 16, 22, ...` reaches `d`. This is the
/// reference's measured speed mapping (Wiki of ZZT Tick table): speed 1-2 = 1
/// tick, 3-5 = 2 ticks, 6-8 = 3 ticks. The reference also has a startup
/// `TimerTicks * 6` path before that switch; the port models the steady-state
/// table. A phase-dependent one-tick result for `d = 6` is possible in DOS, but
/// the measured effective table uses two ticks.
pub fn pit_ticks_for_hundredths(hundredths: u32) -> u32 {
    if hundredths == 0 {
        return 0;
    }

    let mut ticks = 0;
    let mut accumulated = 0;
    while accumulated < hundredths {
        ticks += 1;
        accumulated += if ticks % 2 == 1 { 5 } else { 6 };
    }
    ticks
}

/// The reference game-cycle period for `TickTimeDuration` hundredths
/// (`SRC/GAME.PAS:1511`, `SRC/SOUNDS.PAS:156-182`).
///
/// A duration of `0` is the reference's uncapped loop (speed `0`, and the
/// game-over branch in `ElementPlayerTick`, `SRC/ELEMENTS.PAS:1348`).
pub fn tick_period(tick_time_duration: i16) -> Option<Duration> {
    if tick_time_duration <= 0 {
        return None;
    }
    let ticks = pit_ticks_for_hundredths(u32::from(tick_time_duration as u16));
    Some(PIT_TICK * ticks)
}

/// `SoundHasTimeElapsed(TickTimeCounter, 25)` in the paused branch
/// (`SRC/GAME.PAS:1520`): 25 DOS hundredths = five PIT ticks (~274.6 ms).
pub const PAUSE_BLINK_HUNDREDTHS: i16 = 25;

/// `SoundHasTimeElapsed(TickTimeCounter, 15)` in the editor cursor loop
/// (`SRC/EDITOR.PAS:651`): 15 DOS hundredths = three PIT ticks (~164.8 ms).
pub const EDITOR_BLINK_HUNDREDTHS: i16 = 15;

/// The reference `TickTimeCounter` (`GAMEVARS.PAS:194`) driven by
/// `SoundHasTimeElapsed` (`SOUNDS.PAS:156-182`).
///
/// DOS keeps one global counter and one helper. Every consumer passes the same
/// counter and a duration in hundredths; a successful check resets it. The port
/// keeps one counter per foreground loop but preserves the check/reset
/// semantics, so the play cycle, the paused blink, and the editor cursor share a
/// phase exactly like the reference.
#[derive(Debug, Clone)]
pub struct TickTimeCounter {
    /// The counter's epoch, the phase origin for the PIT grid.
    epoch: Instant,
    anchor: Instant,
}

impl TickTimeCounter {
    pub fn new(now: Instant) -> Self {
        Self {
            epoch: now,
            anchor: now,
        }
    }

    /// Starts with an anchor in the past, like the zero-initialized global.
    /// The one-second offset covers every `SoundHasTimeElapsed` duration in the
    /// reference (the longest is the 25-hundredth paused blink), so the first
    /// check always fires.
    pub fn stale(now: Instant) -> Self {
        Self {
            epoch: now,
            anchor: now.checked_sub(Duration::from_secs(1)).unwrap_or(now),
        }
    }

    pub fn reset(&mut self, now: Instant) {
        self.anchor = self.grid_time(now);
    }

    /// Non-mutating `SoundHasTimeElapsed` check. A duration of `0` is the
    /// reference's uncapped loop, so it is always due.
    pub fn is_due(&self, hundredths: i16, now: Instant) -> bool {
        match tick_period(hundredths) {
            Some(period) => now.saturating_duration_since(self.anchor) >= period,
            None => true,
        }
    }

    /// The last PIT-grid boundary at or before `now`. DOS stores `hSecsTotal`
    /// from `TimerTicks * 6`/`GetTime`, both of which only change on PIT
    /// interrupts (`SRC/SOUNDS.PAS:168-178`), so a check that wakes a little
    /// late still stores the grid value and does not accumulate drift.
    fn grid_time(&self, now: Instant) -> Instant {
        let elapsed = now.saturating_duration_since(self.epoch);
        let ticks = elapsed.as_nanos() / PIT_TICK.as_nanos();
        let ticks = u32::try_from(ticks).unwrap_or(u32::MAX);
        self.epoch + PIT_TICK * ticks
    }

    /// Resets the counter, as `SoundHasTimeElapsed` does when it returns true.
    /// The anchor snaps back to the PIT grid instead of the wake-up instant, so
    /// a late wake-up does not move the next deadline.
    pub fn fire(&mut self, now: Instant) {
        self.anchor = self.grid_time(now);
    }

    /// `SoundHasTimeElapsed`: check and reset on fire.
    pub fn has_elapsed(&mut self, hundredths: i16, now: Instant) -> bool {
        if self.is_due(hundredths, now) {
            self.fire(now);
            true
        } else {
            false
        }
    }

    /// Time until the next fire, or `ZERO` when already due/uncapped.
    pub fn remaining(&self, hundredths: i16, now: Instant) -> Duration {
        match tick_period(hundredths) {
            Some(period) => period.saturating_sub(now.saturating_duration_since(self.anchor)),
            None => Duration::ZERO,
        }
    }
}

/// The reference DOS wall clock in hundredths that
/// `SoundHasTimeElapsed(World.Info.BoardTimeHsec, 100)` compares against
/// (`SRC/SOUNDS.PAS:156-182`, `SRC/ELEMENTS.PAS:1481-1483`).
///
/// DOS reads `GetTime` for every check, so the clock advances with wall time
/// while the player is paused, in a modal, on the title/menu screen, or dead;
/// only `ElementPlayerTick` runs the time-limit block. The port injects the
/// current instant instead of owning a TUI `Instant` anchor, so fake-clock tests
/// can drive pause/modal/menu/death intervals without wall-clock sleeps
/// (DIV-092, ADR 0056).
#[derive(Debug, Clone)]
pub struct BoardClock {
    anchor: Instant,
}

impl BoardClock {
    pub fn new(now: Instant) -> Self {
        Self { anchor: now }
    }

    /// Consumes the whole hundredths elapsed since the anchor and advances it by
    /// those hundredths, preserving the sub-millisecond remainder so real
    /// (non-integral) tick durations do not make the board clock run slow.
    pub fn take_hsecs(&mut self, now: Instant) -> u32 {
        let elapsed = now.saturating_duration_since(self.anchor);
        let hsecs = u32::try_from(elapsed.as_millis() / 10).unwrap_or(u32::MAX);
        self.anchor += Duration::from_millis(u64::from(hsecs) * 10);
        hsecs
    }

    /// Discards elapsed time instead of counting it. The only remaining caller is
    /// the port-only too-small terminal overlay, which freezes the game until the
    /// layout fits; reference-defined pause/modal/menu/dead time keeps counting
    /// on the DOS wall clock (`SRC/SOUNDS.PAS:156-182`, DIV-092, ADR 0056).
    pub fn discard(&mut self, now: Instant) {
        self.anchor = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: `TickTimeDuration := TickSpeed * 2` hundredths
    // (`SRC/GAME.PAS:1511`); DOS hundredths advance 5/6 per 18.2065 Hz PIT tick
    // (`SRC/SOUNDS.PAS:156-182`). The effective periods are 1 tick for speeds
    // 1-2, 2 ticks for 3-5, and 3 ticks for 6-8.
    #[test]
    fn tick_period_quantizes_to_pit_ticks() {
        assert_eq!(pit_ticks_for_hundredths(2), 1);
        assert_eq!(pit_ticks_for_hundredths(4), 1);
        assert_eq!(pit_ticks_for_hundredths(6), 2);
        assert_eq!(pit_ticks_for_hundredths(8), 2);
        assert_eq!(pit_ticks_for_hundredths(10), 2);
        assert_eq!(pit_ticks_for_hundredths(12), 3);
        assert_eq!(pit_ticks_for_hundredths(14), 3);
        assert_eq!(pit_ticks_for_hundredths(16), 3);

        assert_eq!(tick_period(0), None);
        assert_eq!(tick_period(2), Some(PIT_TICK));
        assert_eq!(tick_period(8), Some(PIT_TICK * 2));
        assert_eq!(tick_period(16), Some(PIT_TICK * 3));
    }

    // The default speed is 4, i.e. 8 hundredths, which is two PIT ticks
    // (~109.9 ms, 9.1 Hz).
    #[test]
    fn default_speed_is_two_pit_ticks() {
        let period = tick_period(8).expect("default speed is capped");
        assert_eq!(period, PIT_TICK * 2);
        assert!((period.as_millis() as u64) == 109);
        assert_eq!(pit_ticks_for_hundredths(8), 2);
    }

    // A longer duration needs the first PIT-tick count whose 5/6 accumulation
    // reaches it; the helper is not a plain division by 6.
    #[test]
    fn hundredths_above_the_slider_range_continue_the_5_6_sequence() {
        assert_eq!(pit_ticks_for_hundredths(17), 4);
        assert_eq!(pit_ticks_for_hundredths(22), 4);
        assert_eq!(pit_ticks_for_hundredths(23), 5);
    }

    // Reference: `SoundHasTimeElapsed` compares DOS hundredths accumulated 5/6
    // per PIT tick (`SRC/SOUNDS.PAS:156-182`). The play cycle uses
    // `TickTimeDuration := TickSpeed * 2` (`SRC/GAME.PAS:1511`), the paused
    // blink 25 hundredths (`1519-1533`), and the editor cursor 15
    // (`SRC/EDITOR.PAS:651`).
    #[test]
    fn counter_fires_on_pit_boundaries() {
        let base = Instant::now();
        let counter = TickTimeCounter::new(base);

        assert!(!counter.is_due(8, base + PIT_TICK));
        assert!(counter.is_due(8, base + PIT_TICK * 2));

        let counter = TickTimeCounter::new(base);
        assert!(!counter.is_due(EDITOR_BLINK_HUNDREDTHS, base + PIT_TICK * 2));
        assert!(counter.is_due(EDITOR_BLINK_HUNDREDTHS, base + PIT_TICK * 3));

        let counter = TickTimeCounter::new(base);
        assert!(!counter.is_due(PAUSE_BLINK_HUNDREDTHS, base + PIT_TICK * 4));
        assert!(counter.is_due(PAUSE_BLINK_HUNDREDTHS, base + PIT_TICK * 5));
    }

    // Reference: a duration of `0` is the uncapped game-over loop
    // (`SRC/ELEMENTS.PAS:1348`), so the check always succeeds.
    #[test]
    fn counter_zero_duration_is_always_due() {
        let now = Instant::now();
        let counter = TickTimeCounter::new(now);
        assert!(counter.is_due(0, now));
        assert_eq!(counter.remaining(0, now), Duration::ZERO);
    }

    // `SoundHasTimeElapsed` resets the counter only when it returns true
    // (`SRC/SOUNDS.PAS:156-182`); a failed check leaves the anchor alone.
    #[test]
    fn counter_fire_and_reset_semantics() {
        let base = Instant::now();
        let mut counter = TickTimeCounter::new(base);
        assert!(!counter.is_due(8, base + PIT_TICK));
        assert_eq!(
            counter.remaining(8, base + PIT_TICK),
            PIT_TICK,
            "a failed check must not move the anchor"
        );

        let fire_at = base + PIT_TICK;
        counter.fire(fire_at);
        assert!(!counter.is_due(8, fire_at + PIT_TICK));
        assert!(counter.is_due(8, fire_at + PIT_TICK * 2));

        let mut counter = TickTimeCounter::new(base);
        assert!(counter.has_elapsed(8, base + PIT_TICK * 2));
        assert!(!counter.has_elapsed(8, base + PIT_TICK * 2 + PIT_TICK));
        assert!(counter.has_elapsed(8, base + PIT_TICK * 4));
    }

    // The reference shares one counter between the play cycle and the paused
    // blink (`SRC/GAME.PAS:1511`, `1519-1533`), so a pause fire shifts the next
    // cycle deadline.
    #[test]
    fn counter_shared_phase_coupling() {
        let base = Instant::now();
        let mut counter = TickTimeCounter::new(base);

        assert!(counter.has_elapsed(8, base + PIT_TICK * 2));
        // Five PIT ticks after the cycle fire the pause blink is due and
        // resets the same counter.
        assert!(counter.has_elapsed(PAUSE_BLINK_HUNDREDTHS, base + PIT_TICK * 7));
        // The next two-tick cycle is measured from the pause fire, not the
        // cycle fire.
        assert!(!counter.is_due(8, base + PIT_TICK * 8));
        assert!(counter.is_due(8, base + PIT_TICK * 9));
    }

    #[test]
    fn counter_remaining_saturates() {
        let now = Instant::now();
        let counter = TickTimeCounter::stale(now);
        assert_eq!(counter.remaining(8, now), Duration::ZERO);
        assert!(counter.is_due(8, now));

        let mut counter = TickTimeCounter::new(now);
        counter.reset(now + PIT_TICK);
        assert_eq!(counter.remaining(8, now), PIT_TICK * 2);
    }

    // The reference global starts at zero, so the first cycle fires
    // immediately (`SRC/GAMEVARS.PAS:194`).
    #[test]
    fn counter_stale_is_due_immediately() {
        let now = Instant::now();
        let mut counter = TickTimeCounter::stale(now);
        assert!(counter.has_elapsed(8, now));
        assert!(!counter.has_elapsed(8, now + PIT_TICK));
    }

    // Reference: `SoundHasTimeElapsed` compares DOS hundredths
    // (`SRC/SOUNDS.PAS:168-178`), so the board clock consumes whole hundredths
    // and keeps the sub-millisecond remainder in its anchor. The fake instants
    // stand in for the DOS wall clock, so no test sleeps.
    #[test]
    fn board_clock_consumes_whole_hundredths_and_keeps_the_remainder() {
        let base = Instant::now();
        let mut clock = BoardClock::new(base);

        assert_eq!(clock.take_hsecs(base + Duration::from_nanos(55_900_000)), 5);
        // The anchor advanced by 50 ms, so the 5.9 ms remainder carries: 60 ms
        // since the new anchor is six hundredths.
        assert_eq!(clock.take_hsecs(base + Duration::from_millis(110)), 6);
        assert_eq!(clock.take_hsecs(base + Duration::from_millis(110)), 0);
    }

    // The port-only too-small terminal overlay discards elapsed time so a resize
    // does not charge the board clock; reference-defined frozen states count
    // (`SRC/SOUNDS.PAS:156-182`, DIV-092, ADR 0056).
    #[test]
    fn board_clock_discard_drops_elapsed_time() {
        let base = Instant::now();
        let mut clock = BoardClock::new(base);

        clock.discard(base + Duration::from_secs(2));
        assert_eq!(clock.take_hsecs(base + Duration::from_secs(2)), 0);
        assert_eq!(clock.take_hsecs(base + Duration::from_millis(2_050)), 5);
    }

    // Reference: `SoundHasTimeElapsed` measures against the
    // DOS PIT/hundredth grid (`TimerTicks * 6` or `GetTime`, `SRC/SOUNDS.PAS:168-178`),
    // so a slow wake-up does not move the next deadline. `fire` snaps the anchor
    // back to the last PIT boundary.
    #[test]
    fn tick_counter_keeps_the_pit_grid_in_dos() {
        let base = Instant::now();
        let mut counter = TickTimeCounter::new(base);
        // Eight hundredths is two PIT ticks; fire one millisecond after the
        // grid boundary, like a slow host wake-up.
        assert!(counter.has_elapsed(8, base + PIT_TICK * 2 + Duration::from_millis(1)));
        // DOS stores the grid time, so the next two-tick boundary is due at
        // four PIT ticks. The port re-anchored to the wake-up and is not due.
        assert!(
            counter.is_due(8, base + PIT_TICK * 4),
            "DOS's PIT/hundredth grid keeps the next fire at four PIT ticks"
        );
    }

    // A slow wake-up every cycle must not accumulate: the anchor stays on the
    // PIT grid, so ten late two-tick fires still leave the next deadline at
    // twenty-two PIT ticks (`SRC/SOUNDS.PAS:168-178`).
    #[test]
    fn tick_counter_does_not_accumulate_wake_latency() {
        let base = Instant::now();
        let mut counter = TickTimeCounter::new(base);
        for step in 1..=10u64 {
            let now = base + PIT_TICK * (step as u32 * 2) + Duration::from_millis(step);
            assert!(counter.has_elapsed(8, now));
        }
        assert!(
            counter.is_due(8, base + PIT_TICK * 22),
            "the tenth fire anchors at base + 20 PIT ticks, not + 10 ms"
        );
    }
}
