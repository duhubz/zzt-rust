//! Editor-only element metadata.
//!
//! Derived from `InitElementDefs` and `InitElementsEditor` in
//! `reference/reconstruction-of-zzt/SRC/ELEMENTS.PAS`. Gameplay metadata
//! (character, color, cycle, score, flags) stays in [`crate::engine::elements`];
//! this table only carries the fields the editor menus and stat prompts use.

use crate::engine::MAX_ELEMENT;

pub const CATEGORY_ITEM: u8 = 1;
pub const CATEGORY_CREATURE: u8 = 2;
pub const CATEGORY_TERRAIN: u8 = 3;

/// Default color sentinel meaning the editor chooses foreground and background.
pub const COLOR_CHOICE_ON_CHOICE: u8 = 0xFD;

pub const EDITOR_PATTERN_COUNT: usize = 5;
pub const EDITOR_PATTERNS: [u8; EDITOR_PATTERN_COUNT] = [21, 22, 23, 0, 31];

/// The editor fields of `TElementDef` (`SRC/GAMEVARS.PAS:55-79`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EditorElementDef {
    pub category: u8,
    pub shortcut: u8,
    pub name: &'static str,
    pub category_name: &'static str,
    pub param1_name: &'static str,
    pub param2_name: &'static str,
    pub param_bullet_type_name: &'static str,
    pub param_board_name: &'static str,
    pub param_dir_name: &'static str,
    pub param_text_name: &'static str,
}

/// Returns the glyph the editor draws for an element. `InitElementsEditor`
/// overrides the Invisible element's character to CP437 #176
/// (`SRC/ELEMENTS.PAS:1952-1958`); every other element uses the gameplay
/// `Character`.
pub(crate) fn editor_element_character(element: u8) -> u8 {
    if element == crate::engine::E_INVISIBLE {
        176
    } else {
        crate::engine::element_def(element).character
    }
}

/// Returns the editor metadata for an element ID.
///
/// Reference: `SRC/ELEMENTS.PAS:1518-1950` `InitElementDefs`.
pub fn editor_element_def(element: u8) -> EditorElementDef {
    let mut def = EditorElementDef::default();
    match element {
        0 => {
            def.name = "Empty";
        }
        3 => {
            def.name = "Monitor";
        }
        4 => {
            def.category = CATEGORY_ITEM;
            def.shortcut = b'Z';
            def.name = "Player";
            def.category_name = "Items:";
        }
        5 => {
            def.category = CATEGORY_ITEM;
            def.shortcut = b'A';
            def.name = "Ammo";
        }
        6 => {
            def.category = CATEGORY_ITEM;
            def.shortcut = b'T';
            def.name = "Torch";
        }
        7 => {
            def.category = CATEGORY_ITEM;
            def.shortcut = b'G';
            def.name = "Gem";
        }
        8 => {
            def.category = CATEGORY_ITEM;
            def.shortcut = b'K';
            def.name = "Key";
        }
        9 => {
            def.category = CATEGORY_ITEM;
            def.shortcut = b'D';
            def.name = "Door";
        }
        10 => {
            def.category = CATEGORY_ITEM;
            def.shortcut = b'S';
            def.name = "Scroll";
            def.param_text_name = "Edit text of scroll";
        }
        11 => {
            def.category = CATEGORY_ITEM;
            def.shortcut = b'P';
            def.name = "Passage";
            def.param_board_name = "Room thru passage?";
        }
        12 => {
            def.category = CATEGORY_ITEM;
            def.shortcut = b'U';
            def.name = "Duplicator";
            def.param2_name = "Duplication rate?;SF";
            def.param_dir_name = "Source direction?";
        }
        13 => {
            def.category = CATEGORY_ITEM;
            def.shortcut = b'B';
            def.name = "Bomb";
        }
        14 => {
            def.category = CATEGORY_ITEM;
            def.shortcut = b'E';
            def.name = "Energizer";
        }
        15 => {
            def.name = "Star";
        }
        16 => {
            def.category = CATEGORY_ITEM;
            def.shortcut = b'1';
            def.name = "Clockwise";
            def.category_name = "Conveyors:";
        }
        17 => {
            def.category = CATEGORY_ITEM;
            def.shortcut = b'2';
            def.name = "Counter";
        }
        18 => {
            def.name = "Bullet";
        }
        19 => {
            def.category = CATEGORY_TERRAIN;
            def.shortcut = b'W';
            def.name = "Water";
            def.category_name = "Terrains:";
        }
        20 => {
            def.category = CATEGORY_TERRAIN;
            def.shortcut = b'F';
            def.name = "Forest";
        }
        21 => {
            def.category = CATEGORY_TERRAIN;
            def.shortcut = b'S';
            def.name = "Solid";
            def.category_name = "Walls:";
        }
        22 => {
            def.category = CATEGORY_TERRAIN;
            def.shortcut = b'N';
            def.name = "Normal";
        }
        23 => {
            def.category = CATEGORY_TERRAIN;
            def.shortcut = b'B';
            def.name = "Breakable";
        }
        24 => {
            def.category = CATEGORY_TERRAIN;
            def.shortcut = b'O';
            def.name = "Boulder";
        }
        25 => {
            def.category = CATEGORY_TERRAIN;
            def.shortcut = b'1';
            def.name = "Slider (NS)";
        }
        26 => {
            def.category = CATEGORY_TERRAIN;
            def.shortcut = b'2';
            def.name = "Slider (EW)";
        }
        27 => {
            def.category = CATEGORY_TERRAIN;
            def.shortcut = b'A';
            def.name = "Fake";
        }
        28 => {
            def.category = CATEGORY_TERRAIN;
            def.shortcut = b'I';
            def.name = "Invisible";
        }
        29 => {
            def.category = CATEGORY_TERRAIN;
            def.shortcut = b'L';
            def.name = "Blink wall";
            def.param1_name = "Starting time";
            def.param2_name = "Period";
            def.param_dir_name = "Wall direction";
        }
        30 => {
            def.category = CATEGORY_TERRAIN;
            def.shortcut = b'T';
            def.name = "Transporter";
            def.param_dir_name = "Direction?";
        }
        31 => {
            def.name = "Line";
        }
        32 => {
            def.category = CATEGORY_TERRAIN;
            def.shortcut = b'R';
            def.name = "Ricochet";
        }
        34 => {
            def.category = CATEGORY_CREATURE;
            def.shortcut = b'B';
            def.name = "Bear";
            def.category_name = "Creatures:";
            def.param1_name = "Sensitivity?";
        }
        35 => {
            def.category = CATEGORY_CREATURE;
            def.shortcut = b'R';
            def.name = "Ruffian";
            def.param1_name = "Intelligence?";
            def.param2_name = "Resting time?";
        }
        36 => {
            def.category = CATEGORY_CREATURE;
            def.shortcut = b'O';
            def.name = "Object";
            def.param1_name = "Character?";
            def.param_text_name = "Edit Program";
        }
        37 => {
            def.category = CATEGORY_CREATURE;
            def.shortcut = b'V';
            def.name = "Slime";
            def.param2_name = "Movement speed?;FS";
        }
        38 => {
            def.category = CATEGORY_CREATURE;
            def.shortcut = b'Y';
            def.name = "Shark";
            def.param1_name = "Intelligence?";
        }
        39 => {
            def.category = CATEGORY_CREATURE;
            def.shortcut = b'G';
            def.name = "Spinning gun";
            def.param1_name = "Intelligence?";
            def.param2_name = "Firing rate?";
            def.param_bullet_type_name = "Firing type?";
        }
        40 => {
            def.category = CATEGORY_CREATURE;
            def.shortcut = b'P';
            def.name = "Pusher";
            def.param_dir_name = "Push direction?";
        }
        41 => {
            def.category = CATEGORY_CREATURE;
            def.shortcut = b'L';
            def.name = "Lion";
            def.category_name = "Beasts:";
            def.param1_name = "Intelligence?";
        }
        42 => {
            def.category = CATEGORY_CREATURE;
            def.shortcut = b'T';
            def.name = "Tiger";
            def.param1_name = "Intelligence?";
            def.param2_name = "Firing rate?";
            def.param_bullet_type_name = "Firing type?";
        }
        44 => {
            def.category = CATEGORY_CREATURE;
            def.shortcut = b'H';
            def.name = "Head";
            def.category_name = "Centipedes";
            def.param1_name = "Intelligence?";
            def.param2_name = "Deviance?";
        }
        45 => {
            def.category = CATEGORY_CREATURE;
            def.shortcut = b'S';
            def.name = "Segment";
        }
        _ => {}
    }
    def
}

/// Returns the last non-empty category heading at or before `element`, matching
/// the scan in `EditorEditStat` (`SRC/EDITOR.PAS:503-510`).
pub fn category_heading(element: u8) -> &'static str {
    let category = editor_element_def(element).category;
    let mut heading = "";
    for current in 0..=element.min(MAX_ELEMENT) {
        let def = editor_element_def(current);
        if def.category == category && !def.category_name.is_empty() {
            heading = def.category_name;
        }
    }
    heading
}

/// Editor color for a menu glyph (`SRC/EDITOR.PAS:828-837`).
pub fn menu_color(element: u8, cursor_color: u8) -> u8 {
    let color = crate::engine::element_def(element).color;
    if color == crate::engine::COLOR_CHOICE_ON_BLACK {
        (cursor_color % 0x10) + 0x10
    } else if color == crate::engine::COLOR_WHITE_ON_CHOICE {
        (cursor_color * 0x10) - 0x71
    } else if color == COLOR_CHOICE_ON_CHOICE {
        ((cursor_color - 8) * 0x11) + 8
    } else if (color & 0x70) == 0 {
        (color % 0x10) + 0x10
    } else {
        color
    }
}

/// Editor color used when placing an element (`SRC/EDITOR.PAS:852-859`).
pub fn placement_color(element: u8, cursor_color: u8) -> u8 {
    let color = crate::engine::element_def(element).color;
    if color == crate::engine::COLOR_CHOICE_ON_BLACK {
        cursor_color
    } else if color == crate::engine::COLOR_WHITE_ON_CHOICE {
        (cursor_color * 0x10) - 0x71
    } else if color == COLOR_CHOICE_ON_CHOICE {
        ((cursor_color - 8) * 0x11) + 8
    } else {
        color
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: SRC/ELEMENTS.PAS:1518-1950 InitElementDefs editor fields.
    #[test]
    fn editor_metadata_matches_reference_categories_and_shortcuts() {
        let player = editor_element_def(4);
        assert_eq!(player.category, CATEGORY_ITEM);
        assert_eq!(player.shortcut, b'Z');
        assert_eq!(player.name, "Player");
        assert_eq!(player.category_name, "Items:");

        let bear = editor_element_def(34);
        assert_eq!(bear.category, CATEGORY_CREATURE);
        assert_eq!(bear.shortcut, b'B');
        assert_eq!(bear.name, "Bear");
        assert_eq!(bear.category_name, "Creatures:");
        assert_eq!(bear.param1_name, "Sensitivity?");

        let water = editor_element_def(19);
        assert_eq!(water.category, CATEGORY_TERRAIN);
        assert_eq!(water.shortcut, b'W');
        assert_eq!(water.name, "Water");
        assert_eq!(water.category_name, "Terrains:");

        let solid = editor_element_def(21);
        assert_eq!(solid.name, "Solid");
        assert_eq!(solid.category_name, "Walls:");

        assert_eq!(editor_element_def(3).name, "Monitor");
        assert_eq!(editor_element_def(15).name, "Star");
        assert_eq!(editor_element_def(18).name, "Bullet");
        assert_eq!(editor_element_def(31).name, "Line");
    }

    #[test]
    fn editor_metadata_carries_parameter_names() {
        let object = editor_element_def(36);
        assert_eq!(object.param1_name, "Character?");
        assert_eq!(object.param_text_name, "Edit Program");

        let tiger = editor_element_def(42);
        assert_eq!(tiger.param1_name, "Intelligence?");
        assert_eq!(tiger.param2_name, "Firing rate?");
        assert_eq!(tiger.param_bullet_type_name, "Firing type?");

        let transporter = editor_element_def(30);
        assert_eq!(transporter.param_dir_name, "Direction?");

        let passage = editor_element_def(11);
        assert_eq!(passage.param_board_name, "Room thru passage?");

        let duplicator = editor_element_def(12);
        assert_eq!(duplicator.param2_name, "Duplication rate?;SF");
        assert_eq!(duplicator.param_dir_name, "Source direction?");
    }

    #[test]
    fn category_heading_matches_editor_scan() {
        assert_eq!(category_heading(5), "Items:");
        assert_eq!(category_heading(16), "Conveyors:");
        assert_eq!(category_heading(22), "Walls:");
        assert_eq!(category_heading(42), "Beasts:");
        assert_eq!(category_heading(45), "Centipedes");
        assert_eq!(category_heading(0), "");
    }

    // Reference: SRC/EDITOR.PAS:828-859 color-selection rules.
    #[test]
    fn color_selection_rules_match_reference() {
        assert_eq!(menu_color(4, 0x0E), 0x1F);
        assert_eq!(placement_color(4, 0x0E), 0x1F);
        assert_eq!(menu_color(9, 0x0E), 0x6F);
        assert_eq!(placement_color(9, 0x0E), 0x6F);
        assert_eq!(menu_color(5, 0x0E), 0x13);
        assert_eq!(placement_color(5, 0x0E), 0x03);
        assert_eq!(menu_color(21, 0x0E), 0x1E);
        assert_eq!(placement_color(21, 0x0E), 0x0E);
    }
}
