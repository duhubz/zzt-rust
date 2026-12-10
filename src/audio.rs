//! Portable PC-speaker pitch synthesis and the reference PIT sound clock.
//!
//! The DOS player programs the PC speaker from `SoundParse` tone/duration pairs
//! (`reference/reconstruction-of-zzt/SRC/SOUNDS.PAS:184-216`). It runs on the
//! 18.2065 Hz PIT timer interrupt, independently of the game loop, so music
//! keeps its tempo at every game speed and keeps playing while a text window
//! blocks. The port mirrors that with a sequencer inside the `cpal` output
//! callback: the callback advances one duration unit per PIT tick and generates
//! the square wave, while the main thread only applies the reference
//! `SoundQueue` rules and pushes program commands.
//!
//! The direct `Sound(110)`/`NoSound` movement blip uses the direct-step path,
//! while `#PLAY`, element cues, and the editor's `PauseOnError` pattern queue
//! through `SoundQueue` on the callback PIT sequencer.

#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;
use std::sync::atomic::{
    AtomicBool, AtomicI32, AtomicU8, AtomicU16, AtomicU32, AtomicU64, Ordering, fence,
};

#[cfg(not(target_arch = "wasm32"))]
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

#[cfg(not(target_arch = "wasm32"))]
use crate::sound::effective_duration;
use crate::sound::{MAX_PROGRAM_STEPS, Sequencer, SoundQueueOutput, SoundStep};

/// The square-wave amplitude. Low enough to avoid harsh clipping while still
/// audible over the terminal bell.
const AMPLITUDE: f32 = 0.1;

/// One-pole RC low-pass cutoff frequency (Hz) modeling the acoustic roll-off of
/// an internal PC speaker cone and removing step clicks on note boundaries
/// (ADR 0070).
const LOWPASS_CUTOFF_HZ: f32 = 4_500.0;

/// Residual magnitude below which the low-pass state snaps to exact zero during
/// silence to avoid subnormal floats in the audio callback.
const LOWPASS_DENORMAL_FLOOR: f32 = 1e-6;

/// Duration (microseconds) of the direct `Sound(110)`/`NoSound` movement blip
/// (`SRC/ELEMENTS.PAS:1394-1403`). Models the brief ~50–200 µs speaker-gate
/// pulse on a 1991 286/386 PC rather than a heavy 1 ms DC thump on modern
/// headphones/speakers.
const MOVEMENT_BLIP_US: u64 = 200;

/// Relative amplitude multiplier for the direct movement blip so the footstep
/// click stays subtle beneath normal `#PLAY` tones.
const MOVEMENT_BLIP_GAIN: f32 = 0.45;

/// Fixed-point phase scale for the square-wave generator.
const PHASE_SCALE: f64 = (1u64 << 32) as f64;

/// The PIT input clock (`1193182 Hz`) and divisor (`65536`) used to derive the
/// reference timer tick.
const PIT_INPUT_HZ: u64 = 1_193_182;
const PIT_DIVISOR: u64 = 65_536;

/// A typed audio initialization or playback failure.
#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("no audio output device is available")]
    NoDevice,
    #[error("no F32 audio output format is available")]
    UnsupportedFormat,
    #[error("could not query the audio output device: {0}")]
    Device(String),
    #[error("could not build the audio output stream: {0}")]
    BuildStream(String),
    #[error("could not start the audio output stream: {0}")]
    StartStream(String),
    #[error("audio playback failed: {0}")]
    Playback(String),
}

/// The `SoundInitFreqTable` frequency for a tone byte
/// (`SRC/SOUNDS.PAS:88-103`).
///
/// The reference fills `SoundFreqTable[octave * 16 + note]` iteratively:
/// `ln2 := Ln(2)`, `noteStep := Exp(ln2 / 12)`, then for each octave
/// `noteBase := Exp(octave * ln2) * 32`, truncating each semitone and
/// multiplying by `noteStep`. In genuine 1991 `ZZT.EXE` 3.2 (Turbo Pascal 5.5
/// 6-byte `Real48`, runtime-dumped from `DS:0x89F6`), octave C
/// boundaries evaluate to exact powers of two (`C3 = 256`, `C4 = 512`, ...,
/// `C10 = 32768`), and octaves `11..=14` wrap `65536` to `0` (silent). The
/// port stores the authentic `ZZT.EXE` 3.2 table verbatim in
/// `SOUND_FREQ_TABLE`.
///
/// Tone `0` is a rest. Tones `1..=239` use `octave = tone >> 4` and
/// `semitone = tone & 0x0F`; only octaves `1..=14` and semitones `0..=11` are
/// filled. Tone `240..=255` selects a drum (`SRC/SOUNDS.PAS:206-209`), and a
/// zero entry is silence.
pub fn note_frequency(tone: u8) -> Option<f32> {
    let value = *SOUND_FREQ_TABLE.get(usize::from(tone))?;
    if value == 0 {
        return None;
    }
    Some(f32::from(value))
}

/// The authentic `ZZT.EXE` 3.2 `SoundFreqTable` entries for tones `0..=239`
/// (`SRC/SOUNDS.PAS:88-103`, runtime-dumped from `ZZT.EXE` 3.2 `DS:0x89F6`).
///
/// Turbo Pascal 5.5 6-byte `Real48` `Exp(octave * Ln(2)) * 32` evaluates to
/// exact powers of two on `C3..=C10` (`256..=32768`) and wraps `C11..=C14` to
/// `0`, while all 156 non-C entries match the Reconstruction/FPC table
/// identically. Entries `0..=15` and semitones `12..=15` stay zero (unfilled).
static SOUND_FREQ_TABLE: [u16; 240] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 64, 67, 71, 76, 80, 85, 90, 95, 101, 107, 114,
    120, 0, 0, 0, 0, 128, 135, 143, 152, 161, 170, 181, 191, 203, 215, 228, 241, 0, 0, 0, 0, 256,
    271, 287, 304, 322, 341, 362, 383, 406, 430, 456, 483, 0, 0, 0, 0, 512, 542, 574, 608, 645,
    683, 724, 767, 812, 861, 912, 966, 0, 0, 0, 0, 1024, 1084, 1149, 1217, 1290, 1366, 1448, 1534,
    1625, 1722, 1824, 1933, 0, 0, 0, 0, 2048, 2169, 2298, 2435, 2580, 2733, 2896, 3068, 3250, 3444,
    3649, 3866, 0, 0, 0, 0, 4096, 4339, 4597, 4870, 5160, 5467, 5792, 6137, 6501, 6888, 7298, 7732,
    0, 0, 0, 0, 8192, 8679, 9195, 9741, 10321, 10935, 11585, 12274, 13003, 13777, 14596, 15464, 0,
    0, 0, 0, 16384, 17358, 18390, 19483, 20642, 21870, 23170, 24548, 26007, 27554, 29192, 30928, 0,
    0, 0, 0, 32768, 34716, 36780, 38967, 41285, 43740, 46340, 49096, 52015, 55108, 58385, 61857, 0,
    0, 0, 0, 0, 3896, 8025, 12399, 17034, 21944, 27145, 32657, 38495, 44681, 51235, 58179, 0, 0, 0,
    0, 0, 7793, 16051, 24799, 34068, 43888, 54291, 65314, 11455, 23827, 36935, 50822, 0, 0, 0, 0,
    0, 15587, 32102, 49599, 2600, 22240, 43047, 65092, 22911, 47655, 8335, 36109, 0, 0, 0, 0, 0,
    31175, 64205, 33663, 5201, 44480, 20559, 64648, 45823, 29775, 16671, 6683, 0, 0, 0, 0,
];

/// Turbo Pascal 5.5's `Random(Range)` for the process-initial `RandSeed`,
/// evaluated at compile time (`RUNTIME-CONFIRMED` against `ZZT.EXE` 3.2
/// `DS:0x8D0A`, DIV-029).
///
/// `RandSeed := RandSeed * 134775813 + 1`, and TP 5.5 returns
/// `(RandSeed >> 16) mod Range`.
const fn tp_random(state: u32, range: u16) -> (u32, u16) {
    let next = state.wrapping_mul(134_775_813).wrapping_add(1);
    let value = ((next >> 16) as u16) % range;
    (next, value)
}

/// Builds the ten reference drum tables (`SRC/SOUNDS.PAS:105-131`).
///
/// The `SOUNDS` unit's initialization section calls `SoundInitDrumTable`
/// (`SRC/SOUNDS.PAS:341-343`), which runs before the main program's `Randomize`
/// (`SRC/ZZT.PAS:146`). Drums 4, 5, 8, and 9 therefore consume the shared LCG
/// from the process-initial `RandSeed = 0`, in reference order: drum 4 (14
/// draws of 5000), drum 5 (8 draws of 1600), drum 8 (`i * 40` for `i = 1..=14`),
/// then drum 9 (14 draws of 440).
const fn build_drum_tables() -> [[u16; 14]; 10] {
    let mut tables = [[0u16; 14]; 10];
    let mut state: u32 = 0;

    // Drum 0: one 3200 Hz entry (`Len` 1; only entry 0 is played).
    tables[0][0] = 3200;
    // Drum 1: `i * 100 + 1000` for `i = 1..=14`.
    let mut i = 1usize;
    while i <= 14 {
        tables[1][i - 1] = (i as u16) * 100 + 1000;
        i += 1;
    }
    // Drum 2: `(i mod 2) * 1600 + 1600 + (i mod 4) * 1600`. The reference fills
    // sixteen entries but `Len` is 14, so entries 15/16 are never played.
    let mut i = 1usize;
    while i <= 14 {
        tables[2][i - 1] = ((i % 2) * 1600 + 1600 + (i % 4) * 1600) as u16;
        i += 1;
    }
    // Drum 3 is uninitialized in the reference: `Len` 14 with zero entries.
    // Drum 4: `Random(5000) + 500` for `i = 1..=14`.
    let mut i = 0usize;
    while i < 14 {
        let (next, value) = tp_random(state, 5000);
        state = next;
        tables[4][i] = value + 500;
        i += 1;
    }
    // Drum 5: alternating 1600 and `Random(1600) + 800`. The reference fills
    // sixteen entries but `Len` is 14; the eighth draw still advances the LCG
    // even though its two entries are never played.
    let mut i = 0usize;
    while i < 8 {
        let (next, value) = tp_random(state, 1600);
        state = next;
        let first = i * 2;
        let second = i * 2 + 1;
        if first < 14 {
            tables[5][first] = 1600;
        }
        if second < 14 {
            tables[5][second] = value + 800;
        }
        i += 1;
    }
    // Drum 6: `((i mod 2) * 880) + 880 + ((i mod 3) * 440)`.
    let mut i = 1usize;
    while i <= 14 {
        tables[6][i - 1] = ((i % 2) * 880 + 880 + (i % 3) * 440) as u16;
        i += 1;
    }
    // Drum 7: `700 - i * 12`.
    let mut i = 1usize;
    while i <= 14 {
        tables[7][i - 1] = (700 - i * 12) as u16;
        i += 1;
    }
    // Drum 8: `(i * 20 + 1200) - Random(i * 40)`.
    let mut i = 1usize;
    while i <= 14 {
        let (next, value) = tp_random(state, (i as u16) * 40);
        state = next;
        tables[8][i - 1] = (i * 20 + 1200 - value as usize) as u16;
        i += 1;
    }
    // Drum 9: `Random(440) + 220`.
    let mut i = 0usize;
    while i < 14 {
        let (next, value) = tp_random(state, 440);
        state = next;
        tables[9][i] = value + 220;
        i += 1;
    }
    tables
}

/// The reference `Len` of each drum (`SRC/SOUNDS.PAS:109-112`): drum 0 is one
/// entry, drums 1-9 are fourteen.
static DRUM_LENGTHS: [usize; 10] = [1, 14, 14, 14, 14, 14, 14, 14, 14, 14];

/// The ten reference drum tables, indexed by `tone - 240`, generated from the
/// process-initial `RandSeed = 0` (see [`build_drum_tables`]).
static DRUM_TABLES: [[u16; 14]; 10] = build_drum_tables();

/// The reference `SoundInitDrumTable` sequence for a drum tone byte
/// (`SRC/SOUNDS.PAS:105-131`).
///
/// Tone `240..=249` selects drums `0..=9`. Drums 4, 5, 8, and 9 are generated
/// from the reference `Random` calls at the unit-init seed (see
/// [`build_drum_tables`]). Drum 3's table is uninitialized in the reference, so
/// it is fourteen zero-frequency entries (silence).
pub fn drum_sequence(tone: u8) -> Option<&'static [u16]> {
    let index = usize::from(tone.checked_sub(240)?);
    let table = DRUM_TABLES.get(index)?;
    Some(&table[..DRUM_LENGTHS[index]])
}

/// The fixed program command ring for the callback sequencer. 4096 64-bit words
/// hold >30 maximum-length (127-step) replace batches in flight, and transient
/// bursts past the ring capacity coalesce through the lock-free mailbox without
/// poisoning the `cpal` stream (ADR 0028).
const COMMAND_CAPACITY: usize = 4096;

/// 64-bit command encoding. The top two bits tag the command; tone/
/// duration steps leave them zero. `TAG_REPLACE` packs the full 32-bit
/// generation in bits `47..16` and the 16-bit priority in bits `15..0`, so
/// generation bits can never collide with tag bits. `TAG_CONTROL` carries an
/// epoch in bits `47..16` and a control code in bits `7..0`.
const TAG_MASK: u64 = 0xC000_0000_0000_0000;
const TAG_REPLACE: u64 = 0x8000_0000_0000_0000;
const TAG_APPEND: u64 = 0x4000_0000_0000_0000;
const TAG_CONTROL: u64 = 0xC000_0000_0000_0000;
const CONTROL_END: u64 = 1;
const CONTROL_CLEAR: u64 = 2;
const PAYLOAD_SHIFT: u32 = 16;
const PAYLOAD_MASK: u64 = 0xFFFF_FFFF;
const PRIORITY_MASK: u64 = 0xFFFF;

const MAILBOX_NONE: u32 = 0;
const MAILBOX_REPLACE: u32 = 1;
const MAILBOX_CLEAR: u32 = 2;

fn encode_replace(generation: u32, priority: i32) -> u64 {
    TAG_REPLACE | (u64::from(generation) << PAYLOAD_SHIFT) | (priority as u16 as u64)
}

fn encode_control(code: u64, epoch: u32) -> u64 {
    TAG_CONTROL | (u64::from(epoch) << PAYLOAD_SHIFT) | (code & 0xFF)
}

fn encode_step(step: SoundStep) -> u64 {
    u64::from(step.tone) | (u64::from(step.duration) << 8)
}

fn encode_step_u16(step: SoundStep) -> u16 {
    u16::from(step.tone) | (u16::from(step.duration) << 8)
}

fn decode_step(value: u64) -> SoundStep {
    SoundStep {
        tone: (value & 0xFF) as u8,
        duration: ((value >> 8) & 0xFF) as u8,
    }
}

fn decode_step_u16(value: u16) -> SoundStep {
    SoundStep {
        tone: (value & 0xFF) as u8,
        duration: ((value >> 8) & 0xFF) as u8,
    }
}

fn decode_priority(value: u64) -> i32 {
    (value & PRIORITY_MASK) as u16 as i16 as i32
}

fn pack_published_status(epoch: u32, playing: bool, started: u32) -> u64 {
    (u64::from(epoch) << 32) | (u64::from(playing) << 31) | u64::from(started & 0x7FFF_FFFF)
}

fn pack_published_gen_pos(generation: u32, started: u32) -> u64 {
    (u64::from(generation) << 32) | u64::from(started)
}

fn pack_pending_state(epoch: u32, playing: bool) -> u64 {
    (u64::from(epoch) << 1) | u64::from(playing)
}

fn epoch_is_newer(candidate: u32, current: u32) -> bool {
    candidate != current && candidate.wrapping_sub(current) < 0x8000_0000
}

/// Real-time state shared with the `cpal` callback.
///
/// The callback performs atomic loads/stores and a compare-exchange; it never
/// allocates, locks, or logs. The direct-step fields serve the editor and the
/// movement blip; the command ring, overflow mailbox, and versioned status
/// atomics serve the game's independent PIT sequencer.
struct AudioState {
    /// Current direct-step frequency as `f32` bits; `0.0` is silence.
    frequency: AtomicU32,
    /// Relative gain multiplier (`f32` bits) applied to direct-path samples.
    direct_gain: AtomicU32,
    /// Samples left in the current direct step.
    remaining: AtomicU64,
    /// Whether the current direct step is a drum sequence.
    drum: AtomicBool,
    /// Drum index `0..=9`.
    drum_id: AtomicU8,
    /// Total samples in the current drum step, used to derive the 1 ms index.
    drum_total: AtomicU64,
    /// Fixed-point square-wave phase shared by the direct and program paths.
    phase: AtomicU64,
    /// Whether output is frozen without consuming the remaining samples.
    paused: AtomicBool,
    /// Set by the stream error callback or a failed playback attempt.
    failed: AtomicBool,
    /// The reference `SoundEnabled` global (`SRC/SOUNDS.PAS:35`).
    enabled: AtomicBool,

    /// Single-producer/single-consumer 64-bit command ring to the callback.
    commands: [AtomicU64; COMMAND_CAPACITY],
    command_write: AtomicU32,
    command_read: AtomicU32,

    /// Callback-published `(epoch: u32, playing: bool, started: u31)` packed
    /// into one `AtomicU64` so an old callback tick can never clobber a newer
    /// main-thread `replace` or `clear_program`.
    published_status: AtomicU64,
    /// Callback-published `(generation: u32, started: u32)` packed into one
    /// `AtomicU64` so `position_for` never observes a torn generation/position
    /// pair.
    published_gen_pos: AtomicU64,
    /// Main-thread-owned `(pending_epoch: u32, pending_playing: bool)` paired
    /// against `published_status`'s epoch.
    pending_state: AtomicU64,

    /// Lock-free seqlock overflow mailbox for transient ring bursts:
    /// even `mailbox_seq` means a consistent snapshot is available; odd means
    /// the main thread is currently updating it.
    mailbox_seq: AtomicU32,
    mailbox_kind: AtomicU32,
    mailbox_epoch: AtomicU32,
    mailbox_generation: AtomicU32,
    mailbox_priority: AtomicI32,
    mailbox_len: AtomicU32,
    mailbox_steps: [AtomicU16; MAX_PROGRAM_STEPS],
}

impl AudioState {
    fn new() -> Self {
        Self {
            frequency: AtomicU32::new(0.0f32.to_bits()),
            direct_gain: AtomicU32::new(1.0f32.to_bits()),
            remaining: AtomicU64::new(0),
            drum: AtomicBool::new(false),
            drum_id: AtomicU8::new(0),
            drum_total: AtomicU64::new(0),
            phase: AtomicU64::new(0),
            paused: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            enabled: AtomicBool::new(true),
            commands: std::array::from_fn(|_| AtomicU64::new(0)),
            command_write: AtomicU32::new(0),
            command_read: AtomicU32::new(0),
            published_status: AtomicU64::new(0),
            published_gen_pos: AtomicU64::new(0),
            pending_state: AtomicU64::new(0),
            mailbox_seq: AtomicU32::new(0),
            mailbox_kind: AtomicU32::new(MAILBOX_NONE),
            mailbox_epoch: AtomicU32::new(0),
            mailbox_generation: AtomicU32::new(0),
            mailbox_priority: AtomicI32::new(-1),
            mailbox_len: AtomicU32::new(0),
            mailbox_steps: std::array::from_fn(|_| AtomicU16::new(0)),
        }
    }

    fn next_epoch(&self) -> u32 {
        let current = (self.pending_state.load(Ordering::Relaxed) >> 1) as u32;
        let next = current.wrapping_add(1);
        if next == 0 { 1 } else { next }
    }

    fn published_epoch(&self) -> u32 {
        (self.published_status.load(Ordering::Acquire) >> 32) as u32
    }

    fn is_playing(&self) -> bool {
        let pending = self.pending_state.load(Ordering::Relaxed);
        let pending_epoch = (pending >> 1) as u32;
        let pending_playing = (pending & 1) != 0;
        let published = self.published_status.load(Ordering::Acquire);
        let pub_epoch = (published >> 32) as u32;
        if pub_epoch == pending_epoch {
            ((published >> 31) & 1) != 0
        } else {
            pending_playing
        }
    }

    fn position_for(&self, generation: u32) -> usize {
        let published = self.published_gen_pos.load(Ordering::Acquire);
        if (published >> 32) as u32 == generation {
            (published & 0xFFFF_FFFF) as usize
        } else {
            0
        }
    }

    fn write_mailbox_replace(
        &self,
        epoch: u32,
        generation: u32,
        priority: i32,
        steps: &[SoundStep],
    ) {
        let seq = self.mailbox_seq.load(Ordering::Relaxed);
        self.mailbox_seq
            .store(seq.wrapping_add(1), Ordering::Release);
        fence(Ordering::Release);
        let count = steps.len().min(MAX_PROGRAM_STEPS);
        self.mailbox_kind.store(MAILBOX_REPLACE, Ordering::Relaxed);
        self.mailbox_epoch.store(epoch, Ordering::Relaxed);
        self.mailbox_generation.store(generation, Ordering::Relaxed);
        self.mailbox_priority.store(priority, Ordering::Relaxed);
        self.mailbox_len.store(count as u32, Ordering::Relaxed);
        for (slot, step) in self.mailbox_steps[..count]
            .iter()
            .zip(steps[..count].iter())
        {
            slot.store(encode_step_u16(*step), Ordering::Relaxed);
        }
        self.mailbox_seq
            .store(seq.wrapping_add(2), Ordering::Release);
    }

    fn write_mailbox_clear(&self, epoch: u32) {
        let seq = self.mailbox_seq.load(Ordering::Relaxed);
        self.mailbox_seq
            .store(seq.wrapping_add(1), Ordering::Release);
        fence(Ordering::Release);
        self.mailbox_kind.store(MAILBOX_CLEAR, Ordering::Relaxed);
        self.mailbox_epoch.store(epoch, Ordering::Relaxed);
        self.mailbox_len.store(0, Ordering::Relaxed);
        self.mailbox_seq
            .store(seq.wrapping_add(2), Ordering::Release);
    }

    fn append_mailbox(&self, epoch: u32, steps: &[SoundStep]) {
        let seq = self.mailbox_seq.load(Ordering::Relaxed);
        self.mailbox_seq
            .store(seq.wrapping_add(1), Ordering::Release);
        fence(Ordering::Release);
        if self.mailbox_kind.load(Ordering::Relaxed) == MAILBOX_REPLACE {
            let existing =
                (self.mailbox_len.load(Ordering::Relaxed) as usize).min(MAX_PROGRAM_STEPS);
            let room = MAX_PROGRAM_STEPS.saturating_sub(existing);
            let count = steps.len().min(room);
            for (slot, step) in self.mailbox_steps[existing..existing + count]
                .iter()
                .zip(steps[..count].iter())
            {
                slot.store(encode_step_u16(*step), Ordering::Relaxed);
            }
            self.mailbox_len
                .store((existing + count) as u32, Ordering::Relaxed);
            self.mailbox_epoch.store(epoch, Ordering::Relaxed);
        }
        self.mailbox_seq
            .store(seq.wrapping_add(2), Ordering::Release);
    }

    /// Main-thread replace submission shared by [`CpalSink`] and unit tests.
    fn submit_replace(
        &self,
        generation: u32,
        priority: i32,
        steps: &[SoundStep],
        last_mailbox_epoch: &mut u32,
    ) {
        if self.failed.load(Ordering::Relaxed) {
            return;
        }
        let epoch = self.next_epoch();
        let needed = 2 + steps.len() as u32;
        if self.command_space() >= needed {
            let mut commands = Vec::with_capacity(2 + steps.len());
            commands.push(encode_replace(generation, priority));
            commands.extend(steps.iter().map(|step| encode_step(*step)));
            commands.push(encode_control(CONTROL_END, epoch));
            if self.push_commands(&commands) {
                *last_mailbox_epoch = 0;
                self.pending_state
                    .store(pack_pending_state(epoch, true), Ordering::Release);
                return;
            }
        }
        // Transient ring saturation (e.g. a Speed-0 burst): coalesce into the
        // wait-free mailbox without poisoning the healthy `cpal` stream.
        self.write_mailbox_replace(epoch, generation, priority, steps);
        *last_mailbox_epoch = epoch;
        self.pending_state
            .store(pack_pending_state(epoch, true), Ordering::Release);
    }

    /// Main-thread append submission shared by [`CpalSink`] and unit tests.
    fn submit_append(&self, steps: &[SoundStep], last_mailbox_epoch: &mut u32) {
        if self.failed.load(Ordering::Relaxed) {
            return;
        }
        // If the active replace is still waiting in the mailbox, append there
        // so the callback cannot observe the append before the replace.
        if *last_mailbox_epoch != 0 && epoch_is_newer(*last_mailbox_epoch, self.published_epoch()) {
            let epoch = self.next_epoch();
            self.append_mailbox(epoch, steps);
            *last_mailbox_epoch = epoch;
            self.pending_state
                .store(pack_pending_state(epoch, true), Ordering::Release);
            return;
        }
        *last_mailbox_epoch = 0;
        let needed = 2 + steps.len() as u32;
        if self.command_space() < needed {
            // Transient burst overflow: drop the append without poisoning the
            // stream or advancing `pending_state` past the callback's epoch.
            return;
        }
        let epoch = self.next_epoch();
        let mut commands = Vec::with_capacity(2 + steps.len());
        commands.push(TAG_APPEND);
        commands.extend(steps.iter().map(|step| encode_step(*step)));
        commands.push(encode_control(CONTROL_END, epoch));
        if self.push_commands(&commands) {
            self.pending_state
                .store(pack_pending_state(epoch, true), Ordering::Release);
        }
    }

    /// Main-thread clear submission shared by [`CpalSink`] and unit tests.
    fn submit_clear(&self, last_mailbox_epoch: &mut u32) {
        if self.failed.load(Ordering::Relaxed) {
            return;
        }
        let epoch = self.next_epoch();
        if self.push_command(encode_control(CONTROL_CLEAR, epoch)) {
            *last_mailbox_epoch = 0;
        } else {
            self.write_mailbox_clear(epoch);
            *last_mailbox_epoch = epoch;
        }
        self.pending_state
            .store(pack_pending_state(epoch, false), Ordering::Release);
    }

    /// Free ring slots. Only the main thread pushes commands.
    fn command_space(&self) -> u32 {
        COMMAND_CAPACITY as u32
            - self
                .command_write
                .load(Ordering::Relaxed)
                .wrapping_sub(self.command_read.load(Ordering::Acquire))
    }

    fn push_command(&self, value: u64) -> bool {
        self.push_commands(&[value])
    }

    /// Publishes a whole replace/append batch at once. Publishing `command_write`
    /// only after every entry is written keeps the callback from observing a
    /// replace before its steps (which would briefly report `SoundIsPlaying`
    /// false).
    fn push_commands(&self, values: &[u64]) -> bool {
        let write = self.command_write.load(Ordering::Relaxed);
        let read = self.command_read.load(Ordering::Acquire);
        let used = write.wrapping_sub(read);
        if (COMMAND_CAPACITY as u32).saturating_sub(used) < values.len() as u32 {
            return false;
        }
        for (offset, value) in values.iter().enumerate() {
            self.commands[((write as usize) + offset) & (COMMAND_CAPACITY - 1)]
                .store(*value, Ordering::Relaxed);
        }
        self.command_write
            .store(write.wrapping_add(values.len() as u32), Ordering::Release);
        true
    }

    fn pop_command(&self) -> Option<u64> {
        let read = self.command_read.load(Ordering::Relaxed);
        let write = self.command_write.load(Ordering::Acquire);
        if read == write {
            return None;
        }
        let value = self.commands[(read as usize) & (COMMAND_CAPACITY - 1)].load(Ordering::Relaxed);
        self.command_read
            .store(read.wrapping_add(1), Ordering::Release);
        Some(value)
    }

    /// Sets one direct step, as `Sound`/`NoSound` and `SoundPlayDrum` do for the
    /// editor pattern and the movement blip.
    #[cfg(not(target_arch = "wasm32"))]
    fn set_step(&self, step: SoundStep, tick_ms: u32, sample_rate: u32) {
        let samples = samples_for(effective_duration(step.duration), tick_ms, sample_rate);
        self.phase.store(0, Ordering::Relaxed);

        if drum_sequence(step.tone).is_some() {
            self.drum.store(true, Ordering::Relaxed);
            self.drum_id.store(step.tone - 240, Ordering::Relaxed);
            self.drum_total.store(samples, Ordering::Relaxed);
            self.frequency.store(0.0f32.to_bits(), Ordering::Relaxed);
        } else {
            self.drum.store(false, Ordering::Relaxed);
            self.drum_total.store(0, Ordering::Relaxed);
            let frequency = note_frequency(step.tone).unwrap_or(0.0);
            self.frequency.store(frequency.to_bits(), Ordering::Relaxed);
        }

        self.direct_gain.store(1.0f32.to_bits(), Ordering::Relaxed);
        // Publish the remaining samples last with Release so the callback
        // observes the new frequency/drum state before it consumes the step.
        self.remaining.store(samples, Ordering::Release);
    }

    /// Plays a raw frequency for `samples` samples at full amplitude.
    #[cfg(test)]
    fn set_direct_frequency(&self, frequency: f32, samples: u64) {
        self.phase.store(0, Ordering::Relaxed);
        self.drum.store(false, Ordering::Relaxed);
        self.drum_total.store(0, Ordering::Relaxed);
        self.frequency.store(frequency.to_bits(), Ordering::Relaxed);
        self.direct_gain.store(1.0f32.to_bits(), Ordering::Relaxed);
        self.remaining.store(samples, Ordering::Release);
    }

    /// Triggers the subtle 110 Hz `Sound(110)`/`NoSound` movement blip
    /// (`SRC/ELEMENTS.PAS:1394-1403`).
    fn set_movement_blip(&self, sample_rate: u32) {
        let samples = samples_for_us(MOVEMENT_BLIP_US, sample_rate);
        self.phase.store(0, Ordering::Relaxed);
        self.drum.store(false, Ordering::Relaxed);
        self.drum_total.store(0, Ordering::Relaxed);
        self.frequency.store(110.0f32.to_bits(), Ordering::Relaxed);
        self.direct_gain
            .store(MOVEMENT_BLIP_GAIN.to_bits(), Ordering::Relaxed);
        self.remaining.store(samples, Ordering::Release);
    }

    fn clear_direct(&self) {
        self.remaining.store(0, Ordering::Release);
        self.frequency.store(0.0f32.to_bits(), Ordering::Relaxed);
        self.direct_gain.store(1.0f32.to_bits(), Ordering::Relaxed);
        self.drum.store(false, Ordering::Relaxed);
        self.drum_id.store(0, Ordering::Relaxed);
        self.drum_total.store(0, Ordering::Relaxed);
        self.phase.store(0, Ordering::Relaxed);
    }

    /// Produces one direct-path sample and consumes one remaining sample.
    fn next_sample(&self, sample_rate: u32) -> f32 {
        if self.failed.load(Ordering::Relaxed) || self.paused.load(Ordering::Relaxed) {
            return 0.0;
        }

        let mut remaining = self.remaining.load(Ordering::Acquire);
        loop {
            if remaining == 0 {
                return 0.0;
            }
            match self.remaining.compare_exchange_weak(
                remaining,
                remaining - 1,
                Ordering::Acquire,
                Ordering::Acquire,
            ) {
                Ok(_) => break,
                Err(actual) => remaining = actual,
            }
        }

        if self.drum.load(Ordering::Relaxed) {
            let total = self.drum_total.load(Ordering::Relaxed);
            let elapsed = total.saturating_sub(remaining);
            let sequence = drum_sequence(240 + self.drum_id.load(Ordering::Relaxed)).unwrap_or(&[]);
            // `SoundPlayDrum` steps one entry per millisecond
            // (`SRC/SOUNDS.PAS:133-142`).
            let index = if sample_rate == 0 {
                usize::MAX
            } else {
                usize::try_from(elapsed.saturating_mul(1000) / u64::from(sample_rate))
                    .unwrap_or(usize::MAX)
            };
            return sequence.get(index).copied().map_or(0.0, |frequency| {
                self.square_wave(f32::from(frequency), sample_rate)
            });
        }

        let frequency = f32::from_bits(self.frequency.load(Ordering::Relaxed));
        let gain = f32::from_bits(self.direct_gain.load(Ordering::Relaxed));
        self.square_wave(frequency, sample_rate) * gain
    }

    /// Advances the fixed-point phase and returns the square-wave sample.
    fn square_wave(&self, frequency: f32, sample_rate: u32) -> f32 {
        if !frequency.is_finite() || frequency <= 0.0 || sample_rate == 0 {
            return 0.0;
        }
        // Clamp above Nyquist to keep the square-wave phase meaningful.
        let frequency = frequency.min(sample_rate as f32 / 2.0);
        let increment = (f64::from(frequency) / f64::from(sample_rate) * PHASE_SCALE) as u64;
        let phase = self.phase.fetch_add(increment, Ordering::Relaxed);
        if (phase >> 31) & 1 == 0 {
            AMPLITUDE
        } else {
            -AMPLITUDE
        }
    }
}

/// Converts a duration in engine ticks to output samples.
#[cfg(not(target_arch = "wasm32"))]
fn samples_for(duration: u32, tick_ms: u32, sample_rate: u32) -> u64 {
    u64::from(duration)
        .saturating_mul(u64::from(tick_ms))
        .saturating_mul(u64::from(sample_rate))
        / 1000
}

/// Converts a duration in milliseconds to output samples.
#[cfg(test)]
fn samples_for_ms(ms: u64, sample_rate: u32) -> u64 {
    u64::from(sample_rate).saturating_mul(ms) / 1000
}

/// Converts a duration in microseconds to output samples (rounded, minimum 1
/// sample when both `us` and `sample_rate` are non-zero).
fn samples_for_us(us: u64, sample_rate: u32) -> u64 {
    if us == 0 || sample_rate == 0 {
        return 0;
    }
    ((u64::from(sample_rate).saturating_mul(us) + 500_000) / 1_000_000).max(1)
}

fn write_frame(data: &mut [f32], frame: usize, channels: usize, sample: f32) {
    let start = frame * channels;
    let end = (start + channels).min(data.len());
    data[start..end].fill(sample);
}

/// Computes the sample-rate-normalized one-pole RC low-pass coefficient
/// `1 - exp(-2 * pi * fc / fs)` (ADR 0070).
fn lowpass_alpha(sample_rate: u32) -> f32 {
    if sample_rate == 0 {
        return 1.0;
    }
    1.0 - (-2.0 * std::f32::consts::PI * LOWPASS_CUTOFF_HZ / sample_rate as f32).exp()
}

/// The callback-owned reference `SoundTimerHandler`.
///
/// One PIT tick is `PIT_DIVISOR / PIT_INPUT_HZ` seconds. The callback tracks the
/// fractional tick in `unit_accumulator` (scaled by `PIT_INPUT_HZ`) so the
/// sequencer advances on sample-accurate boundaries regardless of the device's
/// buffer size.
struct CallbackSequencer {
    sequencer: Sequencer,
    unit_accumulator: u64,
    step_samples: u64,
    local_epoch: u32,
    last_mailbox_seq: u32,
    lowpass_state: f32,
}

impl CallbackSequencer {
    fn new() -> Self {
        Self {
            sequencer: Sequencer::default(),
            unit_accumulator: 0,
            step_samples: 0,
            local_epoch: 0,
            last_mailbox_seq: 0,
            lowpass_state: 0.0,
        }
    }

    fn filter_sample(&mut self, raw: f32, alpha: f32) -> f32 {
        self.lowpass_state += alpha * (raw - self.lowpass_state);
        if raw == 0.0 && self.lowpass_state.abs() < LOWPASS_DENORMAL_FLOOR {
            self.lowpass_state = 0.0;
        }
        self.lowpass_state
    }

    fn apply_commands(&mut self, state: &AudioState) {
        while let Some(value) = state.pop_command() {
            match value & TAG_MASK {
                TAG_REPLACE => {
                    let generation = ((value >> PAYLOAD_SHIFT) & PAYLOAD_MASK) as u32;
                    let priority = decode_priority(value);
                    self.sequencer.replace(generation, priority, &[]);
                }
                TAG_APPEND => {
                    // `SoundQueue` trims the played prefix before appending
                    // (`SRC/SOUNDS.PAS:71-75`); trim even for an empty append
                    // so the buffer mirrors the reference.
                    self.sequencer.compact();
                }
                TAG_CONTROL => {
                    let epoch = ((value >> PAYLOAD_SHIFT) & PAYLOAD_MASK) as u32;
                    match value & 0xFF {
                        CONTROL_CLEAR => {
                            self.sequencer.clear();
                            if epoch != 0 {
                                self.local_epoch = epoch;
                            }
                        }
                        CONTROL_END if epoch != 0 => {
                            self.local_epoch = epoch;
                        }
                        _ => {}
                    }
                }
                _ => self.sequencer.append(&[decode_step(value)]),
            }
        }
        self.apply_mailbox(state);
        self.publish(state);
    }

    fn apply_mailbox(&mut self, state: &AudioState) {
        let seq1 = state.mailbox_seq.load(Ordering::Acquire);
        if seq1 == self.last_mailbox_seq || (seq1 & 1) != 0 {
            return;
        }
        let kind = state.mailbox_kind.load(Ordering::Relaxed);
        let epoch = state.mailbox_epoch.load(Ordering::Relaxed);
        let generation = state.mailbox_generation.load(Ordering::Relaxed);
        let priority = state.mailbox_priority.load(Ordering::Relaxed);
        let len = (state.mailbox_len.load(Ordering::Relaxed) as usize).min(MAX_PROGRAM_STEPS);
        let mut steps = [SoundStep::default(); MAX_PROGRAM_STEPS];
        for (dst, src) in steps[..len]
            .iter_mut()
            .zip(state.mailbox_steps[..len].iter())
        {
            *dst = decode_step_u16(src.load(Ordering::Relaxed));
        }
        fence(Ordering::Acquire);
        let seq2 = state.mailbox_seq.load(Ordering::Acquire);
        if seq1 != seq2 {
            // Main thread concurrently updated the mailbox; pick it up next callback.
            return;
        }
        self.last_mailbox_seq = seq1;
        if epoch_is_newer(epoch, self.local_epoch) {
            match kind {
                MAILBOX_REPLACE => self.sequencer.replace(generation, priority, &steps[..len]),
                MAILBOX_CLEAR => self.sequencer.clear(),
                _ => {}
            }
            self.local_epoch = epoch;
        }
    }

    fn publish(&self, state: &AudioState) {
        let started = self.sequencer.started() as u32;
        state.published_gen_pos.store(
            pack_published_gen_pos(self.sequencer.generation(), started),
            Ordering::Release,
        );
        state.published_status.store(
            pack_published_status(self.local_epoch, self.sequencer.is_playing(), started),
            Ordering::Release,
        );
    }

    fn advance_unit(&mut self, state: &AudioState) {
        if self.sequencer.tick().is_some() {
            self.step_samples = 0;
            state.phase.store(0, Ordering::Relaxed);
        }
        self.publish(state);
    }

    fn render_current(
        &mut self,
        data: &mut [f32],
        channels: usize,
        sample_rate: u32,
        alpha: f32,
        state: &AudioState,
    ) {
        let frames = data.len() / channels;
        let Some(step) = self.sequencer.current() else {
            for frame in 0..frames {
                let sample = self.filter_sample(0.0, alpha);
                write_frame(data, frame, channels, sample);
            }
            return;
        };

        if step.is_drum() {
            let sequence = drum_sequence(step.tone).unwrap_or(&[]);
            for frame in 0..frames {
                let elapsed_ms =
                    self.step_samples.saturating_mul(1000) / u64::from(sample_rate.max(1));
                let frequency = sequence.get(elapsed_ms as usize).copied().unwrap_or(0);
                let raw = state.square_wave(f32::from(frequency), sample_rate);
                let sample = self.filter_sample(raw, alpha);
                write_frame(data, frame, channels, sample);
                self.step_samples += 1;
            }
        } else {
            let frequency = note_frequency(step.tone).unwrap_or(0.0);
            for frame in 0..frames {
                let raw = state.square_wave(frequency, sample_rate);
                let sample = self.filter_sample(raw, alpha);
                write_frame(data, frame, channels, sample);
                self.step_samples += 1;
            }
        }
    }

    fn render(&mut self, data: &mut [f32], channels: usize, sample_rate: u32, state: &AudioState) {
        if channels == 0 || sample_rate == 0 {
            self.lowpass_state = 0.0;
            data.fill(0.0);
            return;
        }
        let frames = data.len() / channels;
        if state.failed.load(Ordering::Relaxed) || state.paused.load(Ordering::Relaxed) {
            self.lowpass_state = 0.0;
            data.fill(0.0);
            return;
        }

        self.apply_commands(state);
        if !state.enabled.load(Ordering::Relaxed) {
            // The reference ISR sets `SoundIsPlaying := false` and `NoSound`
            // every tick while sound is disabled (`SRC/SOUNDS.PAS:192-195`).
            self.sequencer.clear();
            self.unit_accumulator = 0;
            self.lowpass_state = 0.0;
            self.publish(state);
            data.fill(0.0);
            return;
        }

        let alpha = lowpass_alpha(sample_rate);
        let mut frame = 0;
        let threshold = u64::from(sample_rate) * PIT_DIVISOR;

        // Direct step / movement blip. Keep advancing the PIT accumulator so
        // the independent 18.2 Hz clock does not stall during direct steps.
        while frame < frames && state.remaining.load(Ordering::Acquire) > 0 {
            let raw = state.next_sample(sample_rate);
            let sample = self.filter_sample(raw, alpha);
            write_frame(data, frame, channels, sample);
            self.unit_accumulator += PIT_INPUT_HZ;
            while self.unit_accumulator >= threshold {
                self.unit_accumulator -= threshold;
                self.advance_unit(state);
            }
            frame += 1;
        }

        // Program: advance one duration unit per PIT tick. The accumulator is
        // scaled by the PIT input clock so the fractional tick is exact.
        while frame < frames {
            if self.unit_accumulator >= threshold {
                self.unit_accumulator -= threshold;
                self.advance_unit(state);
                continue;
            }

            let needed = threshold - self.unit_accumulator;
            let frames_to_boundary = needed.div_ceil(PIT_INPUT_HZ) as usize;
            let count = (frames - frame).min(frames_to_boundary.max(1));
            let slice = &mut data[frame * channels..(frame + count) * channels];
            self.render_current(slice, channels, sample_rate, alpha, state);
            self.unit_accumulator += (count as u64) * PIT_INPUT_HZ;
            frame += count;
        }
    }
}

/// The output sink used by the game's independent PIT sequencer, the editor's
/// direct pattern, and the movement blip.
pub trait AudioSink: SoundQueueOutput {
    /// Starts a direct step for `duration * tick_ms` milliseconds.
    fn play(&mut self, step: SoundStep, tick_ms: u32) -> Result<(), AudioError>;
    /// Plays the reference `Sound(110)` movement blip (`SRC/ELEMENTS.PAS:1394`).
    fn play_blip(&mut self) -> Result<(), AudioError> {
        Ok(())
    }
    /// Mirrors the reference `SoundEnabled` global (`SRC/SOUNDS.PAS:35`). While
    /// disabled, the callback silences output and clears its sequencer.
    fn set_enabled(&mut self, _enabled: bool) {}
    /// Freezes or resumes output while preserving the current step.
    fn set_paused(&mut self, paused: bool);
    /// Silences the direct step and drops it.
    fn clear(&mut self);
    /// Whether the sink failed permanently for this session.
    fn is_failed(&self) -> bool;
}

/// A silent sink used by tests and when no audio device is needed.
#[derive(Debug, Default)]
pub struct NullSink {
    sequencer: Sequencer,
}

impl SoundQueueOutput for NullSink {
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

impl AudioSink for NullSink {
    fn play(&mut self, _step: SoundStep, _tick_ms: u32) -> Result<(), AudioError> {
        Ok(())
    }

    fn play_blip(&mut self) -> Result<(), AudioError> {
        Ok(())
    }

    fn set_paused(&mut self, _paused: bool) {}

    fn clear(&mut self) {}

    fn is_failed(&self) -> bool {
        false
    }
}

/// Pull-based PC-speaker synthesizer reusing [`AudioState`] and
/// [`CallbackSequencer`] without requiring a `cpal` audio stream (ADR 0071).
///
/// Used by the browser/WASM frontend (and native unit tests) to render
/// sample-accurate 18.2065 Hz PIT music/SFX, verbatim `ZZT.EXE` 3.2 note and
/// drum tables, the 110 Hz movement blip, and the 4.5 kHz one-pole RC speaker
/// low-pass filter into caller-owned PCM buffers.
pub struct PcSpeakerSynth {
    state: AudioState,
    sequencer: CallbackSequencer,
    last_mailbox_epoch: u32,
}

impl Default for PcSpeakerSynth {
    fn default() -> Self {
        Self::new()
    }
}

impl PcSpeakerSynth {
    pub fn new() -> Self {
        Self {
            state: AudioState::new(),
            sequencer: CallbackSequencer::new(),
            last_mailbox_epoch: 0,
        }
    }

    /// Triggers the softened 110 Hz `Sound(110)`/`NoSound` movement blip
    /// (`SRC/ELEMENTS.PAS:1394-1403`).
    pub fn play_blip(&mut self, sample_rate: u32) {
        self.state.set_movement_blip(sample_rate);
    }

    /// Mirrors the reference `SoundEnabled` global (`SRC/SOUNDS.PAS:35`).
    pub fn set_enabled(&mut self, enabled: bool) {
        self.state.enabled.store(enabled, Ordering::Release);
        if !enabled {
            self.state.clear_direct();
        }
    }

    /// Freezes or resumes synthesis without losing the current step.
    pub fn set_paused(&mut self, paused: bool) {
        self.state.paused.store(paused, Ordering::Relaxed);
    }

    /// Silences any active direct step.
    pub fn clear_direct(&mut self) {
        self.state.clear_direct();
    }

    /// Renders mono `f32` PCM samples at `sample_rate` Hz into `out`.
    pub fn render_mono(&mut self, out: &mut [f32], sample_rate: u32) {
        self.sequencer.render(out, 1, sample_rate, &self.state);
    }
}

impl SoundQueueOutput for PcSpeakerSynth {
    fn replace(&mut self, generation: u32, priority: i32, steps: &[SoundStep]) {
        self.state
            .submit_replace(generation, priority, steps, &mut self.last_mailbox_epoch);
    }

    fn append(&mut self, steps: &[SoundStep]) {
        self.state
            .submit_append(steps, &mut self.last_mailbox_epoch);
    }

    fn clear_program(&mut self) {
        self.state.submit_clear(&mut self.last_mailbox_epoch);
    }

    fn is_playing(&self) -> bool {
        self.state.is_playing()
    }

    fn position_for(&self, generation: u32) -> usize {
        self.state.position_for(generation)
    }
}

/// Installs a quiet process-wide ALSA error handler once before the first
/// device probe (ADR 0028 2026-12-02 amendment, DIV-037).
///
/// The DOS PC speaker is always present, so a missing or failed device is a
/// port platform limit (DIV-033). On ALSA targets the library's default error
/// handler prints configuration and device failures to stderr
/// (`ALSA lib pcm.c:...`), including from `cpal`'s background ALSA worker
/// thread, which corrupts the alternate screen on headless/SSH sessions even
/// though the port never prints the failure itself (DIV-037). Installing the
/// process-wide `snd_lib_error_set_handler` once silences both the probing
/// thread and `cpal`'s background worker.
///
/// Returns whether an ALSA handler was installed. WASAPI and CoreAudio do not
/// write backend diagnostics to stderr, so those targets return `false` and the
/// call is a no-op.
#[cfg(not(target_arch = "wasm32"))]
fn silence_backend_diagnostics() -> bool {
    #[cfg(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "dragonfly",
        target_os = "netbsd"
    ))]
    {
        static INSTALL: std::sync::Once = std::sync::Once::new();
        INSTALL.call_once(|| {
            // SAFETY: `snd_lib_error_set_handler` installs a process-wide
            // callback for ALSA diagnostics. `quiet_alsa_error` ignores all
            // arguments and never unwinds across the FFI boundary.
            unsafe {
                alsa_sys::snd_lib_error_set_handler(quiet_alsa_error_handler());
            }
        });
        true
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "dragonfly",
        target_os = "netbsd"
    )))]
    {
        false
    }
}

/// Returns `quiet_alsa_error` typed as `snd_lib_error_handler_t`.
///
/// Transmuting from a non-variadic `extern "C"` fn pointer keeps compatibility
/// with Rust toolchains prior to C-variadic stabilization (MSRV 1.88 and
/// Freedesktop SDK 25.08's rustc 1.98) while remaining ABI-compatible because
/// `quiet_alsa_error` never inspects the variadic arguments.
#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "dragonfly",
    target_os = "netbsd"
))]
fn quiet_alsa_error_handler() -> alsa_sys::snd_lib_error_handler_t {
    // SAFETY: `quiet_alsa_error` is a valid non-null `extern "C"` function
    // pointer that ignores all arguments and never unwinds.
    unsafe {
        std::mem::transmute::<*const (), alsa_sys::snd_lib_error_handler_t>(
            quiet_alsa_error as *const (),
        )
    }
}

/// The process-wide ALSA error handler: it discards the message instead of
/// letting ALSA's default handler write it to stderr from either the main
/// thread or `cpal`'s background ALSA worker (DIV-037).
///
/// The signature matches `snd_lib_error_handler_t` (`alsa-sys`).
#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "dragonfly",
    target_os = "netbsd"
))]
unsafe extern "C" fn quiet_alsa_error(
    _file: *const std::os::raw::c_char,
    _line: std::os::raw::c_int,
    _function: *const std::os::raw::c_char,
    _err: std::os::raw::c_int,
    _fmt: *const std::os::raw::c_char,
) {
}

/// Rejects degenerate stream parameters before building the callback.
#[cfg(not(target_arch = "wasm32"))]
fn validate_stream_config(channels: usize, sample_rate: u32) -> Result<(), AudioError> {
    if channels == 0 || sample_rate == 0 {
        return Err(AudioError::UnsupportedFormat);
    }
    Ok(())
}

/// The `cpal` output stream and its shared real-time state.
#[cfg(not(target_arch = "wasm32"))]
struct CpalSink {
    state: Arc<AudioState>,
    sample_rate: u32,
    last_mailbox_epoch: u32,
    _stream: cpal::Stream,
}

#[cfg(not(target_arch = "wasm32"))]
impl CpalSink {
    fn new() -> Result<Self, AudioError> {
        // Keep a headless/SSH session quiet: ALSA prints device-probe failures
        // to stderr through its default handler (DIV-037).
        silence_backend_diagnostics();
        let host = cpal::default_host();
        let device = host.default_output_device().ok_or(AudioError::NoDevice)?;
        let default_config = device
            .default_output_config()
            .map_err(|error| AudioError::Device(error.to_string()))?;

        let config = if default_config.sample_format() == cpal::SampleFormat::F32 {
            default_config.config()
        } else {
            let default_rate = default_config.sample_rate();
            let default_channels = default_config.channels();
            let mut preferred = None;
            let mut fallback = None;
            if let Ok(configs) = device.supported_output_configs() {
                for supported in configs {
                    if supported.sample_format() != cpal::SampleFormat::F32 {
                        continue;
                    }
                    if fallback.is_none() {
                        fallback = Some(supported.with_max_sample_rate().config());
                    }
                    if supported.channels() == default_channels
                        && supported.min_sample_rate().0 <= default_rate.0
                        && default_rate.0 <= supported.max_sample_rate().0
                    {
                        preferred = Some(supported.with_sample_rate(default_rate).config());
                        break;
                    }
                }
            }
            preferred
                .or(fallback)
                .ok_or(AudioError::UnsupportedFormat)?
        };

        let sample_rate = config.sample_rate.0;
        let channels = usize::from(config.channels);
        validate_stream_config(channels, sample_rate)?;
        let state = Arc::new(AudioState::new());

        let callback_state = Arc::clone(&state);
        let error_state = Arc::clone(&state);
        let mut sequencer = CallbackSequencer::new();
        let stream = device
            .build_output_stream(
                &config,
                move |data: &mut [f32], _info: &cpal::OutputCallbackInfo| {
                    sequencer.render(data, channels, sample_rate, &callback_state);
                },
                move |_error| {
                    error_state.failed.store(true, Ordering::Relaxed);
                },
                None,
            )
            .map_err(|error| AudioError::BuildStream(error.to_string()))?;

        stream
            .play()
            .map_err(|error| AudioError::StartStream(error.to_string()))?;

        Ok(Self {
            state,
            sample_rate,
            last_mailbox_epoch: 0,
            _stream: stream,
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl SoundQueueOutput for CpalSink {
    fn replace(&mut self, generation: u32, priority: i32, steps: &[SoundStep]) {
        self.state
            .submit_replace(generation, priority, steps, &mut self.last_mailbox_epoch);
    }

    fn append(&mut self, steps: &[SoundStep]) {
        self.state
            .submit_append(steps, &mut self.last_mailbox_epoch);
    }

    fn clear_program(&mut self) {
        self.state.submit_clear(&mut self.last_mailbox_epoch);
    }

    fn is_playing(&self) -> bool {
        self.state.is_playing()
    }

    fn position_for(&self, generation: u32) -> usize {
        self.state.position_for(generation)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl AudioSink for CpalSink {
    fn play(&mut self, step: SoundStep, tick_ms: u32) -> Result<(), AudioError> {
        if self.state.failed.load(Ordering::Relaxed) {
            return Err(AudioError::Playback("audio stream failed".to_string()));
        }
        self.state.set_step(step, tick_ms, self.sample_rate);
        Ok(())
    }

    fn play_blip(&mut self) -> Result<(), AudioError> {
        if self.state.failed.load(Ordering::Relaxed) {
            return Err(AudioError::Playback("audio stream failed".to_string()));
        }
        // `Sound(110)` programs the speaker at 110 Hz and `NoSound` turns it off
        // almost immediately (`SRC/ELEMENTS.PAS:1394-1403`). A softened 200 µs
        // pulse reproduces the subtle 286/386 PC-speaker footstep click.
        self.state.set_movement_blip(self.sample_rate);
        Ok(())
    }

    fn set_enabled(&mut self, enabled: bool) {
        self.state.enabled.store(enabled, Ordering::Release);
    }

    fn set_paused(&mut self, paused: bool) {
        self.state.paused.store(paused, Ordering::Relaxed);
    }

    fn clear(&mut self) {
        self.state.clear_direct();
    }

    fn is_failed(&self) -> bool {
        self.state.failed.load(Ordering::Relaxed)
    }
}

/// Owns the output sink and exposes the reference frequency helpers and queue
/// output.
///
/// `new` opens the default `cpal` device. `null` and `with_sink` keep unit and
/// integration tests hardware-free.
pub struct PitchPlayer {
    sink: Box<dyn AudioSink>,
    /// Set when `play_step` returns an error, independent of the sink's own
    /// stream-error flag.
    failed: bool,
}

impl PitchPlayer {
    /// Opens the default output device with an `F32` stream.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new() -> Result<Self, AudioError> {
        Ok(Self {
            sink: Box::new(CpalSink::new()?),
            failed: false,
        })
    }

    /// On `wasm32`, no `cpal` host stream is opened; use [`PcSpeakerSynth`]
    /// with WebAudio instead.
    #[cfg(target_arch = "wasm32")]
    pub fn new() -> Result<Self, AudioError> {
        Err(AudioError::NoDevice)
    }

    /// Creates a player over a caller-supplied sink (tests).
    pub fn with_sink(sink: Box<dyn AudioSink>) -> Self {
        Self {
            sink,
            failed: false,
        }
    }

    /// Creates a silent player for tests.
    pub fn null() -> Self {
        Self::with_sink(Box::new(NullSink::default()))
    }

    /// Starts a direct step for `duration * tick_ms` milliseconds. A duration of
    /// zero still sounds for one direct tick, matching the reference
    /// `SoundDurationCounter` path (`SRC/SOUNDS.PAS:195-214`).
    pub fn play_step(&mut self, step: SoundStep, tick_ms: u32) -> Result<(), AudioError> {
        match self.sink.play(step, tick_ms) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.failed = true;
                Err(error)
            }
        }
    }

    /// Plays the direct 110 Hz movement blip (`SRC/ELEMENTS.PAS:1394`).
    pub fn play_blip(&mut self) -> Result<(), AudioError> {
        match self.sink.play_blip() {
            Ok(()) => Ok(()),
            Err(error) => {
                self.failed = true;
                Err(error)
            }
        }
    }

    /// Mirrors the reference `SoundEnabled` global.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.sink.set_enabled(enabled);
    }

    /// Freezes or resumes output.
    pub fn set_paused(&mut self, paused: bool) {
        self.sink.set_paused(paused);
    }

    /// Silences the current direct step and drops it.
    pub fn clear(&mut self) {
        self.sink.clear();
    }

    /// Whether the sink failed permanently for this session.
    pub fn is_failed(&self) -> bool {
        self.failed || self.sink.is_failed()
    }
}

impl SoundQueueOutput for PitchPlayer {
    fn replace(&mut self, generation: u32, priority: i32, steps: &[SoundStep]) {
        self.sink.replace(generation, priority, steps);
    }

    fn append(&mut self, steps: &[SoundStep]) {
        self.sink.append(steps);
    }

    fn clear_program(&mut self) {
        self.sink.clear_program();
    }

    fn is_playing(&self) -> bool {
        self.sink.is_playing()
    }

    fn position_for(&self, generation: u32) -> usize {
        self.sink.position_for(generation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(tone: u8, duration: u8) -> SoundStep {
        SoundStep { tone, duration }
    }

    // Reference: SRC/SOUNDS.PAS:88-103 fills `SoundFreqTable[octave * 16 + note]`
    // iteratively with `Exp`/`Ln`; values runtime-confirmed against `ZZT.EXE`
    // 3.2 `DS:0x89F6` (TP 5.5 `Real48`).
    #[test]
    fn note_frequencies_follow_the_reference_table() {
        assert_eq!(note_frequency(16), Some(64.0)); // C1
        assert_eq!(note_frequency(48), Some(256.0)); // C3
        assert_eq!(note_frequency(49), Some(271.0)); // C#3
        assert_eq!(note_frequency(50), Some(287.0)); // D3
        assert_eq!(note_frequency(51), Some(304.0)); // D#3
        assert_eq!(note_frequency(64), Some(512.0)); // C4
        assert_eq!(note_frequency(96), Some(2048.0)); // C6
    }

    // Reference: the full `SoundInitFreqTable` octave rows for tones 16..=239
    // (`SRC/SOUNDS.PAS:88-103`), runtime-dumped from genuine `ZZT.EXE` 3.2
    // `DS:0x89F6` (Turbo Pascal 5.5 6-byte `Real48`, DIV-103).
    #[test]
    fn note_frequencies_match_the_reference_table_values() {
        const REFERENCE_ROWS: [[u16; 12]; 14] = [
            [64, 67, 71, 76, 80, 85, 90, 95, 101, 107, 114, 120],
            [128, 135, 143, 152, 161, 170, 181, 191, 203, 215, 228, 241],
            [256, 271, 287, 304, 322, 341, 362, 383, 406, 430, 456, 483],
            [512, 542, 574, 608, 645, 683, 724, 767, 812, 861, 912, 966],
            [
                1024, 1084, 1149, 1217, 1290, 1366, 1448, 1534, 1625, 1722, 1824, 1933,
            ],
            [
                2048, 2169, 2298, 2435, 2580, 2733, 2896, 3068, 3250, 3444, 3649, 3866,
            ],
            [
                4096, 4339, 4597, 4870, 5160, 5467, 5792, 6137, 6501, 6888, 7298, 7732,
            ],
            [
                8192, 8679, 9195, 9741, 10321, 10935, 11585, 12274, 13003, 13777, 14596, 15464,
            ],
            [
                16384, 17358, 18390, 19483, 20642, 21870, 23170, 24548, 26007, 27554, 29192, 30928,
            ],
            [
                32768, 34716, 36780, 38967, 41285, 43740, 46340, 49096, 52015, 55108, 58385, 61857,
            ],
            [
                0, 3896, 8025, 12399, 17034, 21944, 27145, 32657, 38495, 44681, 51235, 58179,
            ],
            [
                0, 7793, 16051, 24799, 34068, 43888, 54291, 65314, 11455, 23827, 36935, 50822,
            ],
            [
                0, 15587, 32102, 49599, 2600, 22240, 43047, 65092, 22911, 47655, 8335, 36109,
            ],
            [
                0, 31175, 64205, 33663, 5201, 44480, 20559, 64648, 45823, 29775, 16671, 6683,
            ],
        ];

        for (row, octave) in REFERENCE_ROWS.iter().zip(1..=14u8) {
            for (semitone, &expected) in row.iter().enumerate() {
                let tone = octave * 16 + semitone as u8;
                let expected_freq = (expected != 0).then(|| f32::from(expected));
                assert_eq!(
                    note_frequency(tone),
                    expected_freq,
                    "tone {tone} (octave {octave}, semitone {semitone})"
                );
            }
        }
    }

    // Reference: octave 0 is unfilled; semitone 12..=15 are unfilled; and in
    // `ZZT.EXE` 3.2 (TP 5.5 `Real48`) C11..C14 wrap `65536` to `0` (silent).
    #[test]
    fn note_frequencies_are_silent_outside_the_filled_range() {
        assert_eq!(note_frequency(0), None); // rest
        assert_eq!(note_frequency(15), None); // octave 0 (--c! reaches this)
        assert_eq!(note_frequency(108), None); // octave 6, semitone 12 (+++b#)
        assert_eq!(note_frequency(240), None); // drum
        assert_eq!(note_frequency(255), None);
        assert_eq!(note_frequency(1), None);
        assert_eq!(note_frequency(176), None); // C11 wraps 65536 -> 0
        assert_eq!(note_frequency(192), None); // C12 wraps 131072 -> 0
        assert_eq!(note_frequency(208), None); // C13 wraps 262144 -> 0
        assert_eq!(note_frequency(224), None); // C14 wraps 524288 -> 0
    }

    // Reference: SRC/SOUNDS.PAS:105-131 sets drum lengths to 14 except drum 0.
    #[test]
    fn drum_sequences_have_reference_lengths() {
        assert_eq!(drum_sequence(240), Some(&[3200u16][..]));
        for tone in 241..=249 {
            assert_eq!(drum_sequence(tone).map(<[u16]>::len), Some(14));
        }
        assert_eq!(drum_sequence(250), None);
        assert_eq!(drum_sequence(0), None);
    }

    // Reference: `SoundInitDrumTable` fills drums 1/2/6/7 from closed formulas
    // (`SRC/SOUNDS.PAS:114`, `116`, `124`, `126`) and leaves drum 3
    // uninitialized (`SRC/SOUNDS.PAS:111-112`). Drum 2's loop runs to 16, but
    // `Len` is 14, so only the first fourteen entries play.
    #[test]
    fn deterministic_drum_tables_match_the_reference_formulas() {
        assert_eq!(
            drum_sequence(241),
            Some(
                &[
                    1100, 1200, 1300, 1400, 1500, 1600, 1700, 1800, 1900, 2000, 2100, 2200, 2300,
                    2400
                ][..]
            )
        );
        assert_eq!(
            drum_sequence(242),
            Some(
                &[
                    4800, 4800, 8000, 1600, 4800, 4800, 8000, 1600, 4800, 4800, 8000, 1600, 4800,
                    4800
                ][..]
            )
        );
        assert_eq!(drum_sequence(243), Some(&[0; 14][..]));
        assert_eq!(
            drum_sequence(246),
            Some(
                &[
                    2200, 1760, 1760, 1320, 2640, 880, 2200, 1760, 1760, 1320, 2640, 880, 2200,
                    1760
                ][..]
            )
        );
        assert_eq!(
            drum_sequence(247),
            Some(
                &[
                    688, 676, 664, 652, 640, 628, 616, 604, 592, 580, 568, 556, 544, 532
                ][..]
            )
        );
    }

    // Reference: drums 4/5/8/9 use `Random` (`SRC/SOUNDS.PAS:118`, `121`, `128`,
    // `130`) in that order, sharing one `RandSeed`. `SoundInitDrumTable` runs in
    // the `SOUNDS` unit initialization section (`SRC/SOUNDS.PAS:341-343`), before
    // the main program's `Randomize` (`SRC/ZZT.PAS:146`), so the seed is always
    // the process-initial `RandSeed = 0`. These expected tables are the exact
    // values dumped from genuine `ZZT.EXE` 3.2 `DS:0x8D0A` (TP 5.5
    // `(HIWORD(RandSeed)) mod Range`, DIV-029).
    #[test]
    fn random_drum_tables_match_the_reference_seeded_sequence() {
        assert_eq!(
            drum_sequence(244),
            Some(
                &[
                    500, 2556, 1929, 3776, 3386, 4517, 1385, 1103, 4895, 3396, 874, 1616, 5124, 606
                ][..]
            )
        );
        assert_eq!(
            drum_sequence(245),
            Some(
                &[
                    1600, 1514, 1600, 821, 1600, 1715, 1600, 911, 1600, 1968, 1600, 1490, 1600,
                    1722
                ][..]
            )
        );
        assert_eq!(
            drum_sequence(248),
            Some(
                &[
                    1207, 1224, 1163, 1127, 1159, 1236, 1269, 1314, 1127, 1224, 1320, 1332, 1257,
                    1327
                ][..]
            )
        );
        assert_eq!(
            drum_sequence(249),
            Some(
                &[
                    378, 331, 316, 230, 224, 384, 480, 320, 358, 412, 376, 621, 554, 426
                ][..]
            )
        );
    }

    #[test]
    fn duration_to_samples_uses_the_device_rate() {
        assert_eq!(samples_for(2, 55, 44_100), 4_851);
        assert_eq!(samples_for(0, 55, 44_100), 0);
        assert_eq!(samples_for(1, 0, 44_100), 0);
        assert_eq!(samples_for(255, u32::MAX, u32::MAX), u64::MAX / 1000);
        assert_eq!(samples_for_ms(1, 44_100), 44);
    }

    // Reference: SRC/SOUNDS.PAS:196-212 wraps a zero duration byte to 255, so
    // a zero-duration step occupies 256 PIT ticks (wiki `Play`).
    #[test]
    fn zero_duration_uses_the_reference_256_tick_wrap() {
        assert_eq!(effective_duration(0), 256);
        assert_eq!(effective_duration(1), 1);
        assert_eq!(effective_duration(255), 255);
        assert_eq!(
            samples_for(effective_duration(0), 55, 44_100),
            samples_for(256, 55, 44_100)
        );
    }

    #[test]
    fn square_wave_alternates_signs() {
        let state = AudioState::new();
        state.set_step(tone(48, 1), 55, 44_100);
        let mut positive = 0;
        let mut negative = 0;
        let mut previous = 0.0;
        let mut crossings = 0;
        for _ in 0..samples_for(1, 55, 44_100) {
            let sample = state.next_sample(44_100);
            if sample > 0.0 {
                positive += 1;
            } else if sample < 0.0 {
                negative += 1;
            }
            if previous != 0.0 && sample != previous {
                crossings += 1;
            }
            previous = sample;
        }
        assert!(positive > 0);
        assert!(negative > 0);
        // 2425 samples at 256 Hz is about 14.08 cycles, or about 28 sign
        // changes.
        assert!((26..=30).contains(&crossings), "crossings = {crossings}");
        assert_eq!(state.remaining.load(Ordering::Relaxed), 0);
    }

    // Reference: the timer handler's byte counter wraps 0 to 255, so the step
    // lasts 256 PIT ticks (`SRC/SOUNDS.PAS:196-212`, wiki `Play`).
    #[test]
    fn zero_duration_sounds_for_256_engine_ticks() {
        let state = AudioState::new();
        state.set_step(tone(48, 0), 55, 44_100);
        assert_eq!(
            state.remaining.load(Ordering::Relaxed),
            samples_for(256, 55, 44_100)
        );
        assert_eq!(state.next_sample(44_100), AMPLITUDE);
    }

    #[test]
    fn new_step_replaces_the_current_tone() {
        let state = AudioState::new();
        state.set_step(tone(48, 2), 55, 44_100);
        assert_eq!(state.next_sample(44_100), AMPLITUDE);
        state.set_step(tone(50, 1), 55, 44_100);
        assert_eq!(
            f32::from_bits(state.frequency.load(Ordering::Relaxed)),
            note_frequency(50).unwrap()
        );
        assert_eq!(state.remaining.load(Ordering::Relaxed), 2_425);
    }

    #[test]
    fn pause_preserves_remaining_samples_and_resume_continues() {
        let state = AudioState::new();
        state.set_step(tone(48, 2), 55, 44_100);
        assert_eq!(state.next_sample(44_100), AMPLITUDE);
        let remaining = state.remaining.load(Ordering::Relaxed);
        state.paused.store(true, Ordering::Relaxed);
        for _ in 0..100 {
            assert_eq!(state.next_sample(44_100), 0.0);
        }
        assert_eq!(state.remaining.load(Ordering::Relaxed), remaining);
        state.paused.store(false, Ordering::Relaxed);
        assert!(state.next_sample(44_100) != 0.0);
        assert_eq!(state.remaining.load(Ordering::Relaxed), remaining - 1);
    }

    #[test]
    fn clear_silences_and_drops_the_step() {
        let state = AudioState::new();
        state.set_step(tone(240, 2), 55, 44_100);
        state.clear_direct();
        assert_eq!(state.remaining.load(Ordering::Relaxed), 0);
        assert_eq!(state.frequency.load(Ordering::Relaxed), 0.0f32.to_bits());
        assert!(!state.drum.load(Ordering::Relaxed));
        assert_eq!(state.drum_id.load(Ordering::Relaxed), 0);
        assert_eq!(state.drum_total.load(Ordering::Relaxed), 0);
        assert_eq!(state.next_sample(44_100), 0.0);
    }

    #[test]
    fn failed_state_silences_output_without_consuming_samples() {
        let state = AudioState::new();
        state.set_step(tone(48, 1), 55, 44_100);
        state.failed.store(true, Ordering::Relaxed);
        assert_eq!(state.next_sample(44_100), 0.0);
        assert_eq!(
            state.remaining.load(Ordering::Relaxed),
            samples_for(1, 55, 44_100)
        );
    }

    #[test]
    fn zero_sample_rate_is_silent() {
        let state = AudioState::new();
        state.set_step(tone(48, 1), 55, 0);
        assert_eq!(state.remaining.load(Ordering::Relaxed), 0);
        assert_eq!(state.next_sample(0), 0.0);
        assert_eq!(state.square_wave(256.0, 0), 0.0);
    }

    #[test]
    fn drums_start_the_sequence_then_silence_for_the_rest_of_the_step() {
        let state = AudioState::new();
        // Drum 0 is one 1 ms entry; a 2 * 55 ms step leaves silence after it.
        state.set_step(tone(240, 2), 55, 44_100);
        let mut samples = 0;
        for _ in 0..samples_for(2, 55, 44_100) {
            if state.next_sample(44_100) != 0.0 {
                samples += 1;
            }
        }
        // 1 ms at 44.1 kHz is 44 samples; allow the phase/silence boundary.
        assert!((40..=45).contains(&samples));
        assert_eq!(state.remaining.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn drums_step_one_entry_per_millisecond() {
        let state = AudioState::new();
        // Drum 1 has fourteen 1 ms entries; a 2 * 55 ms step leaves silence.
        state.set_step(tone(241, 2), 55, 44_100);
        let mut audible = 0;
        for _ in 0..samples_for(2, 55, 44_100) {
            if state.next_sample(44_100) != 0.0 {
                audible += 1;
            }
        }
        // 14 ms at 44.1 kHz is about 617 samples; allow the 1 ms boundary.
        assert!((610..=620).contains(&audible), "audible = {audible}");
        assert_eq!(state.remaining.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn null_sink_is_silent_and_never_fails() {
        let mut player = PitchPlayer::null();
        assert!(!player.is_failed());
        assert!(player.play_step(tone(48, 1), 55).is_ok());
        assert!(player.play_blip().is_ok());
        player.set_paused(true);
        player.set_paused(false);
        player.clear();
        assert!(!player.is_failed());
    }

    // Reference: the PIT sequencer starts the first step on the tick after the
    // program is loaded, and advances one duration unit per 54.925 ms tick.
    #[test]
    fn callback_sequencer_advances_one_step_per_pit_tick() {
        let state = AudioState::new();
        let mut callback = CallbackSequencer::new();
        let sample_rate = 44_100u32;
        let channels = 1usize;

        // Push a two-step program directly through the command ring.
        state.push_command(encode_replace(1, 2));
        state.push_command(encode_step(tone(48, 1)));
        state.push_command(encode_step(tone(50, 1)));
        state.push_command(TAG_CONTROL | CONTROL_END);

        let samples_per_tick = (u64::from(sample_rate) * PIT_DIVISOR / PIT_INPUT_HZ) as usize;
        // A little over three PIT ticks covers the fractional sample boundary.
        let mut data = vec![0.0; samples_per_tick * 3 + 2];
        callback.render(&mut data, channels, sample_rate, &state);

        // Two steps of one tick each: the first starts on tick 1, the second on
        // tick 2, and the program is exhausted on tick 3.
        assert_eq!(state.position_for(1), 2);
        assert!(!state.is_playing_for_test());
    }

    // Reference: `SoundQueue` trims the played prefix before an append
    // (`SRC/SOUNDS.PAS:71-75`), so the callback buffer stays bounded and the
    // published started count stays absolute across the compaction.
    #[test]
    fn callback_sequencer_compacts_appends_and_keeps_the_started_count() {
        let state = AudioState::new();
        let mut callback = CallbackSequencer::new();
        state.push_commands(&[
            encode_replace(1, 2),
            encode_step(tone(48, 1)),
            encode_step(tone(50, 1)),
            TAG_CONTROL | CONTROL_END,
        ]);
        let mut data = vec![0.0; 3000];
        callback.render(&mut data, 1, 44_100, &state);
        assert_eq!(state.position_for(1), 1);

        state.push_commands(&[
            TAG_APPEND,
            encode_step(tone(52, 1)),
            TAG_CONTROL | CONTROL_END,
        ]);
        callback.apply_commands(&state);
        // The compaction drops the started step, the append fits, and the
        // absolute started count does not reset.
        assert_eq!(state.position_for(1), 1);
        assert_eq!(callback.sequencer.len(), 2);
        assert!(state.is_playing_for_test());

        callback.render(&mut data, 1, 44_100, &state);
        assert_eq!(state.position_for(1), 2);

        // An empty append still trims the played prefix.
        state.push_commands(&[TAG_APPEND, TAG_CONTROL | CONTROL_END]);
        callback.apply_commands(&state);
        assert_eq!(state.position_for(1), 2);
        assert_eq!(callback.sequencer.len(), 1);
    }

    // Reference: `ElementPlayerTick` calls `Sound(110)` followed immediately by
    // `NoSound` (`SRC/ELEMENTS.PAS:1394-1403`). The blip uses a raw 110 Hz
    // frequency (not a `SoundFreqTable` lookup) with a short, softened pulse so
    // it sounds like a subtle PC-speaker tick rather than a harsh 1 ms pop.
    #[test]
    fn direct_blip_uses_110_hz() {
        let state = AudioState::new();
        state.set_movement_blip(44_100);
        assert_eq!(
            f32::from_bits(state.frequency.load(Ordering::Relaxed)),
            110.0
        );
        // 200 µs at 44.1 kHz rounds to 9 samples.
        assert_eq!(state.remaining.load(Ordering::Relaxed), 9);
        let sample = state.next_sample(44_100);
        assert!((sample - AMPLITUDE * MOVEMENT_BLIP_GAIN).abs() < 1e-6);
    }

    // The SPSC ring must publish a whole replace/append batch or reject it; a
    // partial batch would let the callback see a replace before its steps.
    #[test]
    fn command_ring_rejects_a_full_batch() {
        let state = AudioState::new();
        let fill = vec![0u64; COMMAND_CAPACITY];
        assert!(state.push_commands(&fill));
        assert_eq!(state.command_space(), 0);
        assert!(!state.push_commands(&[0]));

        for _ in 0..COMMAND_CAPACITY {
            assert!(state.pop_command().is_some());
        }
        assert_eq!(state.command_space(), COMMAND_CAPACITY as u32);
    }

    // Reference: `SoundQueue` replaces the buffer cleanly for any generation,
    // including generations with bit 14 set (`0x4000..=0x7FFF`), high bits,
    // and full 127-step patterns (`SRC/SOUNDS.PAS:65-70`, ADR 0028).
    #[test]
    fn replace_command_preserves_full_generation_without_tag_collision() {
        let state = AudioState::new();
        let mut callback = CallbackSequencer::new();
        let full_pattern = vec![tone(48, 1); MAX_PROGRAM_STEPS];
        let mut last_mailbox = 0;

        // First load a 127-step buffer, then replace at generations that
        // previously collided with bit 30 (`TAG_CONTROL`) and panicked in
        // `Sequencer::append`.
        state.submit_replace(1, 2, &full_pattern, &mut last_mailbox);
        callback.apply_commands(&state);
        assert_eq!(callback.sequencer.len(), MAX_PROGRAM_STEPS);

        for generation in [0x4000, 0x7FFF, 0x8001, 0xFFFF, u32::MAX] {
            state.submit_replace(generation, -1, &full_pattern, &mut last_mailbox);
            callback.apply_commands(&state);
            assert_eq!(callback.sequencer.generation(), generation);
            assert_eq!(callback.sequencer.priority(), -1);
            assert_eq!(callback.sequencer.len(), MAX_PROGRAM_STEPS);
            assert_eq!(state.position_for(generation), 0);
            assert!(state.is_playing());
        }
    }

    // Reference: foreground `SoundQueue`/`SoundClearQueue` updates to
    // `SoundIsPlaying` cannot be overwritten by a stale timer interrupt from an
    // earlier generation (`SRC/SOUNDS.PAS:60-86`, `184-216`, ADR 0028).
    #[test]
    fn interleaved_advance_unit_cannot_clobber_newer_replace_or_clear() {
        let state = AudioState::new();
        let mut callback = CallbackSequencer::new();
        let mut last_mailbox = 0;

        // Generation 1 plays a 1-step cue.
        state.submit_replace(1, 2, &[tone(48, 1)], &mut last_mailbox);
        callback.apply_commands(&state);
        callback.advance_unit(&state); // starts step 1
        assert!(state.is_playing());

        // Main thread submits generation 2 before the callback finishes gen 1.
        state.submit_replace(2, 2, &[tone(52, 2)], &mut last_mailbox);
        assert!(state.is_playing());

        // Callback runs `advance_unit` for stale generation 1 and finishes it.
        callback.advance_unit(&state);
        assert!(!callback.sequencer.is_playing());
        // Main thread still observes `is_playing() == true` for pending gen 2!
        assert!(state.is_playing());

        // Once the callback applies generation 2, it plays normally.
        callback.apply_commands(&state);
        assert!(state.is_playing());
        assert_eq!(callback.sequencer.generation(), 2);

        // Now main thread clears while generation 2 is still running.
        state.submit_clear(&mut last_mailbox);
        assert!(!state.is_playing());
        // Stale callback `advance_unit` on gen 2 cannot resurrect `is_playing`.
        callback.advance_unit(&state);
        assert!(!state.is_playing());

        callback.apply_commands(&state);
        assert!(!state.is_playing());
    }

    // Reference: high-rate `SoundQueue` bursts (e.g. Speed-0 play) must never
    // permanently kill pitched audio when the command ring saturates transiently
    // (`SRC/SOUNDS.PAS:60-79`, ADR 0028).
    #[test]
    fn speed_zero_burst_overflow_coalesces_without_failing_stream() {
        let state = AudioState::new();
        let mut callback = CallbackSequencer::new();
        let mut last_mailbox = 0;
        let full_pattern = vec![tone(48, 1); MAX_PROGRAM_STEPS];

        // 40 back-to-back 127-step replaces exceed the 4096-word ring without
        // the callback running in between.
        for generation in 1..=40u32 {
            let mut pattern = full_pattern.clone();
            pattern[0] = tone(48 + (generation % 12) as u8, 1);
            state.submit_replace(generation, 2, &pattern, &mut last_mailbox);
        }

        assert!(
            !state.failed.load(Ordering::Relaxed),
            "transient ring saturation must not poison the cpal stream"
        );
        assert!(state.is_playing());

        // Callback drains the ring and picks up the latest coalesced mailbox.
        callback.apply_commands(&state);
        assert_eq!(callback.sequencer.generation(), 40);
        assert_eq!(callback.sequencer.len(), MAX_PROGRAM_STEPS);
        assert!(state.is_playing());
    }

    // Defensive guard: a degenerate stream reporting 0 channels or 0 Hz sample
    // rate must be rejected rather than stalling the callback.
    #[test]
    fn zero_sample_rate_and_channels_are_rejected() {
        assert!(matches!(
            validate_stream_config(1, 0),
            Err(AudioError::UnsupportedFormat)
        ));
        assert!(matches!(
            validate_stream_config(0, 44_100),
            Err(AudioError::UnsupportedFormat)
        ));
        assert!(validate_stream_config(2, 44_100).is_ok());

        // Rendering with 0 sample rate or 0 channels must return silence cleanly.
        let state = AudioState::new();
        let mut callback = CallbackSequencer::new();
        let mut data = vec![1.0; 16];
        callback.render(&mut data, 1, 0, &state);
        assert!(data.iter().all(|s| *s == 0.0));
        data.fill(1.0);
        callback.render(&mut data, 0, 44_100, &state);
        assert!(data.iter().all(|s| *s == 0.0));
    }

    // Reference: the 18.2 Hz PIT timer keeps advancing even during direct
    // speaker steps (`SRC/SOUNDS.PAS:184-216`).
    #[test]
    fn direct_step_keeps_advancing_pit_accumulator() {
        let state = AudioState::new();
        let mut callback = CallbackSequencer::new();
        let sample_rate = 44_100u32;
        state.set_direct_frequency(110.0, 500);
        let mut data = vec![0.0; 500];
        callback.render(&mut data, 1, sample_rate, &state);
        assert_eq!(callback.unit_accumulator, 500 * PIT_INPUT_HZ);
    }

    // Reference: the ISR freezes with the port-only pause and silences while
    // failed or disabled (`SRC/SOUNDS.PAS:192-195`).
    #[test]
    fn callback_sequencer_honors_pause_failure_and_enabled() {
        let state = AudioState::new();
        let mut callback = CallbackSequencer::new();
        state.push_commands(&[
            encode_replace(1, 2),
            encode_step(tone(48, 1)),
            TAG_CONTROL | CONTROL_END,
        ]);

        let mut data = vec![1.0; 256];
        state.paused.store(true, Ordering::Relaxed);
        callback.render(&mut data, 1, 44_100, &state);
        assert!(data.iter().all(|sample| *sample == 0.0));

        state.paused.store(false, Ordering::Relaxed);
        state.failed.store(true, Ordering::Relaxed);
        callback.render(&mut data, 1, 44_100, &state);
        assert!(data.iter().all(|sample| *sample == 0.0));

        state.failed.store(false, Ordering::Relaxed);
        state.enabled.store(false, Ordering::Relaxed);
        callback.render(&mut data, 1, 44_100, &state);
        assert!(data.iter().all(|sample| *sample == 0.0));
        assert!(!state.is_playing_for_test());
    }

    // Reference: `SoundPlayDrum` steps the drum table inside the PIT step.
    #[test]
    fn callback_sequencer_renders_a_drum_program() {
        let state = AudioState::new();
        let mut callback = CallbackSequencer::new();
        state.push_commands(&[
            encode_replace(1, 2),
            encode_step(tone(240, 1)),
            TAG_CONTROL | CONTROL_END,
        ]);

        // A little over one PIT tick so the sequencer starts the drum step.
        let mut data = vec![0.0; 3000];
        callback.render(&mut data, 1, 44_100, &state);
        assert!(data.iter().any(|sample| *sample != 0.0));
        assert_eq!(state.position_for(1), 1);
    }

    // DIV-037 (platform, ADR 0028 amendment): headless/SSH sessions must not
    // print ALSA diagnostics to stderr when the device probe fails. ALSA targets
    // install the thread-local quiet handler before the probe; WASAPI and
    // CoreAudio do not write backend diagnostics, so the adapter is a no-op
    // there. The DOS PC speaker is always present, so this remains a platform
    // limit rather than a reference behavior (DIV-033).
    #[test]
    fn backend_diagnostics_are_silenced_only_on_alsa_targets() {
        let installed = silence_backend_diagnostics();
        #[cfg(any(
            target_os = "linux",
            target_os = "freebsd",
            target_os = "dragonfly",
            target_os = "netbsd"
        ))]
        assert!(installed);
        #[cfg(not(any(
            target_os = "linux",
            target_os = "freebsd",
            target_os = "dragonfly",
            target_os = "netbsd"
        )))]
        assert!(!installed);
    }

    // DIV-037: installing the process-wide ALSA
    // handler succeeds on ALSA targets and `silence_backend_diagnostics` is
    // idempotent. Restore the default handler at the end of the direct FFI
    // probe so the test does not leak process-global ALSA state.
    #[cfg(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "dragonfly",
        target_os = "netbsd"
    ))]
    #[test]
    fn alsa_error_handler_is_installed_and_idempotent() {
        assert!(silence_backend_diagnostics());
        assert!(silence_backend_diagnostics());
        let handler = quiet_alsa_error_handler();
        let status = unsafe { alsa_sys::snd_lib_error_set_handler(handler) };
        assert_eq!(status, 0);
        // Restore the quiet handler (or ALSA default if no audio runs) cleanly.
        let restore = unsafe { alsa_sys::snd_lib_error_set_handler(None) };
        assert_eq!(restore, 0);
        // Re-install our quiet handler so any later ALSA test remains quiet.
        let reinstall = unsafe { alsa_sys::snd_lib_error_set_handler(handler) };
        assert_eq!(reinstall, 0);
    }

    // ADR 0070: one-pole RC low-pass filter smooths square-wave edges and
    // decays cleanly to exact zero during silence without leaving denormals.
    #[test]
    fn lowpass_filter_smooths_step_edges_and_decays_to_silence() {
        let mut callback = CallbackSequencer::new();
        let alpha = lowpass_alpha(44_100);
        assert!(alpha > 0.0 && alpha < 1.0);

        let first = callback.filter_sample(AMPLITUDE, alpha);
        assert!(first > 0.0 && first < AMPLITUDE);
        let second = callback.filter_sample(AMPLITUDE, alpha);
        assert!(second > first && second < AMPLITUDE);

        let mut prev = second;
        for _ in 0..32 {
            prev = callback.filter_sample(AMPLITUDE, alpha);
        }
        assert!((prev - AMPLITUDE).abs() < 1e-4);

        // Decaying to silence starts smoothly below peak and snaps to exact 0.0.
        let decay_first = callback.filter_sample(0.0, alpha);
        assert!(decay_first > 0.0 && decay_first < prev);
        for _ in 0..64 {
            callback.filter_sample(0.0, alpha);
        }
        assert_eq!(callback.lowpass_state, 0.0);
    }

    // ADR 0070: the speaker low-pass filter attenuates ultrasonic / near-Nyquist
    // square-wave edges far more strongly than audible ZZT notes, and scales
    // smoothly with sample rate.
    #[test]
    fn lowpass_filter_attenuates_high_frequencies_and_scales_with_rate() {
        assert!(lowpass_alpha(96_000) < lowpass_alpha(44_100));
        assert!(lowpass_alpha(44_100) < lowpass_alpha(22_050));

        let alpha = lowpass_alpha(44_100);
        let mut low_cb = CallbackSequencer::new();
        let mut high_cb = CallbackSequencer::new();

        let mut low_energy = 0.0f32;
        let mut high_energy = 0.0f32;
        for i in 0..512 {
            // ~256 Hz square wave (~86 samples per half-period at 44.1 kHz).
            let low_raw = if (i / 86) % 2 == 0 {
                AMPLITUDE
            } else {
                -AMPLITUDE
            };
            // Nyquist alternating square wave (~22.05 kHz).
            let high_raw = if i % 2 == 0 { AMPLITUDE } else { -AMPLITUDE };

            let low_out = low_cb.filter_sample(low_raw, alpha);
            let high_out = high_cb.filter_sample(high_raw, alpha);
            low_energy += low_out * low_out;
            high_energy += high_out * high_out;
        }
        assert!(
            high_energy < low_energy * 0.25,
            "expected high_energy ({high_energy}) << low_energy ({low_energy})"
        );
    }

    // ADR 0070: pause, failure, and SoundEnabled=false clear the low-pass state
    // so silence output never leaks a stale tail from before the mute.
    #[test]
    fn lowpass_state_resets_on_pause_failure_and_disabled() {
        let state = AudioState::new();
        let mut callback = CallbackSequencer::new();
        let mut data = vec![0.0; 64];

        // 1. Paused clears the low-pass state and silences output.
        state.set_direct_frequency(256.0, 64);
        callback.render(&mut data, 1, 44_100, &state);
        assert!(callback.lowpass_state != 0.0);
        state.paused.store(true, Ordering::Relaxed);
        callback.render(&mut data, 1, 44_100, &state);
        assert_eq!(callback.lowpass_state, 0.0);
        assert!(data.iter().all(|s| *s == 0.0));
        state.paused.store(false, Ordering::Relaxed);

        // 2. Failed clears the low-pass state and silences output.
        state.set_direct_frequency(256.0, 64);
        callback.render(&mut data, 1, 44_100, &state);
        assert!(callback.lowpass_state != 0.0);
        state.failed.store(true, Ordering::Relaxed);
        callback.render(&mut data, 1, 44_100, &state);
        assert_eq!(callback.lowpass_state, 0.0);
        assert!(data.iter().all(|s| *s == 0.0));
        state.failed.store(false, Ordering::Relaxed);

        // 3. SoundEnabled=false clears the low-pass state and silences output.
        state.set_direct_frequency(256.0, 64);
        callback.render(&mut data, 1, 44_100, &state);
        assert!(callback.lowpass_state != 0.0);
        state.enabled.store(false, Ordering::Relaxed);
        callback.render(&mut data, 1, 44_100, &state);
        assert_eq!(callback.lowpass_state, 0.0);
        assert!(data.iter().all(|s| *s == 0.0));
    }

    impl AudioState {
        fn is_playing_for_test(&self) -> bool {
            self.is_playing()
        }
    }
}
