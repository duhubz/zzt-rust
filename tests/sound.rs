//! Integration coverage for the portable `#PLAY` sound substitute.
//!
//! Reference: `SoundParse` and `SoundQueue`/`SoundTimerHandler`
//! (`reference/reconstruction-of-zzt/SRC/SOUNDS.PAS:60-339`).

use zzt_port::sound::{
    Sequencer, SoundPattern, SoundQueue, SoundQueueOutput, SoundRequest, SoundStep,
};

#[derive(Debug, Default)]
struct FakeOutput {
    sequencer: Sequencer,
}

impl SoundQueueOutput for FakeOutput {
    fn replace(&mut self, generation: u32, priority: i32, steps: &[SoundStep]) {
        self.sequencer.replace(generation, priority, steps);
    }

    fn append(&mut self, steps: &[SoundStep]) {
        self.sequencer.append(steps);
    }

    fn clear_program(&mut self) {
        self.sequencer.clear();
    }

    fn is_playing(&self) -> bool {
        self.sequencer.is_playing()
    }

    fn position_for(&self, generation: u32) -> usize {
        if self.sequencer.generation() == generation {
            self.sequencer.started()
        } else {
            0
        }
    }
}

impl FakeOutput {
    fn tick(&mut self) -> Option<SoundStep> {
        self.sequencer.tick()
    }
}

fn step(tone: u8, duration: u8) -> SoundStep {
    SoundStep { tone, duration }
}

// Reference: SRC/SOUNDS.PAS:223-339 parses `s004x114x9` into pairs of drum,
// rest, and duration bytes. GAME.PAS:648 passes this exact pattern to
// `SoundParse` for `PauseOnError`.
#[test]
fn parse_pause_on_error_sound() {
    let pattern = SoundPattern::parse("s004x114x9");
    assert_eq!(
        pattern.steps(),
        &[
            SoundStep {
                tone: 240,
                duration: 2,
            },
            SoundStep {
                tone: 240,
                duration: 2,
            },
            SoundStep {
                tone: 244,
                duration: 2,
            },
            SoundStep {
                tone: 0,
                duration: 2,
            },
            SoundStep {
                tone: 241,
                duration: 2,
            },
            SoundStep {
                tone: 241,
                duration: 2,
            },
            SoundStep {
                tone: 244,
                duration: 2,
            },
            SoundStep {
                tone: 0,
                duration: 2,
            },
            SoundStep {
                tone: 249,
                duration: 2,
            },
        ]
    );
}

// Reference: SRC/SOUNDS.PAS:273-282 moves the default octave 3 up and down.
#[test]
fn parse_octave_pattern() {
    assert_eq!(
        SoundPattern::parse("+c-c").steps(),
        &[
            SoundStep {
                tone: 64,
                duration: 1,
            },
            SoundStep {
                tone: 48,
                duration: 1,
            },
        ]
    );
}

// Reference: SRC/SOUNDS.PAS:196-212 decrements a byte counter, so a duration
// of 0 wraps to 255 and the step lasts 256 PIT ticks (wiki `Play`).
#[test]
fn zero_duration_step_wraps_to_256_ticks() {
    let mut queue = SoundQueue::default();
    let mut out = FakeOutput::default();
    queue.enqueue(&SoundRequest::from_text(-1, "t3c"), &mut out);

    assert_eq!(out.tick(), Some(step(48, 0)));
    for _ in 0..255 {
        assert_eq!(out.tick(), None);
    }
    assert!(out.is_playing());
    assert_eq!(out.tick(), None);
    assert!(!out.is_playing());
}

// Reference: SRC/SOUNDS.PAS:195-214 holds a step for its duration and starts
// the next step when the counter reaches zero.
#[test]
fn playback_advances_on_tick_durations() {
    let mut queue = SoundQueue::default();
    let mut out = FakeOutput::default();
    queue.enqueue(&SoundRequest::from_text(-1, "ic"), &mut out);

    assert_eq!(out.tick(), Some(step(48, 4)));
    assert_eq!(out.tick(), None);
    assert_eq!(out.tick(), None);
    assert_eq!(out.tick(), None);
    assert_eq!(out.tick(), None);
    assert!(!out.is_playing());
}

// Reference: SRC/ELEMENTS.PAS:1066 queues `#48#1#49#1#50#1` for an ammo
// pickup; SRC/ELEMENTS.PAS:1082 queues the gem chord.
#[test]
fn element_pickup_patterns_match_reference_bytes() {
    let ammo = SoundRequest::from_bytes(2, &[48, 1, 49, 1, 50, 1]);
    assert_eq!(ammo.priority, 2);
    assert_eq!(
        ammo.pattern.steps(),
        &[
            SoundStep {
                tone: 48,
                duration: 1,
            },
            SoundStep {
                tone: 49,
                duration: 1,
            },
            SoundStep {
                tone: 50,
                duration: 1,
            },
        ]
    );

    let gem = SoundRequest::from_bytes(2, &[64, 1, 55, 1, 52, 1, 48, 1]);
    assert_eq!(
        gem.pattern.steps(),
        &[
            SoundStep {
                tone: 64,
                duration: 1,
            },
            SoundStep {
                tone: 55,
                duration: 1,
            },
            SoundStep {
                tone: 52,
                duration: 1,
            },
            SoundStep {
                tone: 48,
                duration: 1,
            },
        ]
    );
}

// Reference: SRC/ELEMENTS.PAS:1379 queues the player shot with priority 2;
// SRC/GAME.PAS:1242 queues the damage cue with priority 2.
#[test]
fn element_effect_patterns_match_reference_bytes() {
    let shot = SoundRequest::from_bytes(2, &[64, 1, 48, 1, 32, 1]);
    assert_eq!(
        shot.pattern.steps(),
        &[
            SoundStep {
                tone: 64,
                duration: 1,
            },
            SoundStep {
                tone: 48,
                duration: 1,
            },
            SoundStep {
                tone: 32,
                duration: 1,
            },
        ]
    );

    let damage = SoundRequest::from_bytes(2, &[16, 1]);
    assert_eq!(
        damage.pattern.steps(),
        &[SoundStep {
            tone: 16,
            duration: 1,
        }]
    );

    // SRC/ELEMENTS.PAS:343 queues the bullet ricochet with priority 1.
    let ricochet = SoundRequest::from_bytes(1, &[249, 1]);
    assert_eq!(
        ricochet.pattern.steps(),
        &[SoundStep {
            tone: 249,
            duration: 1,
        }]
    );
}

// Reference: SRC/SOUNDS.PAS:60-79 lets a higher-priority element effect
// replace lower-priority playback, while priority -1 `#PLAY` appends.
#[test]
fn priority_controls_replacement_and_append() {
    let mut queue = SoundQueue::default();
    let mut out = FakeOutput::default();
    queue.enqueue(&SoundRequest::from_bytes(2, &[48, 4]), &mut out);
    assert_eq!(out.tick(), Some(step(48, 4)));

    queue.enqueue(&SoundRequest::from_bytes(3, &[64, 1]), &mut out);
    assert_eq!(out.tick(), Some(step(64, 1)));
    assert_eq!(out.tick(), None);
    assert!(!out.is_playing());

    queue.enqueue(&SoundRequest::from_bytes(2, &[48, 2]), &mut out);
    out.tick();
    queue.enqueue(&SoundRequest::from_text(-1, "c"), &mut out);
    assert_eq!(out.tick(), None);
    assert_eq!(out.tick(), Some(step(48, 1)));
}
