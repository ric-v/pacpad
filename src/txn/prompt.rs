//! Spots the moment a running transaction is waiting for the person,
//! by looking at the terminal screen the way a person would: the line
//! the cursor sits at the end of.
//!
//! Detection is stateless on purpose. Once the prompt is answered, the
//! child prints a newline, the cursor moves on, and the prompt is gone
//! from this function's point of view -- there is nothing to reset, and
//! a re-asked prompt (a mistyped sudo password) is simply seen again.
//!
//! Only a few prompts get a native pacpad card ([`Prompt::is_native`]).
//! Everything else that looks like a question is [`Prompt::Other`],
//! which makes the overlay step aside and show the real terminal.

/// What sudo prints when pacpad spawns it: set through `SUDO_PROMPT`
/// so the password prompt is recognisable in any language. A sudoers
/// `passprompt_override` ignores it; the generic checks below and the
/// stall fallback cover that case.
pub const SUDO_PROMPT: &str = "[pacpad] password for %u: ";
const SUDO_MARKER: &str = "[pacpad] password for";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prompt {
    /// sudo (or another tool) asking for a password.
    Password { text: String },
    /// pacman's "Proceed with installation? [Y/n]" and its removal
    /// twin, with the transaction summary printed just above it.
    Confirm {
        question: String,
        default_yes: bool,
        summary: Vec<String>,
        /// A gum-style picker that acts on a bare `y`/`n` keypress,
        /// rather than a line of input ending in Enter.
        keys_only: bool,
    },
    /// pacman's provider choice, "Enter a number (default=1):".
    Choice {
        question: String,
        options: Vec<(u32, String)>,
        default: u32,
    },
    /// Anything else that waits for input: hand over the terminal.
    Other { text: String },
}

impl Prompt {
    /// Whether pacpad answers this one with its own card.
    pub fn is_native(&self) -> bool {
        !matches!(self, Prompt::Other { .. })
    }
}

/// `lines`: the visible screen, one string per row. `cursor`: (row,
/// col), or `None` when the child hid the cursor (nothing that waits
/// for typed input does that).
pub fn detect(lines: &[String], cursor: Option<(u16, u16)>) -> Option<Prompt> {
    if cursor.is_none() {
        return gum_confirm(lines);
    }
    let (row, col) = cursor?;
    let row = row as usize;
    let line = lines.get(row)?;
    let trimmed = line.trim_end();
    let text = trimmed.trim_start();
    if text.is_empty() {
        return None;
    }
    // The cursor must sit at (or past) the end of the text: a prompt
    // waits for typing right after itself.
    if (col as usize) < trimmed.chars().count() {
        return None;
    }

    let lower = text.to_ascii_lowercase();
    if text.contains(SUDO_MARKER)
        || lower.starts_with("[sudo] password")
        || lower.ends_with("password:")
        || lower.ends_with("password for root:")
    {
        return Some(Prompt::Password {
            text: text.to_string(),
        });
    }

    if text.ends_with("[Y/n]") || text.ends_with("[y/N]") {
        let default_yes = text.ends_with("[Y/n]");
        let is_transaction = text.contains("Proceed with installation?")
            || text.contains("Do you want to remove these packages?")
            || text.contains("Proceed with download?");
        if is_transaction {
            return Some(Prompt::Confirm {
                question: text.trim_start_matches(":: ").to_string(),
                default_yes,
                summary: summary_above(lines, row),
                keys_only: false,
            });
        }
        return Some(Prompt::Other {
            text: text.to_string(),
        });
    }

    if let Some(rest) = text.strip_prefix("Enter a number (default=") {
        let default = rest
            .split(')')
            .next()
            .and_then(|d| d.trim().parse().ok())
            .unwrap_or(1);
        let options = options_above(lines, row);
        if options.len() >= 2 {
            let question = lines[..row]
                .iter()
                .rev()
                .take(8)
                .map(|l| l.trim())
                .find(|l| l.starts_with(":: There ") || l.contains("providers available"))
                .unwrap_or("Choose a provider")
                .trim_start_matches(":: ")
                .to_string();
            return Some(Prompt::Choice {
                question,
                options,
                default,
            });
        }
        return Some(Prompt::Other {
            text: text.to_string(),
        });
    }

    // Other shapes that unmistakably wait for an answer.
    let asks = text.ends_with("[y/n]")
        || text.ends_with("[Y/n]:")
        || text.contains("Enter a selection")
        || text.starts_with("==>")
        || text.ends_with('?')
        || text.ends_with("]:")
        || text.ends_with("):");
    if asks {
        return Some(Prompt::Other {
            text: text.to_string(),
        });
    }
    None
}

/// `gum confirm` (what Omarchy's scripts ask with): it hides the cursor
/// and draws the question above a row of two buttons, `Yes` and `No`.
/// It answers on a bare `y` or `n`.
fn gum_confirm(lines: &[String]) -> Option<Prompt> {
    let last = lines.iter().rposition(|l| !l.trim().is_empty())?;
    let words: Vec<&str> = lines[last].split_whitespace().collect();
    if words != ["Yes", "No"] {
        return None;
    }
    let question = lines[last.saturating_sub(3)..last]
        .iter()
        .rev()
        .map(|l| l.trim())
        .find(|l| !l.is_empty())
        .unwrap_or("Continue?")
        .to_string();
    Some(Prompt::Confirm {
        question,
        default_yes: true,
        summary: Vec::new(),
        keys_only: true,
    })
}

/// The transaction summary pacman prints before asking: from the
/// `Packages (N)` line down to the question, blank lines dropped.
fn summary_above(lines: &[String], row: usize) -> Vec<String> {
    let start = lines[..row].iter().rposition(|l| {
        let t = l.trim_start();
        t.starts_with("Packages (") || t.starts_with("Package (")
    });
    match start {
        Some(i) => lines[i..row]
            .iter()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect(),
        None => Vec::new(),
    }
}

/// Provider options pacman lists above the number prompt, like
/// `   1) jre-openjdk  2) jre21-openjdk  3) jre17-openjdk`.
fn options_above(lines: &[String], row: usize) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    for line in lines[row.saturating_sub(10)..row].iter() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let mut i = 0;
        while i + 1 < words.len() {
            if let Some(n) = words[i].strip_suffix(')').and_then(|n| n.parse().ok()) {
                out.push((n, words[i + 1].to_string()));
                i += 2;
            } else {
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(text: &str) -> (Vec<String>, Option<(u16, u16)>) {
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        let row = lines.len() - 1;
        let col = lines[row].chars().count();
        (lines, Some((row as u16, col as u16)))
    }

    #[test]
    fn the_pacpad_sudo_marker_is_a_password_prompt() {
        let (l, c) = screen("[pacpad] password for richie: ");
        assert!(matches!(detect(&l, c), Some(Prompt::Password { .. })));
    }

    #[test]
    fn a_plain_sudo_prompt_is_still_recognised() {
        let (l, c) = screen("[sudo] password for richie: ");
        assert!(matches!(detect(&l, c), Some(Prompt::Password { .. })));
    }

    #[test]
    fn proceed_with_installation_is_a_native_confirm_with_the_summary() {
        let (l, c) = screen(
            "resolving dependencies...\n\
             looking for conflicting packages...\n\
             \n\
             Packages (2) fd-10.2.0-1  ripgrep-15.2.0-1\n\
             \n\
             Total Download Size:   2.10 MiB\n\
             Total Installed Size:  6.31 MiB\n\
             \n\
             :: Proceed with installation? [Y/n] ",
        );
        match detect(&l, c) {
            Some(Prompt::Confirm {
                question,
                default_yes,
                summary,
                keys_only,
            }) => {
                assert!(!keys_only);
                assert_eq!(question, "Proceed with installation? [Y/n]");
                assert!(default_yes);
                assert_eq!(summary.len(), 3);
                assert!(summary[0].starts_with("Packages (2)"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn other_yes_no_questions_hand_over_the_terminal() {
        let (l, c) = screen(":: Replace foo with extra/bar? [Y/n] ");
        assert!(matches!(detect(&l, c), Some(Prompt::Other { .. })));
        let (l, c) = screen(":: Import PGP key ABCD? [Y/n] ");
        assert!(matches!(detect(&l, c), Some(Prompt::Other { .. })));
    }

    #[test]
    fn provider_choice_lists_its_options() {
        let (l, c) = screen(
            ":: There are 3 providers available for java-runtime:\n\
             :: Repository extra\n\
             \u{20}  1) jre-openjdk  2) jre21-openjdk  3) jre17-openjdk\n\
             \n\
             Enter a number (default=1): ",
        );
        match detect(&l, c) {
            Some(Prompt::Choice {
                options,
                default,
                question,
            }) => {
                assert_eq!(default, 1);
                assert_eq!(options.len(), 3);
                assert_eq!(options[1], (2, "jre21-openjdk".to_string()));
                assert!(question.contains("providers available"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_gum_confirm_is_a_keys_only_confirm() {
        let lines: Vec<String> = [
            "Update system packages",
            "Linux kernel has been updated. Reboot?",
            "",
            "  Yes      No  ",
            "",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        match detect(&lines, None) {
            Some(Prompt::Confirm {
                question,
                keys_only,
                ..
            }) => {
                assert_eq!(question, "Linux kernel has been updated. Reboot?");
                assert!(keys_only);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn hidden_cursor_output_without_buttons_is_not_a_prompt() {
        let lines = vec!["(1/2) installing fd".to_string(), "Yes".to_string()];
        assert_eq!(detect(&lines, None), None);
    }

    #[test]
    fn yay_menus_hand_over_the_terminal() {
        let (l, c) = screen("==> Packages to cleanBuild?\n==> [N]one [A]ll [Ab]ort\n==> ");
        assert!(matches!(detect(&l, c), Some(Prompt::Other { .. })));
    }

    #[test]
    fn ordinary_output_is_not_a_prompt() {
        let (l, c) = screen("(1/2) installing fd   [####] 100%");
        assert_eq!(detect(&l, c), None);
    }

    #[test]
    fn the_cursor_must_sit_after_the_text() {
        let lines = vec![":: Proceed with installation? [Y/n] ".to_string()];
        assert_eq!(detect(&lines, Some((0, 3))), None);
    }

    #[test]
    fn an_answered_prompt_is_gone_once_the_cursor_moves_on() {
        let lines = vec![
            ":: Proceed with installation? [Y/n] y".to_string(),
            String::new(),
        ];
        assert_eq!(detect(&lines, Some((1, 0))), None);
    }
}
