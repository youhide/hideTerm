//! What the UI does when a trigger reports a match: notify, ring, run.

use std::process::Command;

/// `template` with `\0` replaced by the match and `\1` to `\9` by its
/// groups. `\\` is a backslash.
pub fn substitute(template: &str, captures: &[String]) -> String {
    let mut out = String::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.peek().copied() {
            Some(d @ '0'..='9') => {
                chars.next();
                let n = d as usize - '0' as usize;
                out.push_str(captures.get(n).map_or("", String::as_str));
            }
            Some('\\') => {
                chars.next();
                out.push('\\');
            }
            _ => out.push('\\'),
        }
    }
    out
}

/// The command a `run` trigger starts. The match and its groups reach it as
/// the variables `HIDETERM_0` to `HIDETERM_9`, and `\N` in `template` stands
/// for those: the matched text is never read as shell code, whatever the
/// program printed.
pub fn command(template: &str, captures: &[String]) -> Command {
    let mut script = String::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek().copied()) {
            ('\\', Some(d @ '0'..='9')) => {
                chars.next();
                script.push_str(&variable(d));
            }
            ('\\', Some('\\')) => {
                chars.next();
                script.push('\\');
            }
            _ => script.push(c),
        }
    }
    let mut command = if cfg!(windows) {
        let mut command = Command::new("powershell");
        command.args(["-NoProfile", "-Command", &script]);
        command
    } else {
        let mut command = Command::new("sh");
        command.args(["-c", &script]);
        command
    };
    for n in 0..10 {
        command.env(
            format!("HIDETERM_{n}"),
            captures.get(n).map_or("", String::as_str),
        );
    }
    command
}

/// How the shell reads variable `HIDETERM_<d>`.
fn variable(d: char) -> String {
    if cfg!(windows) {
        format!("$env:HIDETERM_{d}")
    } else {
        format!("\"$HIDETERM_{d}\"")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn captures() -> Vec<String> {
        vec!["done in 12s".into(), "12".into()]
    }

    #[test]
    fn messages_take_the_match_and_groups() {
        assert_eq!(
            substitute(r"took \1s (\0)", &captures()),
            "took 12s (done in 12s)"
        );
        assert_eq!(
            substitute(r"\5 missing, \\1 literal, \x", &captures()),
            r" missing, \1 literal, \x"
        );
    }

    #[cfg(unix)]
    #[test]
    fn commands_get_the_match_as_variables_not_code() {
        let evil = vec!["$(touch /nonexistent/pwned); echo hi".to_owned()];
        let output = command(r"printf '%s|' \0 && printf done", &evil)
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "$(touch /nonexistent/pwned); echo hi|done"
        );
    }
}
