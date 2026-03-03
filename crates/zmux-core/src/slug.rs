/// Generate a random petname like "brave-purple-cat".
pub fn generate_petname() -> String {
    petname::petname(3, "-").unwrap_or_else(|| format!("agent-{:08x}", 0))
}

/// Convert a prompt string into a branch-safe slug.
///
/// "fix the auth bug in login" -> "fix-the-auth-bug-in-abc1"
/// Lowercase, replace non-alnum with hyphens, truncate to 40 chars,
/// append 4-char hex suffix (from uuid_prefix) for uniqueness.
pub fn slugify(prompt: &str, uuid_prefix: &str) -> String {
    let suffix = if uuid_prefix.len() >= 4 {
        &uuid_prefix[..4]
    } else {
        uuid_prefix
    };

    let cleaned: String = prompt
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();

    // Collapse consecutive hyphens and trim
    let mut slug = String::new();
    let mut prev_hyphen = false;
    for c in cleaned.chars() {
        if c == '-' {
            if !prev_hyphen && !slug.is_empty() {
                slug.push('-');
            }
            prev_hyphen = true;
        } else {
            slug.push(c);
            prev_hyphen = false;
        }
    }

    // Trim trailing hyphen
    while slug.ends_with('-') {
        slug.pop();
    }

    // Truncate to leave room for suffix
    let max_base = 40 - suffix.len() - 1; // -1 for the separator hyphen
    if slug.len() > max_base {
        slug.truncate(max_base);
        // Don't end on a hyphen after truncation
        while slug.ends_with('-') {
            slug.pop();
        }
    }

    format!("{}-{}", slug, suffix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_slugify() {
        let result = slugify("fix the auth bug in login", "abc1def2");
        assert_eq!(result, "fix-the-auth-bug-in-login-abc1");
    }

    #[test]
    fn special_characters() {
        let result = slugify("Add OAuth2.0 support!!!", "1234");
        assert_eq!(result, "add-oauth2-0-support-1234");
    }

    #[test]
    fn long_prompt() {
        let result = slugify(
            "refactor the entire authentication system to use JWT tokens instead of sessions",
            "abcd",
        );
        assert!(result.len() <= 40);
        assert!(result.ends_with("-abcd"));
    }

    #[test]
    fn empty_prompt() {
        let result = slugify("", "abc1");
        assert_eq!(result, "-abc1");
    }
}
