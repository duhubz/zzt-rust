//! Reusable editor prompts derived from `SidebarPrompt*` in
//! `reference/reconstruction-of-zzt/SRC/GAME.PAS:427-644`.
//!
//! The widgets are pure state machines. The terminal frontend renders them as
//! sidebar panels or modals and feeds them key presses.

use crossterm::event::KeyCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptOutcome {
    Pending,
    Accepted,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StringMode {
    Numeric,
    Alphanumeric,
    Any,
}

/// `PromptString` (`SRC/GAME.PAS:559-609`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StringPrompt {
    pub label: String,
    pub extension: String,
    pub value: String,
    pub mode: StringMode,
    pub width: usize,
    original: String,
    first_key: bool,
    /// Stale `input[1]` byte: the character last written at position 1, kept
    /// when the length is erased (`SRC/GAME.PAS:1360`, `600-608`).
    stale_first: u8,
}

impl StringPrompt {
    pub fn new(
        label: impl Into<String>,
        initial: impl Into<String>,
        mode: StringMode,
        width: usize,
    ) -> Self {
        let value = initial.into();
        Self {
            label: label.into(),
            extension: String::new(),
            original: value.clone(),
            value,
            mode,
            width,
            first_key: true,
            stale_first: 0,
        }
    }

    pub fn with_extension(mut self, extension: impl Into<String>) -> Self {
        self.extension = extension.into();
        self
    }

    pub fn handle_key(&mut self, code: KeyCode) -> PromptOutcome {
        match code {
            KeyCode::Esc => {
                self.value = self.original.clone();
                // `PromptString` restores `oldBuffer` (`SRC/GAME.PAS:606-608`);
                // an empty debug buffer copies only the length byte, so the
                // typed `+`/`-` stays in `input[1]`.
                PromptOutcome::Cancelled
            }
            KeyCode::Enter => PromptOutcome::Accepted,
            KeyCode::Backspace | KeyCode::Left => {
                self.value.pop();
                self.first_key = false;
                PromptOutcome::Pending
            }
            KeyCode::Char(character) => {
                let printable = (32..128).contains(&(character as u32));
                // Reference `PromptString` clears the buffer before applying the
                // mode filter, then clears `firstKeyPress` after every key
                // (`SRC/GAME.PAS:579-604`). A rejected printable key still
                // clears the old value.
                if printable && self.value.len() < self.width && self.first_key {
                    self.value.clear();
                }
                self.first_key = false;
                if !printable || self.value.len() >= self.width {
                    return PromptOutcome::Pending;
                }
                let accepted = match self.mode {
                    StringMode::Numeric => character.is_ascii_digit(),
                    StringMode::Alphanumeric => {
                        character.is_ascii_alphanumeric() || character == '-'
                    }
                    StringMode::Any => true,
                };
                if accepted {
                    // A character appended to an empty buffer is written at
                    // position 1, replacing `input[1]`; later characters land
                    // after it (`SRC/GAME.PAS:579-590`).
                    if self.value.is_empty() {
                        self.stale_first = character as u32 as u8;
                    }
                    if self.mode == StringMode::Alphanumeric {
                        self.value.push(character.to_ascii_uppercase());
                    } else {
                        self.value.push(character);
                    }
                }
                PromptOutcome::Pending
            }
            _ => {
                // `PromptString` clears `firstKeyPress` after every key
                // (`SRC/GAME.PAS:604`), including ignored keys.
                self.first_key = false;
                PromptOutcome::Pending
            }
        }
    }

    /// The stale `input[1]` byte after the length was erased.
    pub(crate) fn stale_first(&self) -> u8 {
        self.stale_first
    }
}

/// `SidebarPromptYesNo` (`SRC/GAME.PAS:611-629`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YesNoPrompt {
    pub message: String,
    pub default: bool,
}

impl YesNoPrompt {
    pub fn new(message: impl Into<String>, default: bool) -> Self {
        Self {
            message: message.into(),
            default,
        }
    }

    pub fn handle_key(&mut self, code: KeyCode) -> PromptOutcome {
        match code {
            KeyCode::Esc => PromptOutcome::Cancelled,
            KeyCode::Char('y') | KeyCode::Char('Y') => PromptOutcome::Accepted,
            KeyCode::Char('n') | KeyCode::Char('N') => PromptOutcome::Accepted,
            _ => PromptOutcome::Pending,
        }
    }

    pub fn answer(&self, code: KeyCode) -> bool {
        matches!(code, KeyCode::Char('y') | KeyCode::Char('Y'))
    }
}

/// `SidebarPromptChoice` (`SRC/GAME.PAS:501-540`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChoicePrompt {
    pub label: String,
    pub choices: Vec<String>,
    pub selected: usize,
}

impl ChoicePrompt {
    pub fn new(
        label: impl Into<String>,
        choices: impl IntoIterator<Item = impl Into<String>>,
        selected: usize,
    ) -> Self {
        let choices: Vec<String> = choices.into_iter().map(Into::into).collect();
        let selected = selected.min(choices.len().saturating_sub(1));
        Self {
            label: label.into(),
            choices,
            selected,
        }
    }

    pub fn handle_key(&mut self, code: KeyCode) -> PromptOutcome {
        match code {
            // `SidebarPromptChoice` takes `var result` and exits on Esc without
            // restoring the original (`SRC/GAME.PAS:501-540`).
            KeyCode::Esc => PromptOutcome::Cancelled,
            KeyCode::Enter => PromptOutcome::Accepted,
            // `SidebarPromptChoice` moves only on `InputDeltaX` (`531`), so Up,
            // Down, keypad `8`, and keypad `2` do nothing. `InputUpdate` maps
            // Left/keypad `4` to -1 and Right/keypad `6` to +1
            // (`SRC/INPUT.PAS:217-233`).
            KeyCode::Left | KeyCode::Char('4') => {
                self.selected = self.selected.saturating_sub(1);
                PromptOutcome::Pending
            }
            KeyCode::Right | KeyCode::Char('6') => {
                if self.selected + 1 < self.choices.len() {
                    self.selected += 1;
                }
                PromptOutcome::Pending
            }
            _ => PromptOutcome::Pending,
        }
    }
}

/// `SidebarPromptSlider` (`SRC/GAME.PAS:458-499`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SliderPrompt {
    pub label: String,
    pub value: u8,
    pub start_char: char,
    pub end_char: char,
}

impl SliderPrompt {
    pub fn new(label: impl Into<String>, value: u8, start_char: char, end_char: char) -> Self {
        Self {
            label: label.into(),
            value,
            start_char,
            end_char,
        }
    }

    pub fn handle_key(&mut self, code: KeyCode) -> PromptOutcome {
        match code {
            // `SidebarPromptSlider` takes `var value` and exits on Esc without
            // restoring the original (`SRC/GAME.PAS:458-499`). Arrow Left/Right
            // move by `InputDeltaX`; a `1`..`9` key (including keypad `4`/`6`,
            // which are also digits) sets the value directly (`485-494`).
            KeyCode::Esc => PromptOutcome::Cancelled,
            KeyCode::Enter => PromptOutcome::Accepted,
            KeyCode::Left => {
                if self.value > 0 && self.value - 1 <= 8 {
                    self.value -= 1;
                }
                PromptOutcome::Pending
            }
            KeyCode::Right => {
                if self.value < 8 {
                    self.value += 1;
                }
                PromptOutcome::Pending
            }
            KeyCode::Char(character @ '1'..='9') => {
                self.value = character as u8 - b'1';
                PromptOutcome::Pending
            }
            _ => PromptOutcome::Pending,
        }
    }
}

/// `SidebarPromptDirection` (`SRC/GAME.PAS:542-557`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectionPrompt {
    pub label: String,
    pub choice: u8,
}

pub const DIRECTION_DELTAS: [(i16, i16); 4] = [(0, -1), (0, 1), (-1, 0), (1, 0)];

impl DirectionPrompt {
    pub fn new(label: impl Into<String>, step_x: i16, step_y: i16) -> Self {
        let choice = if step_y == -1 {
            0
        } else if step_y == 1 {
            1
        } else if step_x == -1 {
            2
        } else {
            3
        };
        Self {
            label: label.into(),
            choice,
        }
    }

    pub fn handle_key(&mut self, code: KeyCode) -> PromptOutcome {
        match code {
            // `SidebarPromptDirection` writes the selected `NeighborDelta`
            // back on every exit, including Esc (`SRC/GAME.PAS:542-557`).
            KeyCode::Esc => PromptOutcome::Cancelled,
            KeyCode::Enter => PromptOutcome::Accepted,
            // `SidebarPromptDirection` delegates to `SidebarPromptChoice`, which
            // moves only on `InputDeltaX` (`SRC/GAME.PAS:531`, `554`); Up/Down
            // and keypad `8`/`2` do nothing, and keypad `4`/`6` move left/right
            // (`SRC/INPUT.PAS:217-233`).
            KeyCode::Left | KeyCode::Char('4') => {
                self.choice = self.choice.saturating_sub(1);
                PromptOutcome::Pending
            }
            KeyCode::Right | KeyCode::Char('6') => {
                if self.choice < 3 {
                    self.choice += 1;
                }
                PromptOutcome::Pending
            }
            _ => PromptOutcome::Pending,
        }
    }

    pub fn delta(&self) -> (i16, i16) {
        DIRECTION_DELTAS[self.choice as usize % 4]
    }
}

/// `SidebarPromptCharacter` (`SRC/GAME.PAS:427-456`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterPrompt {
    pub label: String,
    pub value: u8,
}

impl CharacterPrompt {
    pub fn new(label: impl Into<String>, value: u8) -> Self {
        Self {
            label: label.into(),
            value,
        }
    }

    pub fn handle_key(&mut self, code: KeyCode) -> PromptOutcome {
        match code {
            // `SidebarPromptCharacter` takes `var value` and exits on Esc
            // without restoring the original (`SRC/GAME.PAS:427-456`). It moves
            // on `InputDeltaX`, so Left/keypad `4` and Right/keypad `6` change
            // the value while Up/Down/keypad `8`/`2` do nothing (`447-453`).
            KeyCode::Esc => PromptOutcome::Cancelled,
            KeyCode::Enter => PromptOutcome::Accepted,
            KeyCode::Left | KeyCode::Char('4') => {
                self.value = self.value.wrapping_sub(1);
                PromptOutcome::Pending
            }
            KeyCode::Right | KeyCode::Char('6') => {
                self.value = self.value.wrapping_add(1);
                PromptOutcome::Pending
            }
            KeyCode::Tab => {
                self.value = self.value.wrapping_add(9);
                PromptOutcome::Pending
            }
            _ => PromptOutcome::Pending,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: SRC/GAME.PAS:559-609 PromptString clears the buffer on the
    // first printable key before filtering, so a rejected key still clears it.
    #[test]
    fn string_prompt_filters_numeric_and_alphanumeric_input() {
        let mut numeric = StringPrompt::new("Maximum shots?", "255", StringMode::Numeric, 8);
        assert_eq!(
            numeric.handle_key(KeyCode::Char('a')),
            PromptOutcome::Pending
        );
        assert_eq!(numeric.value, "");
        numeric.handle_key(KeyCode::Char('7'));
        assert_eq!(numeric.value, "7");
        assert_eq!(numeric.handle_key(KeyCode::Enter), PromptOutcome::Accepted);

        let mut alphanumeric = StringPrompt::new("Save world:", "", StringMode::Alphanumeric, 8);
        alphanumeric.handle_key(KeyCode::Char('d'));
        alphanumeric.handle_key(KeyCode::Char('e'));
        alphanumeric.handle_key(KeyCode::Char('m'));
        alphanumeric.handle_key(KeyCode::Char('o'));
        assert_eq!(alphanumeric.value, "DEMO");
    }

    #[test]
    fn string_prompt_ignored_key_consumes_the_first_key_state() {
        let mut prompt = StringPrompt::new("Title:", "OLD", StringMode::Any, 50);
        prompt.handle_key(KeyCode::Right);
        prompt.handle_key(KeyCode::Char('X'));
        assert_eq!(prompt.value, "OLDX");
    }

    #[test]
    fn string_prompt_consumes_the_first_key_even_when_filtered() {
        let mut prompt = StringPrompt::new("Save world:", "OLD", StringMode::Alphanumeric, 8);
        prompt.handle_key(KeyCode::Char('!'));
        assert_eq!(prompt.value, "");
        prompt.handle_key(KeyCode::Char('d'));
        assert_eq!(prompt.value, "D");
    }

    #[test]
    fn string_prompt_escape_restores_the_original_value() {
        let mut prompt = StringPrompt::new("Title:", "Old", StringMode::Any, 50);
        prompt.handle_key(KeyCode::Char('X'));
        assert_eq!(prompt.handle_key(KeyCode::Esc), PromptOutcome::Cancelled);
        assert_eq!(prompt.value, "Old");
    }

    // Reference: `PromptString` writes `buffer := ''` before the first accepted
    // key, which rewrites only the length byte; the character lands at
    // `buffer[1]`. Backspace removes it from the length but not the storage,
    // and Esc restores `oldBuffer` the same way (`SRC/GAME.PAS:579-608`).
    #[test]
    fn string_prompt_keeps_the_stale_input_byte() {
        let mut prompt = StringPrompt::new("", "", StringMode::Any, 11);
        prompt.handle_key(KeyCode::Char('+'));
        prompt.handle_key(KeyCode::Backspace);
        assert_eq!(prompt.stale_first(), b'+');
        assert_eq!(prompt.handle_key(KeyCode::Esc), PromptOutcome::Cancelled);
        assert_eq!(
            prompt.stale_first(),
            b'+',
            "Esc copies only the length byte"
        );

        // A later character appended to the empty buffer replaces position 1.
        let mut prompt = StringPrompt::new("", "", StringMode::Any, 11);
        prompt.handle_key(KeyCode::Char('+'));
        prompt.handle_key(KeyCode::Backspace);
        prompt.handle_key(KeyCode::Char('H'));
        prompt.handle_key(KeyCode::Backspace);
        assert_eq!(prompt.stale_first(), b'H');
    }

    #[test]
    fn yes_no_accepts_y_and_n_and_cancels_on_escape() {
        let mut prompt = YesNoPrompt::new("Clear board? ", false);
        assert_eq!(
            prompt.handle_key(KeyCode::Char('y')),
            PromptOutcome::Accepted
        );
        assert!(prompt.answer(KeyCode::Char('y')));
        assert!(!prompt.answer(KeyCode::Char('n')));
        assert_eq!(prompt.handle_key(KeyCode::Esc), PromptOutcome::Cancelled);
    }

    #[test]
    fn slider_clamps_to_zero_through_eight() {
        let mut slider = SliderPrompt::new("Intelligence?", 4, '1', '9');
        for _ in 0..10 {
            slider.handle_key(KeyCode::Right);
        }
        assert_eq!(slider.value, 8);
        for _ in 0..10 {
            slider.handle_key(KeyCode::Left);
        }
        assert_eq!(slider.value, 0);
        slider.handle_key(KeyCode::Char('5'));
        assert_eq!(slider.value, 4);
    }

    #[test]
    fn slider_preserves_an_initial_value_above_eight() {
        let mut slider = SliderPrompt::new("Starting time", 12, '1', '9');
        assert_eq!(slider.value, 12);
        assert_eq!(slider.handle_key(KeyCode::Enter), PromptOutcome::Accepted);
        assert_eq!(slider.value, 12);
        slider.handle_key(KeyCode::Left);
        assert_eq!(slider.value, 12);
        slider.handle_key(KeyCode::Char('9'));
        assert_eq!(slider.value, 8);
    }

    #[test]
    fn choice_and_direction_use_arrow_keys() {
        let mut choice = ChoicePrompt::new("Firing type?", ["Bullets", "Stars"], 0);
        choice.handle_key(KeyCode::Right);
        assert_eq!(choice.selected, 1);
        assert_eq!(choice.handle_key(KeyCode::Enter), PromptOutcome::Accepted);

        let mut direction = DirectionPrompt::new("Direction?", 0, -1);
        assert_eq!(direction.delta(), (0, -1));
        direction.handle_key(KeyCode::Right);
        assert_eq!(direction.delta(), (0, 1));
        direction.handle_key(KeyCode::Right);
        assert_eq!(direction.delta(), (-1, 0));
        direction.handle_key(KeyCode::Right);
        assert_eq!(direction.delta(), (1, 0));
    }

    // The sidebar stat prompts take their values by `var`
    // and exit on Esc without restoring the original
    // (`SRC/GAME.PAS:427-456`, `458-499`, `501-540`, `542-557`).
    #[test]
    fn sidebar_prompts_keep_the_changed_value_on_escape() {
        let mut slider = SliderPrompt::new("Intelligence?", 4, '1', '9');
        slider.handle_key(KeyCode::Right);
        assert_eq!(slider.handle_key(KeyCode::Esc), PromptOutcome::Cancelled);
        assert_eq!(slider.value, 5);

        let mut direction = DirectionPrompt::new("Direction?", 0, -1);
        direction.handle_key(KeyCode::Right);
        assert_eq!(direction.handle_key(KeyCode::Esc), PromptOutcome::Cancelled);
        assert_eq!(direction.delta(), (0, 1));

        let mut choice = ChoicePrompt::new("Firing type?", ["Bullets", "Stars"], 0);
        choice.handle_key(KeyCode::Right);
        assert_eq!(choice.handle_key(KeyCode::Esc), PromptOutcome::Cancelled);
        assert_eq!(choice.selected, 1);

        let mut character = CharacterPrompt::new("Character?", 250);
        character.handle_key(KeyCode::Right);
        assert_eq!(character.handle_key(KeyCode::Esc), PromptOutcome::Cancelled);
        assert_eq!(character.value, 251);
    }

    // Reference `SidebarPromptChoice`/`SidebarPromptDirection`
    // move only on `InputDeltaX`; Up/Down set `InputDeltaY` and do nothing
    // (`SRC/GAME.PAS:501-557`, `SRC/INPUT.PAS:217-233`).
    #[test]
    fn choice_and_direction_prompts_ignore_up_and_down_in_dos() {
        let mut choice = ChoicePrompt::new("Firing type?", ["Bullets", "Stars"], 1);
        choice.handle_key(KeyCode::Up);
        assert_eq!(choice.selected, 1);
        choice.handle_key(KeyCode::Down);
        assert_eq!(choice.selected, 1);

        let mut direction = DirectionPrompt::new("Direction?", 1, 0);
        direction.handle_key(KeyCode::Up);
        assert_eq!(direction.delta(), (1, 0));
        direction.handle_key(KeyCode::Down);
        assert_eq!(direction.delta(), (1, 0));
    }

    // Reference `InputUpdate` maps keypad '4'/'6' to
    // `InputDeltaX` -1/+1 (`SRC/INPUT.PAS:217-233`).
    #[test]
    fn choice_and_direction_prompts_move_on_keypad_four_and_six_in_dos() {
        let mut choice = ChoicePrompt::new("Firing type?", ["Bullets", "Stars"], 1);
        choice.handle_key(KeyCode::Char('4'));
        assert_eq!(choice.selected, 0);
        choice.handle_key(KeyCode::Char('6'));
        assert_eq!(choice.selected, 1);

        let mut direction = DirectionPrompt::new("Direction?", 1, 0);
        direction.handle_key(KeyCode::Char('4'));
        assert_eq!(direction.delta(), (-1, 0));
        direction.handle_key(KeyCode::Char('6'));
        assert_eq!(direction.delta(), (1, 0));
    }

    // Reference: `SidebarPromptSlider` treats keypad `4`/`6` as the digit keys
    // (direct value), while `SidebarPromptCharacter` moves on `InputDeltaX`
    // (`SRC/GAME.PAS:447-453`, `485-494`).
    #[test]
    fn slider_and_character_prompts_follow_keypad_in_dos() {
        let mut slider = SliderPrompt::new("Intelligence?", 4, '1', '9');
        slider.handle_key(KeyCode::Char('4'));
        assert_eq!(slider.value, 3);
        slider.handle_key(KeyCode::Char('6'));
        assert_eq!(slider.value, 5);
        slider.handle_key(KeyCode::Up);
        assert_eq!(slider.value, 5);
        slider.handle_key(KeyCode::Char('2'));
        assert_eq!(slider.value, 1);

        let mut character = CharacterPrompt::new("Character?", 250);
        character.handle_key(KeyCode::Char('4'));
        assert_eq!(character.value, 249);
        character.handle_key(KeyCode::Char('6'));
        assert_eq!(character.value, 250);
        character.handle_key(KeyCode::Down);
        assert_eq!(character.value, 250);
        character.handle_key(KeyCode::Char('8'));
        assert_eq!(character.value, 250);
    }

    #[test]
    fn character_prompt_wraps_and_tab_jumps_nine() {
        let mut prompt = CharacterPrompt::new("Character?", 250);
        prompt.handle_key(KeyCode::Right);
        assert_eq!(prompt.value, 251);
        prompt.handle_key(KeyCode::Tab);
        assert_eq!(prompt.value, 4);
        prompt.handle_key(KeyCode::Left);
        assert_eq!(prompt.value, 3);
    }
}
