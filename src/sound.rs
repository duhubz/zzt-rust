//! Reference-faithful parsing, queue rules, and PIT sequencing for ZZT `#PLAY`.
//!
//! `SoundParse` (`reference/reconstruction-of-zzt/SRC/SOUNDS.PAS:223-339`) turns
//! the compact music syntax into tone/duration byte pairs, `SoundQueue`
//! (60-79) applies the priority/append rules, and `SoundTimerHandler` (184-216)
//! plays one step per PIT tick. `Sequencer` is the pure timer model used by the
//! `cpal` callback and the terminal-bell fallback.

/// One `SoundParse` output pair: a tone byte followed by a duration byte.
///
/// Tone `0` is a rest, `240..=249` selects a drum, and `1..=239` indexes the
/// reference frequency table (`SRC/SOUNDS.PAS:96-102`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SoundStep {
    pub tone: u8,
    pub duration: u8,
}

impl SoundStep {
    /// A rest byte (`X` in the source syntax) stays silent.
    pub fn is_rest(&self) -> bool {
        self.tone == 0
    }

    /// Drum codes `240..=249` play a short noise burst in the reference.
    pub fn is_drum(&self) -> bool {
        (240..=249).contains(&self.tone)
    }

    /// A note byte indexes the reference frequency table.
    pub fn is_note(&self) -> bool {
        self.tone != 0 && self.tone < 240
    }

    /// The terminal-bell fallback rings only for tones that actually sound in
    /// the reference (`SRC/SOUNDS.PAS:199-212`, DIV-242): valid nonzero
    /// `SoundFreqTable` entries and non-silent drums (`240..=249` except drum
    /// 3, which is 14 zero-frequency entries). Rests, silent `C!`/`B#`/high-C
    /// notes, drum 3, and out-of-bounds tones `250..=255` return `false`.
    pub fn rings_bell(&self) -> bool {
        if self.is_drum() {
            self.tone != 243
        } else {
            crate::audio::note_frequency(self.tone).is_some()
        }
    }
}

/// The reference stores a parsed duration in a `byte` counter and decrements it
/// each PIT tick (`SRC/SOUNDS.PAS:196-212`). A parsed duration of `0` therefore
/// wraps to `255` on the next `Dec`, so the step sounds for `256` ticks. This is
/// the documented triplet-underflow quirk (`t3`/`s3`, wiki `Play`); do not clamp
/// `0` to one tick.
pub(crate) fn effective_duration(duration: u8) -> u32 {
    if duration == 0 {
        256
    } else {
        u32::from(duration)
    }
}

/// A parsed `#PLAY` pattern.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SoundPattern {
    steps: Vec<SoundStep>,
}

impl SoundPattern {
    /// Parses the `SoundParse` syntax (`SRC/SOUNDS.PAS:223-339`).
    pub fn parse(input: &str) -> Self {
        let mut steps = Vec::new();
        let mut octave: i16 = 3;
        // `noteDuration: integer` is 16-bit signed (`SRC/SOUNDS.PAS:226, 266, 270`).
        let mut duration: i16 = 1;
        let mut chars = input.chars().peekable();

        while let Some(character) = chars.next() {
            match character.to_ascii_uppercase() {
                'T' => duration = 1,
                'S' => duration = 2,
                'I' => duration = 4,
                'Q' => duration = 8,
                'H' => duration = 16,
                'W' => duration = 32,
                // 16-bit Turbo Pascal wrapping arithmetic before `Chr`
                // truncates the value to a byte (`SRC/SOUNDS.PAS:266, 270`).
                '.' => duration = duration.wrapping_mul(3).wrapping_div(2),
                '3' => duration = duration.wrapping_div(3),
                '+' => octave = (octave + 1).min(6),
                '-' => octave = (octave - 1).max(1),
                'A'..='G' => {
                    let semitone = match character.to_ascii_uppercase() {
                        'C' => 0,
                        'D' => 2,
                        'E' => 4,
                        'F' => 5,
                        'G' => 7,
                        'A' => 9,
                        'B' => 11,
                        _ => unreachable!(),
                    };
                    let accidental = match chars.peek().map(|next| next.to_ascii_uppercase()) {
                        Some('!') => {
                            chars.next();
                            -1
                        }
                        Some('#') => {
                            chars.next();
                            1
                        }
                        _ => 0,
                    };
                    steps.push(SoundStep {
                        tone: (octave * 16 + semitone + accidental) as u8,
                        duration: duration as u8,
                    });
                }
                'X' => steps.push(SoundStep {
                    tone: 0,
                    duration: duration as u8,
                }),
                '0'..='9' => steps.push(SoundStep {
                    tone: 0xF0 + (character as u8 - b'0'),
                    duration: duration as u8,
                }),
                // The reference advances input for unknown characters.
                _ => {}
            }
        }

        Self { steps }
    }

    /// Builds a pattern from the reference raw tone/duration byte pairs used by
    /// element `SoundQueue` calls. An incomplete final pair is ignored.
    ///
    /// The reference's `SoundBuffer` keeps a lone trailing byte; every reference
    /// call site passes even-length parsed pairs, so the port requires even
    /// patterns and drops a lone trailing byte here.
    pub fn from_bytes(bytes: &[u8]) -> Self {
        let steps = bytes
            .chunks(2)
            .filter(|pair| pair.len() == 2)
            .map(|pair| SoundStep {
                tone: pair[0],
                duration: pair[1],
            })
            .collect();
        Self { steps }
    }

    /// The parsed tone/duration pairs in play order.
    pub fn steps(&self) -> &[SoundStep] {
        &self.steps
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }
}

/// One queued sound with the reference `SoundQueue` priority
/// (`SRC/SOUNDS.PAS:60-79`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundRequest {
    pub priority: i32,
    pub pattern: SoundPattern,
}

impl SoundRequest {
    /// A ZZT-OOP `#PLAY` pattern, queued with priority `-1`
    /// (`SRC/OOP.PAS:773-775`).
    pub fn from_text(priority: i32, text: &str) -> Self {
        Self {
            priority,
            pattern: SoundPattern::parse(text),
        }
    }

    /// A raw tone/duration byte pattern from an element handler.
    pub fn from_bytes(priority: i32, bytes: &[u8]) -> Self {
        Self {
            priority,
            pattern: SoundPattern::from_bytes(bytes),
        }
    }
}

/// The reference appends to a `SoundBuffer` of at most 255 bytes, i.e. 127
/// tone/duration pairs (`SRC/SOUNDS.PAS:73-75`). The cap counts the steps
/// remaining in the buffer, not the step currently sounding.
pub const MAX_BUFFER_STEPS: usize = 127;

/// Fixed program capacity for the independent PIT sequencer. The reference's
/// 255-byte `SoundBuffer` holds at most 127 unplayed pairs: a replace truncates
/// to that limit and every append first drops the already-played prefix
/// (`SRC/SOUNDS.PAS:65-75`). The sequencer compacts on append so the buffer
/// stays bounded and accepted appends always play.
pub const MAX_PROGRAM_STEPS: usize = MAX_BUFFER_STEPS;

/// The reference `SoundQueue` output. The queue rules live in [`SoundQueue`];
/// the output owns the program and reports how far the independent PIT clock
/// has played it.
pub trait SoundQueueOutput {
    /// Replaces the program and resets playback to its first step. The first
    /// step starts on the next PIT tick, like `SoundQueue` setting
    /// `SoundDurationCounter := 1` (`SRC/SOUNDS.PAS:65-70`).
    fn replace(&mut self, _generation: u32, _priority: i32, _steps: &[SoundStep]) {}
    /// Appends steps to the playing program (`SRC/SOUNDS.PAS:70-76`).
    ///
    /// The reference trims the buffer to the unplayed suffix before appending
    /// (`SoundBuffer := Copy(SoundBuffer, SoundBufferPos, ...)`;
    /// `SoundBufferPos := 1`), so implementations restart their internal buffer
    /// index at the trimmed suffix. `position_for` must still report the
    /// absolute started count since the last replace.
    fn append(&mut self, _steps: &[SoundStep]) {}
    /// `SoundClearQueue` (`SRC/SOUNDS.PAS:81-86`).
    fn clear_program(&mut self) {}
    /// The reference `SoundIsPlaying` global.
    fn is_playing(&self) -> bool {
        false
    }
    /// The absolute number of program steps the output has started since the
    /// last replace, or `0` when the generation does not match (a replace is
    /// still pending). It is not reset when the output compacts its buffer.
    fn position_for(&self, _generation: u32) -> usize {
        0
    }
}

/// The reference `SoundQueue` rules (`SRC/SOUNDS.PAS:60-79`).
///
/// The queue keeps the logical program and the reference priority state. The
/// independent sound clock in the output owns playback position and
/// `SoundIsPlaying`; `enqueue` reads them, just like the reference foreground
/// reads the ISR-updated globals. The output reports the absolute number of
/// steps it has started since the last replace, so the append cap stays exact
/// even when the output compacts its buffer.
/// Generations use the full non-zero `u32` range (`1..=u32::MAX`) so the 64-bit
/// audio command ring never masks or collides with command tag bits.
#[derive(Debug, Default)]
pub struct SoundQueue {
    block_queueing: bool,
    priority: i32,
    generation: u32,
    /// The logical buffer: every tone/duration pair queued since the last
    /// replace, after any odd-tail shift (see `shift_for_odd_tail`).
    program: Vec<SoundStep>,
    /// Absolute steps the output has started since the last replace.
    started: usize,
    /// The reference's lone 255th byte after an over-long replace: the tone of
    /// the 128th pair. It is never played unless an append extends the buffer.
    odd_tail: Option<u8>,
    playing: bool,
}

impl SoundQueue {
    /// Queues a pattern using the reference `SoundQueue` rules
    /// (`SRC/SOUNDS.PAS:60-79`): replace an idle buffer; append priority `-1`
    /// patterns while playing when the 255-byte buffer has room; replace a
    /// playing buffer when a non-negative priority is at least the current
    /// priority and the current priority is not `-1`; drop everything else.
    /// Requests are dropped while `SoundBlockQueueing` is set
    /// (`SRC/SOUNDS.PAS:62`).
    pub fn enqueue(&mut self, request: &SoundRequest, out: &mut dyn SoundQueueOutput) {
        if self.block_queueing {
            return;
        }

        self.started = out.position_for(self.generation);
        self.playing = out.is_playing();
        let steps = request.pattern.steps();

        if !self.playing {
            self.replace(request.priority, steps, out);
            return;
        }

        // Exact `SRC/SOUNDS.PAS:63-77` structure: when already playing,
        // accept if `priority = -1` or `(priority >= SoundCurrentPriority and
        // SoundCurrentPriority <> -1)`, then replace iff `priority >= 0`, else
        // append (so negative priorities below `-1` append instead of replacing).
        let accepted =
            request.priority == -1 || (self.priority != -1 && request.priority >= self.priority);
        if !accepted {
            return;
        }

        if request.priority >= 0 {
            self.replace(request.priority, steps, out);
        } else {
            // Reference: `(Length(SoundBuffer) + Length(pattern)) < 255` after
            // trimming the played prefix (`SRC/SOUNDS.PAS:71-75`). The buffer
            // is two bytes per unplayed pair, plus the lone 255th byte left by
            // an over-long replace. The output compacts its buffer on append,
            // so the accepted steps always fit.
            let remaining = self.program.len().saturating_sub(self.started);
            let odd_tail = usize::from(self.odd_tail.is_some());
            if 2 * remaining + odd_tail + 2 * steps.len() < 255 {
                let appended = self.shift_for_odd_tail(steps);
                self.program.extend_from_slice(&appended);
                out.append(&appended);
            }
        }
    }

    /// The reference appends raw bytes after the trimmed suffix. When an
    /// over-long replace left a lone 255th tone, that tone is paired with the
    /// appended pattern's first tone, and every following pair shifts by one
    /// byte (`SRC/SOUNDS.PAS:199-212`): the appended pattern's last duration
    /// becomes the new lone byte and is not played until another append.
    fn shift_for_odd_tail(&mut self, steps: &[SoundStep]) -> Vec<SoundStep> {
        let Some(tail) = self.odd_tail else {
            return steps.to_vec();
        };
        let Some(first) = steps.first() else {
            return Vec::new();
        };

        let mut shifted = Vec::with_capacity(steps.len());
        shifted.push(SoundStep {
            tone: tail,
            duration: first.tone,
        });
        for pair in steps.windows(2) {
            shifted.push(SoundStep {
                tone: pair[0].duration,
                duration: pair[1].tone,
            });
        }
        self.odd_tail = Some(steps[steps.len() - 1].duration);
        shifted
    }

    fn next_generation(&mut self) -> u32 {
        let next = self.generation.wrapping_add(1);
        self.generation = if next == 0 { 1 } else { next };
        self.generation
    }

    fn replace(&mut self, priority: i32, steps: &[SoundStep], out: &mut dyn SoundQueueOutput) {
        // The reference `SoundBuffer` is a 255-byte Pascal string, so a replace
        // truncates to 127 tone/duration pairs plus the lone 128th tone byte
        // (`SRC/SOUNDS.PAS:65-70`).
        self.odd_tail = (steps.len() > MAX_BUFFER_STEPS).then(|| steps[MAX_BUFFER_STEPS].tone);
        let steps = &steps[..steps.len().min(MAX_BUFFER_STEPS)];
        let generation = self.next_generation();
        self.priority = priority;
        self.program.clear();
        self.program.extend_from_slice(steps);
        self.started = 0;
        // `SoundQueue` always sets `SoundIsPlaying := true` even for an empty
        // pattern; `SoundTimerHandler` clears it on the next PIT tick
        // (`SRC/SOUNDS.PAS:77`, `199-201`).
        self.playing = true;
        out.replace(generation, priority, steps);
    }

    /// `SoundClearQueue` (`SRC/SOUNDS.PAS:81-86`). This does not reset the
    /// death block; leaving play resets it separately (`SRC/GAME.PAS:1594`,
    /// `1607`).
    pub fn clear(&mut self, out: &mut dyn SoundQueueOutput) {
        self.next_generation();
        self.program.clear();
        self.started = 0;
        self.odd_tail = None;
        self.playing = false;
        out.clear_program();
    }

    /// Resets the reference `SoundBlockQueueing` global
    /// (`SRC/GAME.PAS:1607`). Called when play exits, not on every queue clear.
    pub fn reset_block_queueing(&mut self) {
        self.block_queueing = false;
    }

    /// Sets the reference `SoundBlockQueueing` global (`SRC/SOUNDS.PAS:36`).
    /// Existing playback continues; only new requests are dropped.
    pub fn set_block_queueing(&mut self, block: bool) {
        self.block_queueing = block;
    }

    /// Whether new requests are currently dropped (`SoundBlockQueueing`).
    pub fn block_queueing(&self) -> bool {
        self.block_queueing
    }

    /// Whether the logical queue still has a step to play. The authoritative
    /// `SoundIsPlaying` lives in the output; this is for tests and diagnostics.
    pub fn is_playing(&self) -> bool {
        self.playing || self.started < self.program.len()
    }

    /// The logical program for tests and diagnostics.
    pub fn program(&self) -> &[SoundStep] {
        &self.program
    }

    pub fn priority(&self) -> i32 {
        self.priority
    }
}

/// The reference `SoundTimerHandler` sequencing (`SRC/SOUNDS.PAS:184-216`).
///
/// One call to [`tick`](Self::tick) is one PIT tick. The first step starts on
/// the tick after the program is loaded, exactly like `SoundQueue` setting
/// `SoundDurationCounter := 1`. A step with duration `d` sounds for `d` ticks
/// for `d >= 1`; a duration of `0` wraps to `256` ticks
/// (`SRC/SOUNDS.PAS:196-212`). The next step starts on the tick after that.
#[derive(Debug, Clone)]
pub struct Sequencer {
    program: [SoundStep; MAX_PROGRAM_STEPS],
    len: usize,
    position: usize,
    /// Absolute steps started since the last replace or clear. Unlike
    /// `position`, it is not reset when the buffer compacts, so the foreground
    /// `SoundQueue` can compute the unplayed pair count from the logical
    /// program length minus this value.
    started: u32,
    current: Option<SoundStep>,
    remaining: u32,
    generation: u32,
    priority: i32,
    /// Mirrors `SoundIsPlaying` (`SRC/SOUNDS.PAS:77, 199-201`): set true on
    /// `replace` even for an empty pattern and cleared on the next PIT tick
    /// once no step remains.
    playing: bool,
}

impl Default for Sequencer {
    fn default() -> Self {
        Self {
            program: [SoundStep::default(); MAX_PROGRAM_STEPS],
            len: 0,
            position: 0,
            started: 0,
            current: None,
            remaining: 0,
            generation: 0,
            priority: -1,
            playing: false,
        }
    }
}

impl Sequencer {
    pub fn replace(&mut self, generation: u32, priority: i32, steps: &[SoundStep]) {
        self.len = 0;
        self.position = 0;
        self.started = 0;
        self.current = None;
        self.remaining = 0;
        self.generation = generation;
        self.priority = priority;
        self.playing = true;
        self.append(steps);
    }

    pub fn append(&mut self, steps: &[SoundStep]) {
        // `SoundQueue` trims the played prefix before every append
        // (`SRC/SOUNDS.PAS:71-75`), so the buffer only ever holds unplayed
        // pairs. The currently sounding step lives in `current`/`remaining`,
        // not in the program array. Clamp safely instead of panicking on the
        // real-time audio thread if a caller passes extra steps.
        self.compact();
        let room = MAX_PROGRAM_STEPS - self.len;
        let count = steps.len().min(room);
        self.program[self.len..self.len + count].copy_from_slice(&steps[..count]);
        self.len += count;
    }

    /// Drops the already-started prefix, like `SoundBuffer := Copy(SoundBuffer,
    /// SoundBufferPos, Length(SoundBuffer) - SoundBufferPos + 1);
    /// SoundBufferPos := 1` (`SRC/SOUNDS.PAS:71-72`). The current step's
    /// duration counter is separate (`SoundDurationCounter`), so playback is
    /// unaffected, and `started` keeps counting absolutely.
    pub(crate) fn compact(&mut self) {
        let started = self.position.min(self.len);
        self.program.copy_within(started..self.len, 0);
        self.len -= started;
        self.position = 0;
    }

    pub fn clear(&mut self) {
        self.len = 0;
        self.position = 0;
        self.started = 0;
        self.current = None;
        self.remaining = 0;
        self.playing = false;
    }

    /// One PIT tick. Returns the step that starts on this tick, if any.
    pub fn tick(&mut self) -> Option<SoundStep> {
        if self.current.is_some() {
            self.remaining = self.remaining.saturating_sub(1);
            if self.remaining == 0 {
                self.current = None;
            }
        }
        if self.current.is_none() {
            if self.position < self.len {
                let step = self.program[self.position];
                self.position += 1;
                self.started = self.started.wrapping_add(1);
                self.current = Some(step);
                self.remaining = effective_duration(step.duration);
                self.playing = true;
                return Some(step);
            }
            self.playing = false;
        }
        None
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn position(&self) -> usize {
        self.position
    }

    /// Absolute steps started since the last replace or clear, used by
    /// `SoundQueue`'s append cap.
    pub fn started(&self) -> usize {
        self.started as usize
    }

    pub fn generation(&self) -> u32 {
        self.generation
    }

    pub fn priority(&self) -> i32 {
        self.priority
    }

    pub fn current(&self) -> Option<SoundStep> {
        self.current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(priority: i32, text: &str) -> SoundRequest {
        SoundRequest::from_text(priority, text)
    }

    // Reference: SRC/SOUNDS.PAS:283-326 maps A..G to semitones 0,2,4,5,7,9,11
    // and packs `noteOctave * $10 + noteTone` into the tone byte.
    #[test]
    fn parse_default_octave_and_notes() {
        assert_eq!(
            SoundPattern::parse("cdefgab").steps(),
            &[
                SoundStep {
                    tone: 48,
                    duration: 1
                },
                SoundStep {
                    tone: 50,
                    duration: 1
                },
                SoundStep {
                    tone: 52,
                    duration: 1
                },
                SoundStep {
                    tone: 53,
                    duration: 1
                },
                SoundStep {
                    tone: 55,
                    duration: 1
                },
                SoundStep {
                    tone: 57,
                    duration: 1
                },
                SoundStep {
                    tone: 59,
                    duration: 1
                },
            ]
        );
    }

    // Reference: SRC/SOUNDS.PAS:273-282 clamps octave changes to 1..=6.
    #[test]
    fn parse_octave_shifts_and_clamps() {
        assert_eq!(
            SoundPattern::parse("+c-c").steps(),
            &[
                SoundStep {
                    tone: 64,
                    duration: 1
                },
                SoundStep {
                    tone: 48,
                    duration: 1
                },
            ]
        );
        assert_eq!(
            SoundPattern::parse("-c").steps(),
            &[SoundStep {
                tone: 32,
                duration: 1
            }]
        );
        assert_eq!(
            SoundPattern::parse("++++++c").steps(),
            &[SoundStep {
                tone: 96,
                duration: 1
            }]
        );
        assert_eq!(
            SoundPattern::parse("------c").steps(),
            &[SoundStep {
                tone: 16,
                duration: 1
            }]
        );
    }

    // Reference: SRC/SOUNDS.PAS:241-268 sets durations from T/S/I/Q/H/W, dots,
    // and triplets.
    #[test]
    fn parse_duration_prefixes() {
        assert_eq!(
            SoundPattern::parse("tsc").steps(),
            &[SoundStep {
                tone: 48,
                duration: 2
            }]
        );
        assert_eq!(
            SoundPattern::parse("ic").steps(),
            &[SoundStep {
                tone: 48,
                duration: 4
            }]
        );
        assert_eq!(
            SoundPattern::parse("qc").steps(),
            &[SoundStep {
                tone: 48,
                duration: 8
            }]
        );
        assert_eq!(
            SoundPattern::parse("hc").steps(),
            &[SoundStep {
                tone: 48,
                duration: 16
            }]
        );
        assert_eq!(
            SoundPattern::parse("wc").steps(),
            &[SoundStep {
                tone: 48,
                duration: 32
            }]
        );
        assert_eq!(
            SoundPattern::parse("ic.c").steps(),
            &[
                SoundStep {
                    tone: 48,
                    duration: 4
                },
                SoundStep {
                    tone: 48,
                    duration: 6
                },
            ]
        );
        assert_eq!(
            SoundPattern::parse("3c").steps(),
            &[SoundStep {
                tone: 48,
                duration: 0
            }]
        );
    }

    // Reference: SRC/SOUNDS.PAS:315-324 applies `!`/`#` before packing the tone
    // byte, so `c!` at octave 3 is $2F and `b#` is $3C.
    #[test]
    fn parse_accidentals() {
        assert_eq!(
            SoundPattern::parse("c#").steps(),
            &[SoundStep {
                tone: 49,
                duration: 1
            }]
        );
        assert_eq!(
            SoundPattern::parse("c!").steps(),
            &[SoundStep {
                tone: 47,
                duration: 1
            }]
        );
        assert_eq!(
            SoundPattern::parse("b#").steps(),
            &[SoundStep {
                tone: 60,
                duration: 1
            }]
        );
    }

    // Reference: SRC/SOUNDS.PAS:328-335 emits #0 for `X` and `$F0 + digit` for
    // drums, so `0`..`9` become 240..249.
    #[test]
    fn parse_rests_and_drums() {
        assert_eq!(
            SoundPattern::parse("xc0x9").steps(),
            &[
                SoundStep {
                    tone: 0,
                    duration: 1
                },
                SoundStep {
                    tone: 48,
                    duration: 1
                },
                SoundStep {
                    tone: 240,
                    duration: 1
                },
                SoundStep {
                    tone: 0,
                    duration: 1
                },
                SoundStep {
                    tone: 249,
                    duration: 1
                },
            ]
        );
        assert!(SoundPattern::parse("").is_empty());
    }

    #[test]
    fn parse_skips_unknown_characters_and_is_case_insensitive() {
        assert_eq!(
            SoundPattern::parse("C z").steps(),
            &[SoundStep {
                tone: 48,
                duration: 1
            }]
        );
        assert_eq!(
            SoundPattern::parse("sC").steps(),
            &[SoundStep {
                tone: 48,
                duration: 2
            }]
        );
    }

    // Reference: SRC/SOUNDS.PAS:226, 266, 270, 326 keep `noteDuration` as a
    // 16-bit signed `integer` before `Chr` truncates it to a byte.
    #[test]
    fn parse_truncates_durations_to_a_byte() {
        assert_eq!(
            SoundPattern::parse("w.......c").steps(),
            &[SoundStep {
                tone: 48,
                duration: 34
            }]
        );
        // 16 dots wrap past `i16::MAX` (13986 * 3 = -23578, div 2 = -11789,
        // div 3 = -3929, `as u8` = 167); `i32` arithmetic would yield 123.
        assert_eq!(
            SoundPattern::parse("w................3c").steps(),
            &[SoundStep {
                tone: 48,
                duration: 167
            }]
        );
        // 23 dots under 16-bit signed arithmetic yields 39 (`i32` yields 83).
        assert_eq!(
            SoundPattern::parse("w.......................c").steps(),
            &[SoundStep {
                tone: 48,
                duration: 39
            }]
        );
        let long = format!("w{}c", ".".repeat(200));
        assert_eq!(SoundPattern::parse(&long).steps().len(), 1);
    }

    // Reference: `SoundQueue` (`SRC/SOUNDS.PAS:65-77`) replaces while
    // playing only when `priority >= 0`, so a negative priority `< -1` that
    // passes the outer priority check takes the append branch; and an empty
    // replace still sets `SoundIsPlaying := true` until the next PIT tick.
    #[test]
    fn queue_handles_negative_priority_append_and_empty_replace_edges() {
        let mut queue = SoundQueue::default();
        let mut out = FakeOutput::default();

        queue.enqueue(&SoundRequest::from_bytes(-2, &[48, 1]), &mut out);
        assert!(out.is_playing());
        // A second `-2` passes `(priority >= SoundCurrentPriority and
        // SoundCurrentPriority <> -1)` and has `priority < 0`, so it appends.
        queue.enqueue(&SoundRequest::from_bytes(-2, &[50, 1]), &mut out);
        assert_eq!(queue.program(), &[step(48, 1), step(50, 1)]);

        // Clear, then replace with an empty pattern: `SoundIsPlaying` stays
        // true until the next PIT tick clears it (`SRC/SOUNDS.PAS:77, 199-201`).
        queue.clear(&mut out);
        assert!(!out.is_playing());
        queue.enqueue(&SoundRequest::from_bytes(2, &[]), &mut out);
        assert!(queue.is_playing());
        assert!(out.is_playing());
        assert_eq!(out.sequencer.tick(), None);
        assert!(!out.is_playing());
    }

    // Reference: `SoundTimerHandler` (`SRC/SOUNDS.PAS:199-212`, DIV-242)
    // produces silence for rests, `SoundFreqTable[tone] = 0` (`c!`, `b#`,
    // `C11..C14`), drum 3 (`243`), and out-of-bounds tones `250..=255`.
    #[test]
    fn rings_bell_skips_silent_notes_drum_three_and_oob_tones() {
        // Sounding notes and drums ring.
        assert!(step(48, 1).rings_bell()); // C3
        for drum in [240, 241, 242, 244, 245, 246, 247, 248, 249] {
            assert!(step(drum, 1).rings_bell(), "drum {drum} should ring");
        }
        // Rests, silent table entries (`c!`, `b#`), drum 3, and OOB 250..=255 stay silent.
        assert!(!step(0, 1).rings_bell());
        for silent in [
            SoundPattern::parse("c!").steps()[0].tone,
            SoundPattern::parse("b#").steps()[0].tone,
            15,  // --c!
            108, // +++b#
            176, // C11 -> 0 in ZZT 3.2
            243, // drum 3 (all zeros)
        ] {
            assert!(
                !step(silent, 1).rings_bell(),
                "tone {silent} must be silent"
            );
        }
        for oob in 250..=255 {
            assert!(!step(oob, 1).rings_bell(), "OOB tone {oob} must be silent");
        }
    }

    fn step(tone: u8, duration: u8) -> SoundStep {
        SoundStep { tone, duration }
    }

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

    // Reference: SRC/SOUNDS.PAS:60-79 replaces an idle buffer and adopts the
    // new priority.
    #[test]
    fn queue_replaces_an_idle_buffer() {
        let mut queue = SoundQueue::default();
        let mut out = FakeOutput::default();
        queue.enqueue(&SoundRequest::from_bytes(2, &[48, 1]), &mut out);
        assert_eq!(out.sequencer.priority(), 2);
        assert!(out.is_playing());
        assert_eq!(out.tick(), Some(step(48, 1)));
        assert_eq!(out.tick(), None);
        assert!(!out.is_playing());
    }

    // Reference: SRC/SOUNDS.PAS:70-76 appends priority -1 patterns while
    // playing when the 255-byte buffer has room.
    #[test]
    fn queue_appends_priority_minus_one_while_playing() {
        let mut queue = SoundQueue::default();
        let mut out = FakeOutput::default();
        queue.enqueue(&SoundRequest::from_bytes(5, &[48, 2]), &mut out);
        assert_eq!(out.tick(), Some(step(48, 2)));

        queue.enqueue(&play(-1, "d"), &mut out);
        assert_eq!(out.tick(), None);
        assert_eq!(out.tick(), Some(step(50, 1)));
        assert_eq!(out.tick(), None);
    }

    // Reference: SRC/SOUNDS.PAS:62-66 drops a lower-priority request while a
    // non-negative pattern is playing.
    #[test]
    fn queue_drops_lower_priority_while_playing() {
        let mut queue = SoundQueue::default();
        let mut out = FakeOutput::default();
        queue.enqueue(&SoundRequest::from_bytes(5, &[48, 2]), &mut out);
        out.tick();

        queue.enqueue(&SoundRequest::from_bytes(2, &[50, 1]), &mut out);
        assert_eq!(out.tick(), None);
        assert_eq!(out.tick(), None);
        assert!(!out.is_playing());
    }

    // Reference: SRC/SOUNDS.PAS:62-67 replaces the buffer for an equal or
    // higher non-negative priority.
    #[test]
    fn queue_replaces_for_equal_or_higher_priority() {
        let mut queue = SoundQueue::default();
        let mut out = FakeOutput::default();
        queue.enqueue(&SoundRequest::from_bytes(2, &[48, 4]), &mut out);
        out.tick();

        queue.enqueue(&SoundRequest::from_bytes(3, &[50, 1]), &mut out);
        assert_eq!(out.tick(), Some(step(50, 1)));
        assert_eq!(out.tick(), None);

        queue.enqueue(&SoundRequest::from_bytes(3, &[52, 2]), &mut out);
        out.tick();
        queue.enqueue(&SoundRequest::from_bytes(3, &[53, 1]), &mut out);
        assert_eq!(out.tick(), Some(step(53, 1)));
    }

    // Reference: SRC/SOUNDS.PAS:62-66 ignores a non-negative request while a
    // priority -1 pattern is playing because SoundCurrentPriority is -1.
    #[test]
    fn queue_ignores_element_priority_while_play_is_playing() {
        let mut queue = SoundQueue::default();
        let mut out = FakeOutput::default();
        queue.enqueue(&play(-1, "c"), &mut out);
        out.tick();

        queue.enqueue(&SoundRequest::from_bytes(2, &[50, 1]), &mut out);
        assert_eq!(out.tick(), None);
        assert!(!out.is_playing());
    }

    // Reference: SRC/SOUNDS.PAS:36,349 initializes SoundBlockQueueing false,
    // and SRC/SOUNDS.PAS:62 drops every SoundQueue request while it is set.
    #[test]
    fn queue_block_queueing_drops_new_requests() {
        let mut queue = SoundQueue::default();
        let mut out = FakeOutput::default();
        assert!(!queue.block_queueing());

        queue.set_block_queueing(true);
        queue.enqueue(&play(-1, "cde"), &mut out);

        assert!(!out.is_playing());
        assert_eq!(out.tick(), None);
    }

    // Reference: SRC/ELEMENTS.PAS:1349 sets SoundBlockQueueing after the death
    // cue is queued; SRC/SOUNDS.PAS:60-79 leaves the current buffer playing.
    #[test]
    fn queue_block_queueing_keeps_existing_playback_running() {
        let mut queue = SoundQueue::default();
        let mut out = FakeOutput::default();
        queue.enqueue(&SoundRequest::from_bytes(5, &[32, 2, 35, 2]), &mut out);
        assert_eq!(out.tick(), Some(step(32, 2)));

        queue.set_block_queueing(true);
        queue.enqueue(&play(-1, "d"), &mut out);

        assert_eq!(out.tick(), None);
        assert_eq!(out.tick(), Some(step(35, 2)));
        assert_eq!(out.tick(), None);
        assert_eq!(out.tick(), None);
        assert!(!out.is_playing());
    }

    // Reference: SRC/SOUNDS.PAS:81-86 SoundClearQueue does not reset
    // SoundBlockQueueing; SRC/GAME.PAS:1594/1607 resets it only when play
    // exits.
    #[test]
    fn queue_clear_keeps_the_block_until_leaving_play() {
        let mut queue = SoundQueue::default();
        let mut out = FakeOutput::default();
        queue.set_block_queueing(true);
        queue.clear(&mut out);

        assert!(queue.block_queueing());
        queue.enqueue(&play(-1, "c"), &mut out);
        assert!(!out.is_playing());

        queue.reset_block_queueing();
        queue.enqueue(&play(-1, "c"), &mut out);
        assert_eq!(out.tick(), Some(step(48, 1)));
    }

    // Reference: the append guard is `(Length(SoundBuffer) + Length(pattern)) <
    // 255` after trimming the played prefix (`SRC/SOUNDS.PAS:71-75`). With one
    // of the 127 pairs started, 126 pairs (252 bytes) remain; adding two pairs
    // (4 bytes) reaches 256 bytes and is rejected.
    #[test]
    fn queue_rejects_appends_past_the_buffer_cap() {
        let mut queue = SoundQueue::default();
        let mut out = FakeOutput::default();
        queue.enqueue(&play(-1, &"c".repeat(127)), &mut out);
        assert_eq!(out.tick(), Some(step(48, 1)));

        queue.enqueue(&play(-1, "de"), &mut out);
        let mut count = 1;
        while out.tick().is_some() {
            count += 1;
        }
        assert_eq!(count, 127);
    }

    // Reference: a `SoundBuffer` is a 255-byte Pascal string, so a replace
    // truncates to 127 pairs (`SRC/SOUNDS.PAS:65-70`).
    #[test]
    fn queue_replaces_with_the_reference_buffer_cap() {
        let mut queue = SoundQueue::default();
        let mut out = FakeOutput::default();
        let long = "c".repeat(137);
        queue.enqueue(&play(-1, &long), &mut out);

        assert_eq!(queue.program().len(), 127);
        assert_eq!(out.sequencer.len(), 127);
    }

    // Reference: `SoundBuffer := pattern` copies at most 255 bytes
    // (`SRC/SOUNDS.PAS:67`), i.e. 127 full tone/duration pairs plus the lone
    // tone of the 128th pair. The lone byte is not played because
    // `SoundTimerHandler` stops when `SoundBufferPos >= Length(SoundBuffer)`
    // (`199-201`), so the 128th pair never plays.
    #[test]
    fn queue_replace_keeps_the_first_127_pairs_of_an_over_long_pattern() {
        let mut queue = SoundQueue::default();
        let mut out = FakeOutput::default();
        // 130 pairs = 260 bytes; the reference keeps bytes 1..=255.
        let bytes: Vec<u8> = (0..130u8).flat_map(|tone| [tone, 1]).collect();
        queue.enqueue(&SoundRequest::from_bytes(-1, &bytes), &mut out);

        // The logical program holds the 127 playable pairs; the lone 128th
        // tone is kept separately for a possible append.
        assert_eq!(queue.program().len(), 127);
        assert_eq!(queue.program()[126], step(126, 1));

        let mut played = Vec::new();
        while let Some(next) = out.tick() {
            played.push(next);
        }
        assert_eq!(played.len(), 127);
        assert_eq!(played[126], step(126, 1));
    }

    // Reference: the append guard is `(Length(SoundBuffer) + Length(pattern)) <
    // 255` measured after trimming the played prefix (`SRC/SOUNDS.PAS:71-75`),
    // so the cap counts only the steps left to play. A full 127-pair buffer
    // with one step started has 126 left: one appended pair fits (127), and the
    // next two are rejected.
    #[test]
    fn queue_append_cap_counts_the_steps_left_in_the_buffer() {
        let mut queue = SoundQueue::default();
        let mut out = FakeOutput::default();
        let full: Vec<u8> = std::iter::repeat_n([48u8, 1], 127).flatten().collect();
        queue.enqueue(&SoundRequest::from_bytes(-1, &full), &mut out);
        assert_eq!(out.tick(), Some(step(48, 1)));

        // 126 remain, so 126 + 1 = 127 fits; 127 + 2 = 129 does not.
        queue.enqueue(&SoundRequest::from_bytes(-1, &[64, 1]), &mut out);
        queue.enqueue(&SoundRequest::from_bytes(-1, &[65, 1, 66, 1]), &mut out);

        let mut played = vec![step(48, 1)];
        while let Some(next) = out.tick() {
            played.push(next);
        }
        assert_eq!(played.len(), 128);
        assert_eq!(played.last(), Some(&step(64, 1)));
        assert!(!played.contains(&step(65, 1)));
        assert!(!played.contains(&step(66, 1)));
    }

    // Reference: `SoundBuffer := pattern` keeps 255 bytes, so an over-long
    // replace leaves 127 pairs plus the lone tone byte of the 128th pair
    // (`SRC/SOUNDS.PAS:67`). The append guard counts that byte, so with one
    // step started the buffer holds 253 bytes and one appended pair is
    // rejected (`71-75`); playback then stops before the lone byte (`199-201`).
    #[test]
    fn queue_odd_tail_rejects_an_append_that_would_exceed_255_bytes() {
        let mut queue = SoundQueue::default();
        let mut out = FakeOutput::default();
        // 130 pairs of (tone, 1); the lone 128th tone is 127.
        let bytes: Vec<u8> = (0..130u8).flat_map(|tone| [tone, 1]).collect();
        queue.enqueue(&SoundRequest::from_bytes(-1, &bytes), &mut out);
        assert_eq!(out.tick(), Some(step(0, 1)));

        // 126 pairs + the lone byte = 253 bytes; 253 + 2 is not < 255.
        queue.enqueue(&SoundRequest::from_bytes(-1, &[64, 1]), &mut out);

        let mut played = 1;
        while out.tick().is_some() {
            played += 1;
        }
        assert_eq!(played, 127);
    }

    // Reference: an accepted append after an over-long replace pairs the lone
    // 128th tone with the appended pattern's first tone and shifts the rest by
    // one byte; the appended pattern's last duration becomes the new lone byte
    // and is not played (`SRC/SOUNDS.PAS:71-75`, `199-212`).
    #[test]
    fn queue_odd_tail_shifts_accepted_appends_by_one_byte() {
        let mut queue = SoundQueue::default();
        let mut out = FakeOutput::default();
        let bytes: Vec<u8> = (0..130u8).flat_map(|tone| [tone, 1]).collect();
        queue.enqueue(&SoundRequest::from_bytes(-1, &bytes), &mut out);
        assert_eq!(out.tick(), Some(step(0, 1)));
        assert_eq!(out.tick(), Some(step(1, 1)));

        // 125 pairs + the lone tone 127 = 251 bytes; 251 + 2 < 255, so the
        // append is accepted and becomes `(127, 64)` with lone byte `7`.
        queue.enqueue(&SoundRequest::from_bytes(-1, &[64, 7]), &mut out);
        let mut played = vec![step(0, 1), step(1, 1)];
        for _ in 0..10 {
            played.push(out.tick().expect("one step per tick"));
        }

        // The next append pairs the lone byte `7` with tone `50`; duration `3`
        // is left over.
        queue.enqueue(&SoundRequest::from_bytes(-1, &[50, 3]), &mut out);

        // Drain through the shifted steps, whose durations are longer than one
        // tick, so a `None` tick does not mean the program ended.
        loop {
            if let Some(next) = out.tick() {
                played.push(next);
            }
            if !out.is_playing() {
                break;
            }
        }
        assert_eq!(played.len(), 129);
        assert_eq!(played[127], step(127, 64));
        assert_eq!(played[128], step(7, 50));
        assert!(!out.is_playing());
    }

    // Reference: every append trims the played prefix (`SRC/SOUNDS.PAS:71-75`),
    // so the buffer never exceeds 127 unplayed pairs and later appends still
    // play after a full replace has been partly consumed.
    #[test]
    fn queue_plays_appends_after_a_full_replace_is_partly_played() {
        let mut queue = SoundQueue::default();
        let mut out = FakeOutput::default();
        let full: Vec<u8> = std::iter::repeat_n([48u8, 1], 127).flatten().collect();
        queue.enqueue(&SoundRequest::from_bytes(-1, &full), &mut out);
        for _ in 0..100 {
            assert_eq!(out.tick(), Some(step(48, 1)));
        }

        // 27 remain; the append keeps the buffer at 28 unplayed pairs.
        queue.enqueue(&SoundRequest::from_bytes(-1, &[64, 1]), &mut out);

        let mut played = 100;
        let mut last = None;
        while let Some(next) = out.tick() {
            last = Some(next);
            played += 1;
        }
        assert_eq!(played, 128);
        assert_eq!(last, Some(step(64, 1)));
        assert!(!out.is_playing());
    }

    // Reference: after 127 pairs have started, the buffer is exhausted but the
    // last pair still sounds, so `SoundIsPlaying` is true and `SoundQueue` still
    // appends. The trim is empty, so `(0 + Length(pattern)) < 255` accepts a
    // full 127-pair append (`SRC/SOUNDS.PAS:65-75`, `199-201`).
    #[test]
    fn queue_accepts_a_full_append_while_the_last_step_sounds() {
        let mut queue = SoundQueue::default();
        let mut out = FakeOutput::default();
        let full: Vec<u8> = std::iter::repeat_n([48u8, 1], 127).flatten().collect();
        queue.enqueue(&SoundRequest::from_bytes(-1, &full), &mut out);
        for _ in 0..127 {
            assert_eq!(out.tick(), Some(step(48, 1)));
        }
        assert!(out.is_playing());

        let append: Vec<u8> = std::iter::repeat_n([64u8, 1], 127).flatten().collect();
        queue.enqueue(&SoundRequest::from_bytes(-1, &append), &mut out);

        let mut played = 127;
        loop {
            if out.tick().is_some() {
                played += 1;
            }
            if !out.is_playing() {
                break;
            }
        }
        assert_eq!(played, 254);
    }

    #[test]
    fn queue_keeps_the_logical_program() {
        let mut queue = SoundQueue::default();
        let mut out = FakeOutput::default();
        queue.enqueue(&play(-1, "cde"), &mut out);
        assert_eq!(queue.program(), &[step(48, 1), step(50, 1), step(52, 1)]);
    }

    // Reference: SRC/SOUNDS.PAS:195-214 decrements the duration counter each
    // PIT tick and starts the next step when it reaches zero. The first step
    // starts on the tick after the program is loaded.
    #[test]
    fn sequencer_starts_the_first_step_on_the_next_tick() {
        let mut seq = Sequencer::default();
        seq.replace(1, 2, &[step(48, 1), step(50, 1)]);
        assert!(seq.is_playing());
        assert_eq!(seq.current(), None);
        assert_eq!(seq.tick(), Some(step(48, 1)));
        assert_eq!(seq.tick(), Some(step(50, 1)));
        assert_eq!(seq.tick(), None);
        assert!(!seq.is_playing());
    }

    // A step's duration counts PIT ticks.
    #[test]
    fn sequencer_duration_counts_pit_ticks() {
        let mut seq = Sequencer::default();
        seq.replace(1, 0, &[step(48, 3)]);
        assert_eq!(seq.tick(), Some(step(48, 3)));
        assert_eq!(seq.tick(), None);
        assert_eq!(seq.tick(), None);
        assert_eq!(seq.tick(), None);
        assert!(!seq.is_playing());
    }

    // Rests consume their duration silently.
    #[test]
    fn sequencer_consumes_rests_without_starting_a_tone() {
        let mut seq = Sequencer::default();
        seq.replace(1, 0, &[step(0, 1), step(48, 1)]);
        assert_eq!(seq.tick(), Some(step(0, 1)));
        assert_eq!(seq.tick(), Some(step(48, 1)));
    }

    // Reference: the duration counter is a byte (`SRC/SOUNDS.PAS:196-212`), so
    // a parsed duration of 0 wraps to 255 and the step lasts 256 PIT ticks.
    // Wiki `Play` documents the `t3`/`s3` triplet underflow.
    #[test]
    fn sequencer_zero_duration_wraps_to_256_ticks() {
        let mut seq = Sequencer::default();
        seq.replace(1, 0, &[step(48, 0), step(50, 1)]);
        assert_eq!(seq.tick(), Some(step(48, 0)));
        for _ in 0..255 {
            assert_eq!(seq.tick(), None);
        }
        assert_eq!(seq.tick(), Some(step(50, 1)));
        assert_eq!(seq.tick(), None);
        assert!(!seq.is_playing());
    }

    // A replace resets the position; an append drops the played prefix and
    // restarts the position at the unplayed suffix, like `SoundQueue`'s
    // `SoundBuffer := Copy(...)` + `SoundBufferPos := 1`
    // (`SRC/SOUNDS.PAS:71-72`).
    #[test]
    fn sequencer_replace_resets_and_append_compacts_the_played_prefix() {
        let mut seq = Sequencer::default();
        seq.replace(1, 2, &[step(48, 1), step(50, 1)]);
        assert_eq!(seq.tick(), Some(step(48, 1)));
        assert_eq!(seq.position(), 1);

        seq.append(&[step(52, 1)]);
        assert_eq!(seq.position(), 0);
        assert_eq!(seq.len(), 2);
        // The absolute counter survives the compaction for the queue's cap.
        assert_eq!(seq.started(), 1);
        assert_eq!(seq.tick(), Some(step(50, 1)));
        assert_eq!(seq.tick(), Some(step(52, 1)));

        seq.replace(2, 3, &[step(64, 1)]);
        assert_eq!(seq.generation(), 2);
        assert_eq!(seq.position(), 0);
        // A replace resets the absolute counter.
        assert_eq!(seq.started(), 0);
        assert_eq!(seq.tick(), Some(step(64, 1)));

        seq.clear();
        assert_eq!(seq.started(), 0);
    }
}
