use super::tokenizer::identifier_word;
use crate::cp437::raw_string;

/// One parsed line in a ZZT-OOP program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Statement {
    Label(String),
    Comment(String),
    ObjectName(String),
    Command(String),
    Move { try_move: bool, direction: String },
    Text(String),
    Hyperlink { message: String, text: String },
    Blank,
}

/// A label and its byte offset in the program source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub name: String,
    pub offset: usize,
    pub enabled: bool,
}

/// The parsed shape of a ZZT-OOP program.
///
/// Execution still walks the raw `source` bytes so that label lookup, `#ZAP`
/// and `#RESTORE` match `OopFindString` in `SRC/OOP.PAS`. The parsed
/// statements and labels are exposed for inspection and tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub source: Vec<u8>,
    pub object_name: Option<String>,
    pub labels: Vec<Label>,
    pub statements: Vec<Statement>,
}

impl Program {
    pub fn parse(source: &[u8]) -> Self {
        let mut statements = Vec::new();
        let mut labels = Vec::new();
        let mut object_name = None;
        let mut offset = 0usize;
        let mut first_line = true;

        while offset < source.len() {
            let mut end = offset;
            while end < source.len() && source[end] != b'\r' && source[end] != 0 {
                end += 1;
            }
            let line = &source[offset..end];
            let statement = if line.is_empty() {
                Statement::Blank
            } else {
                match line[0] {
                    b':' => {
                        let name = identifier_word(&raw_string(&line[1..]));
                        if !name.is_empty() {
                            labels.push(Label {
                                name: name.clone(),
                                offset,
                                enabled: true,
                            });
                        }
                        Statement::Label(name)
                    }
                    b'\'' => Statement::Comment(raw_string(&line[1..])),
                    b'@' => {
                        // Reference `OopExecute` reads the `@` line raw with
                        // `OopReadLineToEnd` (`SRC/OOP.PAS:831-841`), so leading
                        // and trailing spaces are part of the title.
                        let name = raw_string(&line[1..]);
                        if first_line && object_name.is_none() {
                            object_name = Some(name.clone());
                        }
                        Statement::ObjectName(name)
                    }
                    b'/' => Statement::Move {
                        try_move: false,
                        direction: raw_string(&line[1..]).trim().to_string(),
                    },
                    b'?' => Statement::Move {
                        try_move: true,
                        direction: raw_string(&line[1..]).trim().to_string(),
                    },
                    b'#' => Statement::Command(raw_string(&line[1..]).trim().to_string()),
                    b'!' => {
                        let rest = raw_string(&line[1..]);
                        if let Some((message, text)) = rest.split_once(';') {
                            Statement::Hyperlink {
                                message: message.to_string(),
                                text: text.to_string(),
                            }
                        } else {
                            Statement::Text(raw_string(line))
                        }
                    }
                    _ => Statement::Text(raw_string(line)),
                }
            };
            statements.push(statement);
            offset = if end < source.len() { end + 1 } else { end };
            first_line = false;
        }

        Self {
            source: source.to_vec(),
            object_name,
            labels,
            statements,
        }
    }

    pub fn from_text(text: &str) -> Self {
        Self::parse(text.as_bytes())
    }

    pub fn label(&self, name: &str) -> Option<&Label> {
        let name = identifier_word(name);
        self.labels.iter().find(|label| label.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_object_name_labels_comments_commands_and_text() {
        let program = Program::from_text(
            "@Guard\r\
             'a comment\r\
             :TOUCH\r\
             #SET MET\r\
             Hello, traveller!\r\
             !OK;Fine\r\
             /N\r\
             ?S\r\
             \r\
             ",
        );

        assert_eq!(program.object_name.as_deref(), Some("Guard"));
        assert_eq!(program.labels.len(), 1);
        assert_eq!(program.labels[0].name, "TOUCH");
        assert_eq!(program.labels[0].offset, 18);
        assert!(program.labels[0].enabled);

        assert_eq!(
            program.statements,
            vec![
                Statement::ObjectName("Guard".to_string()),
                Statement::Comment("a comment".to_string()),
                Statement::Label("TOUCH".to_string()),
                Statement::Command("SET MET".to_string()),
                Statement::Text("Hello, traveller!".to_string()),
                Statement::Hyperlink {
                    message: "OK".to_string(),
                    text: "Fine".to_string(),
                },
                Statement::Move {
                    try_move: false,
                    direction: "N".to_string(),
                },
                Statement::Move {
                    try_move: true,
                    direction: "S".to_string(),
                },
                Statement::Blank,
            ]
        );
    }

    #[test]
    fn object_name_is_only_taken_from_the_first_line() {
        let program = Program::from_text(":TOP\r@Late\r");
        assert_eq!(program.object_name, None);
        assert_eq!(
            program.label("top").map(|label| label.name.as_str()),
            Some("TOP")
        );
    }

    // Reference: the multi-line window reads the `@` line raw with
    // `OopReadLineToEnd` (`SRC/OOP.PAS:831-841`), preserving padding and
    // CP437 bytes; display decoding happens at the text-window boundary.
    #[test]
    fn object_name_keeps_padding_and_raw_high_bytes() {
        let program = Program::parse(b"@  Caf\x82  \rFirst\rSecond\r");
        assert_eq!(program.object_name.as_deref(), Some("  Caf\u{0082}  "));
        assert_eq!(
            program.statements[0],
            Statement::ObjectName("  Caf\u{0082}  ".to_string())
        );
        assert_eq!(program.statements[1], Statement::Text("First".to_string()));
    }
}
