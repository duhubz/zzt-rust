//! ZZT 3.2 element metadata needed by the engine runtime and renderer.
//!
//! Derived from `InitElementDefs` in
//! `reference/reconstruction-of-zzt/SRC/ELEMENTS.PAS` and the element
//! constants in `GAMEVARS.PAS`.

pub const MAX_ELEMENT: u8 = 53;

pub const E_EMPTY: u8 = 0;
pub const E_BOARD_EDGE: u8 = 1;
pub const E_MESSAGE_TIMER: u8 = 2;
pub const E_MONITOR: u8 = 3;
pub const E_PLAYER: u8 = 4;
pub const E_AMMO: u8 = 5;
pub const E_TORCH: u8 = 6;
pub const E_GEM: u8 = 7;
pub const E_KEY: u8 = 8;
pub const E_DOOR: u8 = 9;
pub const E_SCROLL: u8 = 10;
pub const E_PASSAGE: u8 = 11;
pub const E_DUPLICATOR: u8 = 12;
pub const E_BOMB: u8 = 13;
pub const E_ENERGIZER: u8 = 14;
pub const E_STAR: u8 = 15;
pub const E_CONVEYOR_CW: u8 = 16;
pub const E_CONVEYOR_CCW: u8 = 17;
pub const E_BULLET: u8 = 18;
pub const E_WATER: u8 = 19;
pub const E_FOREST: u8 = 20;
pub const E_SOLID: u8 = 21;
pub const E_NORMAL: u8 = 22;
pub const E_BREAKABLE: u8 = 23;
pub const E_BOULDER: u8 = 24;
pub const E_SLIDER_NS: u8 = 25;
pub const E_SLIDER_EW: u8 = 26;
pub const E_FAKE: u8 = 27;
pub const E_INVISIBLE: u8 = 28;
pub const E_BLINK_WALL: u8 = 29;
pub const E_TRANSPORTER: u8 = 30;
pub const E_LINE: u8 = 31;
pub const E_RICOCHET: u8 = 32;
pub const E_BLINK_RAY_EW: u8 = 33;
pub const E_BEAR: u8 = 34;
pub const E_RUFFIAN: u8 = 35;
pub const E_OBJECT: u8 = 36;
pub const E_SLIME: u8 = 37;
pub const E_SHARK: u8 = 38;
pub const E_SPINNING_GUN: u8 = 39;
pub const E_PUSHER: u8 = 40;
pub const E_LION: u8 = 41;
pub const E_TIGER: u8 = 42;
pub const E_BLINK_RAY_NS: u8 = 43;
pub const E_CENTIPEDE_HEAD: u8 = 44;
pub const E_CENTIPEDE_SEGMENT: u8 = 45;
pub const E_TEXT_MIN: u8 = 47;
pub const E_TEXT_BLUE: u8 = 47;
pub const E_TEXT_GREEN: u8 = 48;
pub const E_TEXT_CYAN: u8 = 49;
pub const E_TEXT_RED: u8 = 50;
pub const E_TEXT_PURPLE: u8 = 51;
pub const E_TEXT_YELLOW: u8 = 52;
pub const E_TEXT_WHITE: u8 = 53;

/// Default color sentinel meaning the editor/player chooses a color.
pub const COLOR_CHOICE_ON_BLACK: u8 = 0xFF;
/// Default color sentinel meaning white foreground on a chosen background.
pub const COLOR_WHITE_ON_CHOICE: u8 = 0xFE;
/// Colors at or above this value are sentinels rather than concrete colors
/// (`COLOR_SPECIAL_MIN`, `SRC/GAMEVARS.PAS:278`).
pub const COLOR_SPECIAL_MIN: u8 = 0xF0;

/// A subset of `TElementDef` covering behavior and rendering fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElementDef {
    pub character: u8,
    pub color: u8,
    pub destructible: bool,
    pub pushable: bool,
    pub visible_in_dark: bool,
    pub placeable_on_top: bool,
    pub walkable: bool,
    pub cycle: i16,
    pub score_value: i16,
}

impl Default for ElementDef {
    fn default() -> Self {
        Self {
            character: b' ',
            color: COLOR_CHOICE_ON_BLACK,
            destructible: false,
            pushable: false,
            visible_in_dark: false,
            placeable_on_top: false,
            walkable: false,
            cycle: -1,
            score_value: 0,
        }
    }
}

/// Returns the reference metadata for an element ID.
pub fn element_def(element: u8) -> ElementDef {
    let mut def = ElementDef::default();
    match element {
        E_EMPTY => {
            def.character = b' ';
            def.color = 0x70;
            def.pushable = true;
            def.walkable = true;
        }
        E_MONITOR => {
            def.color = 0x07;
            def.cycle = 1;
        }
        E_PLAYER => {
            def.character = 2;
            def.color = 0x1F;
            def.destructible = true;
            def.pushable = true;
            def.visible_in_dark = true;
            def.cycle = 1;
        }
        E_AMMO => {
            def.character = 132;
            def.color = 0x03;
            def.pushable = true;
        }
        E_TORCH => {
            def.character = 157;
            def.color = 0x06;
            def.visible_in_dark = true;
        }
        E_GEM => {
            def.character = 4;
            def.pushable = true;
            def.destructible = true;
        }
        E_KEY => {
            def.character = 12;
            def.pushable = true;
        }
        E_DOOR => {
            def.character = 10;
            def.color = COLOR_WHITE_ON_CHOICE;
        }
        E_SCROLL => {
            def.character = 232;
            def.color = 0x0F;
            def.pushable = true;
            def.cycle = 1;
        }
        E_PASSAGE => {
            def.character = 240;
            def.color = COLOR_WHITE_ON_CHOICE;
            def.cycle = 0;
            def.visible_in_dark = true;
        }
        E_DUPLICATOR => {
            def.character = 250;
            def.color = 0x0F;
            def.cycle = 2;
        }
        E_BOMB => {
            def.character = 11;
            def.pushable = true;
            def.cycle = 6;
        }
        E_ENERGIZER => {
            def.character = 127;
            def.color = 0x05;
        }
        E_STAR => {
            def.character = b'S';
            def.color = 0x0F;
            def.cycle = 1;
        }
        E_CONVEYOR_CW => {
            def.character = b'/';
            def.cycle = 3;
        }
        E_CONVEYOR_CCW => {
            def.character = b'\\';
            def.cycle = 2;
        }
        E_BULLET => {
            def.character = 248;
            def.color = 0x0F;
            def.destructible = true;
            def.cycle = 1;
        }
        E_WATER => {
            def.character = 176;
            def.color = 0xF9;
            def.placeable_on_top = true;
        }
        E_FOREST => {
            def.character = 176;
            def.color = 0x20;
        }
        E_SOLID => {
            def.character = 219;
        }
        E_NORMAL => {
            def.character = 178;
        }
        E_BREAKABLE => {
            def.character = 177;
        }
        E_BOULDER => {
            def.character = 254;
            def.pushable = true;
        }
        E_SLIDER_NS => {
            def.character = 18;
        }
        E_SLIDER_EW => {
            def.character = 29;
        }
        E_FAKE => {
            def.character = 178;
            def.placeable_on_top = true;
            def.walkable = true;
        }
        E_INVISIBLE => {}
        E_BLINK_WALL => {
            def.character = 206;
            def.cycle = 1;
        }
        E_TRANSPORTER => {
            def.character = 197;
            def.cycle = 2;
        }
        E_LINE => {
            def.character = 206;
        }
        E_RICOCHET => {
            def.character = b'*';
            def.color = 0x0A;
        }
        E_BLINK_RAY_EW => {
            def.character = 205;
        }
        E_BEAR => {
            def.character = 153;
            def.color = 0x06;
            def.destructible = true;
            def.pushable = true;
            def.cycle = 3;
            def.score_value = 1;
        }
        E_RUFFIAN => {
            def.character = 5;
            def.color = 0x0D;
            def.destructible = true;
            def.pushable = true;
            def.cycle = 1;
            def.score_value = 2;
        }
        E_OBJECT => {
            def.character = 2;
            def.cycle = 3;
        }
        E_SLIME => {
            def.character = b'*';
            def.cycle = 3;
        }
        E_SHARK => {
            def.character = b'^';
            def.color = 0x07;
            def.cycle = 3;
        }
        E_SPINNING_GUN => {
            def.character = 24;
            def.cycle = 2;
        }
        E_PUSHER => {
            def.character = 16;
            def.cycle = 4;
        }
        E_LION => {
            def.character = 234;
            def.color = 0x0C;
            def.destructible = true;
            def.pushable = true;
            def.cycle = 2;
            def.score_value = 1;
        }
        E_TIGER => {
            def.character = 227;
            def.color = 0x0B;
            def.destructible = true;
            def.pushable = true;
            def.cycle = 2;
            def.score_value = 2;
        }
        E_BLINK_RAY_NS => {
            def.character = 186;
        }
        E_CENTIPEDE_HEAD => {
            def.character = 233;
            def.destructible = true;
            def.cycle = 2;
            def.score_value = 1;
        }
        E_CENTIPEDE_SEGMENT => {
            def.character = b'O';
            def.destructible = true;
            def.cycle = 2;
            def.score_value = 3;
        }
        _ => {}
    }
    def
}

pub fn is_walkable(element: u8) -> bool {
    element_def(element).walkable
}

pub fn is_destructible(element: u8) -> bool {
    element_def(element).destructible
}

pub fn is_visible_in_dark(element: u8) -> bool {
    element_def(element).visible_in_dark
}

pub fn is_placeable_on_top(element: u8) -> bool {
    element_def(element).placeable_on_top
}

pub fn element_cycle(element: u8) -> i16 {
    element_def(element).cycle
}

pub fn score_value(element: u8) -> i16 {
    element_def(element).score_value
}

/// Mirrors `GetColorForTileMatch` (`SRC/OOP.PAS:377-385`).
pub fn color_for_tile_match(element: u8, color: u8) -> u8 {
    let def_color = element_def(element).color;
    if def_color < COLOR_SPECIAL_MIN {
        def_color & 0x07
    } else if def_color == COLOR_WHITE_ON_CHOICE {
        ((color >> 4) & 0x0F) + 8
    } else {
        color & 0x0F
    }
}

/// Mirrors the color selection in `OopPlaceTile` (`SRC/OOP.PAS:407-440`).
pub fn oop_place_tile_color(element: u8, color: u8, under_color: u8) -> u8 {
    let def_color = element_def(element).color;
    if def_color < COLOR_SPECIAL_MIN {
        def_color
    } else {
        let mut color = color;
        if color == 0 {
            color = under_color;
        }
        if color == 0 {
            color = 0x0F;
        }
        if def_color == COLOR_WHITE_ON_CHOICE {
            color = color.wrapping_sub(8).wrapping_mul(0x10).wrapping_add(0x0F);
        }
        color
    }
}

pub fn is_damaging(element: u8) -> bool {
    matches!(
        element,
        E_STAR
            | E_BULLET
            | E_BEAR
            | E_RUFFIAN
            | E_LION
            | E_TIGER
            | E_CENTIPEDE_HEAD
            | E_CENTIPEDE_SEGMENT
    )
}

pub fn is_pushable(element: u8, delta_x: i16, delta_y: i16) -> bool {
    (element == E_SLIDER_NS && delta_x == 0)
        || (element == E_SLIDER_EW && delta_y == 0)
        || element_def(element).pushable
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walkability_matches_reference_defaults() {
        assert!(is_walkable(E_EMPTY));
        assert!(!is_walkable(E_PLAYER));
        assert!(is_walkable(E_FAKE));
        assert!(!is_walkable(E_OBJECT));
        assert!(!is_walkable(E_SOLID));
    }

    #[test]
    fn sliders_only_push_along_their_axis() {
        assert!(is_pushable(E_SLIDER_NS, 0, 1));
        assert!(!is_pushable(E_SLIDER_NS, 1, 0));
        assert!(is_pushable(E_SLIDER_EW, 1, 0));
        assert!(!is_pushable(E_SLIDER_EW, 0, 1));
        assert!(is_pushable(E_BOULDER, 1, 0));
    }

    #[test]
    fn damaging_elements_match_reference_touch_procs() {
        for element in [
            E_STAR,
            E_BULLET,
            E_BEAR,
            E_RUFFIAN,
            E_LION,
            E_TIGER,
            E_CENTIPEDE_HEAD,
            E_CENTIPEDE_SEGMENT,
        ] {
            assert!(is_damaging(element));
        }
        assert!(!is_damaging(E_SLIME));
        assert!(!is_damaging(E_OBJECT));
    }

    #[test]
    fn metadata_covers_cycle_score_and_destructibility() {
        assert_eq!(element_cycle(E_BEAR), 3);
        assert_eq!(element_cycle(E_TIGER), 2);
        assert_eq!(element_cycle(E_PASSAGE), 0);
        assert_eq!(element_cycle(E_BOULDER), -1);
        assert_eq!(score_value(E_BEAR), 1);
        assert_eq!(score_value(E_TIGER), 2);
        assert_eq!(score_value(E_CENTIPEDE_SEGMENT), 3);
        assert!(is_destructible(E_BULLET));
        assert!(!is_destructible(E_SLIME));
        assert!(!is_destructible(E_BREAKABLE));
        assert!(is_visible_in_dark(E_TORCH));
        assert!(is_placeable_on_top(E_WATER));
        assert_eq!(element_def(E_SPINNING_GUN).character, 24);
    }

    // `GetColorForTileMatch` (`SRC/OOP.PAS:377-385`).
    #[test]
    fn tile_match_colors_follow_element_defaults() {
        // Concrete defaults use the low three bits.
        assert_eq!(color_for_tile_match(E_LION, 0x0C), 4);
        assert_eq!(color_for_tile_match(E_BULLET, 0x0F), 7);
        // `COLOR_WHITE_ON_CHOICE` maps the background nibble to 8..=15.
        assert_eq!(color_for_tile_match(E_PASSAGE, 0x1F), 9);
        assert_eq!(color_for_tile_match(E_DOOR, 0x4F), 12);
        // Choice-on-black keeps the foreground nibble.
        assert_eq!(color_for_tile_match(E_SOLID, 0x2E), 0x0E);
        assert_eq!(color_for_tile_match(E_GEM, 0x0A), 0x0A);
        // Special-but-not-white-on-choice keeps the foreground nibble.
        assert_eq!(color_for_tile_match(E_WATER, 0xF9), 9);
    }

    // `OopParseTile` only accepts names from `ElementDefs[0..MAX_ELEMENT]`
    // (`SRC/OOP.PAS:350-375`), so a target element above 53 cannot be expressed
    // through `#IF ANY`/`#CHANGE`; `GetColorForTileMatch` therefore never sees
    // an out-of-range text ID in normal OOP. The helper still keeps the safe
    // choice-on-black fallback (`COLOR_CHOICE_ON_BLACK`) for direct callers.
    #[test]
    fn out_of_range_text_ids_use_the_safe_choice_color_fallback() {
        assert_eq!(color_for_tile_match(54, 0x0C), 0x0C);
        assert_eq!(color_for_tile_match(246, 0x2A), 0x0A);
    }

    // `OopPlaceTile` (`SRC/OOP.PAS:407-440`).
    #[test]
    fn oop_place_tile_uses_element_default_below_special_min() {
        assert_eq!(oop_place_tile_color(E_EMPTY, 0x1E, 0x2F), 0x70);
        assert_eq!(oop_place_tile_color(E_LION, 0, 0x1E), 0x0C);
        assert_eq!(oop_place_tile_color(E_BULLET, 0, 0x1E), 0x0F);
    }

    #[test]
    fn oop_place_tile_falls_back_for_choice_elements() {
        // Choice-on-black uses the supplied color, then the under tile, then
        // `$0F`.
        assert_eq!(oop_place_tile_color(E_SOLID, 0x2E, 0x1F), 0x2E);
        assert_eq!(oop_place_tile_color(E_SOLID, 0, 0x2F), 0x2F);
        assert_eq!(oop_place_tile_color(E_SOLID, 0, 0), 0x0F);
        // A special-but-not-white-on-choice element keeps the fallback color.
        assert_eq!(oop_place_tile_color(E_WATER, 0, 0x1F), 0x1F);
        // White-on-choice transforms a normal color to background + `$0F`.
        assert_eq!(oop_place_tile_color(E_PASSAGE, 9, 0), 0x1F);
        assert_eq!(oop_place_tile_color(E_DOOR, 10, 0), 0x2F);
        assert_eq!(oop_place_tile_color(E_PASSAGE, 0, 0), 0x7F);
        // The reference computes in a byte-sized expression.
        assert_eq!(oop_place_tile_color(E_PASSAGE, 1, 0), 0x9F);
    }
}
