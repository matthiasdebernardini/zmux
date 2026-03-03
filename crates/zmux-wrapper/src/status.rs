use zmux_core::types::AgentStatus;

/// Strip all ANSI escape sequences from input.
pub fn strip_ansi(input: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();

    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // ESC sequence
            match chars.peek() {
                Some('[') => {
                    // CSI sequence: ESC [ ... final_byte
                    chars.next();
                    while let Some(&next) = chars.peek() {
                        chars.next();
                        if next.is_ascii_alphabetic() || next == '@' || next == '~' {
                            break;
                        }
                    }
                }
                Some(']') => {
                    // OSC sequence: ESC ] ... (ST or BEL)
                    chars.next();
                    while let Some(&next) = chars.peek() {
                        if next == '\x07' {
                            chars.next();
                            break;
                        }
                        if next == '\x1b' {
                            chars.next();
                            if chars.peek() == Some(&'\\') {
                                chars.next();
                            }
                            break;
                        }
                        chars.next();
                    }
                }
                Some('(') | Some(')') => {
                    // Character set designation
                    chars.next();
                    chars.next(); // skip the designator
                }
                _ => {
                    // Single-character escape, skip next char
                    chars.next();
                }
            }
        } else if c == '\r' {
            // Strip carriage returns
            continue;
        } else {
            result.push(c);
        }
    }

    result
}

/// Detect agent status from the last N lines of stripped terminal output.
pub fn detect_status(lines: &[String], process_running: bool) -> AgentStatus {
    if !process_running {
        // Will be overridden by exit code in caller
        return AgentStatus::Done;
    }

    // Check lines in reverse (most recent first), but examine all for patterns
    for line in lines.iter().rev() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        // WaitingForInput: permission dialogs, y/n prompts
        if trimmed.contains("(y/n)")
            || trimmed.contains("[Y/n]")
            || trimmed.contains("[y/N]")
            || trimmed.contains("Allow")
            || trimmed.contains("Deny")
            || trimmed.contains("Do you want to")
            || trimmed.contains("approve")
        {
            return AgentStatus::WaitingForInput;
        }

        // Working: spinner characters, active processing indicators
        if trimmed.contains("⠋")
            || trimmed.contains("⠙")
            || trimmed.contains("⠹")
            || trimmed.contains("⠸")
            || trimmed.contains("⠼")
            || trimmed.contains("⠴")
            || trimmed.contains("⠦")
            || trimmed.contains("⠧")
            || trimmed.contains("⠇")
            || trimmed.contains("⠏")
            || trimmed.contains("esc to interrupt")
            || trimmed.contains("Esc to interrupt")
        {
            return AgentStatus::Working;
        }

        // Error patterns
        if trimmed.starts_with("Error:")
            || trimmed.starts_with("error:")
            || trimmed.contains("FAILED")
            || trimmed.contains("panic")
            || trimmed.contains("ERROR")
        {
            return AgentStatus::Error;
        }

        // Idle: Claude's prompt marker
        if trimmed.starts_with('❯')
            || trimmed.starts_with('>')
            || trimmed.starts_with('$')
            || trimmed.ends_with('❯')
        {
            return AgentStatus::Idle;
        }
    }

    AgentStatus::Starting
}

/// Extract the last meaningful line from output for the activity field.
pub fn extract_activity(lines: &[String]) -> String {
    for line in lines.iter().rev() {
        let trimmed = line.trim();
        if !trimmed.is_empty() && trimmed.len() > 2 {
            let truncated = if trimmed.len() > 80 {
                let end = trimmed
                    .char_indices()
                    .map(|(i, _)| i)
                    .take_while(|&i| i <= 77)
                    .last()
                    .unwrap_or(77);
                format!("{}...", &trimmed[..end])
            } else {
                trimmed.to_string()
            };
            return truncated;
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_strip_ansi() {
        let input = "\x1b[32mHello\x1b[0m World";
        assert_eq!(strip_ansi(input), "Hello World");
    }

    #[test]
    fn test_strip_ansi_osc() {
        let input = "\x1b]0;title\x07rest";
        assert_eq!(strip_ansi(input), "rest");
    }

    #[test]
    fn test_detect_working() {
        let lines = vec!["⠋ Processing...".to_string()];
        assert_eq!(detect_status(&lines, true), AgentStatus::Working);
    }

    #[test]
    fn test_detect_waiting() {
        let lines = vec!["Allow this action? (y/n)".to_string()];
        assert_eq!(detect_status(&lines, true), AgentStatus::WaitingForInput);
    }

    #[test]
    fn test_detect_idle() {
        let lines = vec!["❯ ".to_string()];
        assert_eq!(detect_status(&lines, true), AgentStatus::Idle);
    }

    #[test]
    fn test_detect_not_running() {
        let lines = vec!["anything".to_string()];
        assert_eq!(detect_status(&lines, false), AgentStatus::Done);
    }
}
