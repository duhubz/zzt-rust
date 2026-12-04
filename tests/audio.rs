//! Hardware-free coverage for the public audio helpers and `PitchPlayer`.
//!
//! Reference: `SRC/SOUNDS.PAS:88-103` (frequency table), `105-131` (drum
//! tables), and `133-142` (`SoundPlayDrum`).

use std::sync::{Arc, Mutex};

use zzt_port::audio::{AudioError, AudioSink, PitchPlayer, drum_sequence, note_frequency};
use zzt_port::sound::{SoundQueueOutput, SoundStep};

#[derive(Default)]
struct MockState {
    played: Vec<(SoundStep, u32)>,
    paused: Option<bool>,
    cleared: bool,
    failed: bool,
}

struct MockSink {
    state: Arc<Mutex<MockState>>,
    fail_play: bool,
}

impl SoundQueueOutput for MockSink {}

impl AudioSink for MockSink {
    fn play(&mut self, step: SoundStep, tick_ms: u32) -> Result<(), AudioError> {
        if self.fail_play {
            return Err(AudioError::Playback("mock failure".to_string()));
        }
        self.state
            .lock()
            .expect("mock state")
            .played
            .push((step, tick_ms));
        Ok(())
    }

    fn set_paused(&mut self, paused: bool) {
        self.state.lock().expect("mock state").paused = Some(paused);
    }

    fn clear(&mut self) {
        self.state.lock().expect("mock state").cleared = true;
    }

    fn is_failed(&self) -> bool {
        self.state.lock().expect("mock state").failed
    }
}

fn mock_player(fail_play: bool) -> (PitchPlayer, Arc<Mutex<MockState>>) {
    let state = Arc::new(Mutex::new(MockState::default()));
    let sink = MockSink {
        state: Arc::clone(&state),
        fail_play,
    };
    (PitchPlayer::with_sink(Box::new(sink)), state)
}

#[test]
fn note_frequencies_follow_the_reference_iterative_table() {
    assert_eq!(note_frequency(16), Some(64.0)); // C1
    assert_eq!(note_frequency(48), Some(256.0)); // C3 (`ZZT.EXE` 3.2 `Real48`, P0R.5)
    assert_eq!(note_frequency(49), Some(271.0)); // C#3
    assert_eq!(note_frequency(64), Some(512.0)); // C4
    assert_eq!(note_frequency(96), Some(2048.0)); // C6
}

#[test]
fn rests_and_unfilled_tones_are_silent() {
    assert_eq!(note_frequency(0), None);
    assert_eq!(note_frequency(1), None); // octave 0
    assert_eq!(note_frequency(15), None); // octave 0, semitone 15
    assert_eq!(note_frequency(108), None); // semitone 12
    assert_eq!(note_frequency(239), None); // semitone 15
    // In `ZZT.EXE` 3.2 (TP 5.5 `Real48`), octave 11-14 C entries wrap `65536`
    // to `0` (silent); these are unreachable from `#PLAY` (octaves clamp 1..=6).
    assert_eq!(note_frequency(176), None);
    assert_eq!(note_frequency(192), None);
    assert_eq!(note_frequency(208), None);
    assert_eq!(note_frequency(224), None);
    assert_eq!(note_frequency(240), None); // drum
    assert_eq!(note_frequency(255), None);
}

#[test]
fn drum_tables_are_deterministic_and_reference_lengths() {
    assert_eq!(drum_sequence(240), Some(&[3200u16][..]));
    for tone in 241..=249 {
        assert_eq!(drum_sequence(tone).map(<[u16]>::len), Some(14));
    }
    // Reference: drums 4 and 9 use `Random` (`SRC/SOUNDS.PAS:118`, `130`) from
    // the unit-init seed 0 (`SRC/SOUNDS.PAS:341-343`, before `SRC/ZZT.PAS:146`).
    // Runtime-confirmed against genuine `ZZT.EXE` 3.2 `DS:0x8D0A` (DIV-029).
    assert_eq!(drum_sequence(244).map(|steps| steps[0]), Some(500));
    assert_eq!(drum_sequence(244).map(|steps| steps[13]), Some(606));
    assert_eq!(drum_sequence(249).map(|steps| steps[0]), Some(378));
    assert_eq!(drum_sequence(249).map(|steps| steps[13]), Some(426));
    assert_eq!(drum_sequence(250), None);
    assert_eq!(drum_sequence(0), None);
}

#[test]
fn mock_sink_records_playback_pause_and_clear() {
    let (mut player, state) = mock_player(false);
    let step = SoundStep {
        tone: 48,
        duration: 2,
    };

    assert!(!player.is_failed());
    assert!(player.play_step(step, 55).is_ok());
    player.set_paused(true);
    player.set_paused(false);
    player.clear();

    let state = state.lock().expect("mock state");
    assert_eq!(state.played, vec![(step, 55)]);
    assert_eq!(state.paused, Some(false));
    assert!(state.cleared);
}

#[test]
fn play_failure_is_reported_and_failure_flag_is_visible() {
    let (mut player, _state) = mock_player(true);
    assert_eq!(
        player
            .play_step(
                SoundStep {
                    tone: 48,
                    duration: 1
                },
                55
            )
            .expect_err("mock sink should fail")
            .to_string(),
        "audio playback failed: mock failure"
    );
    assert!(player.is_failed());
}

#[test]
fn null_player_is_silent_and_never_fails() {
    let mut player = PitchPlayer::null();
    assert!(!player.is_failed());
    assert!(
        player
            .play_step(
                SoundStep {
                    tone: 0,
                    duration: 1
                },
                55
            )
            .is_ok()
    );
    player.set_paused(true);
    player.clear();
    assert!(!player.is_failed());
}
