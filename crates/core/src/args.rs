//! Commands as one line of text, the way they are typed into a field, and as a list of arguments.

/// The arguments in a command line. None if a quote is not closed.
pub fn split(text: &str) -> Option<Vec<String>> {
    let (mut args, mut arg, mut quote) = (Vec::new(), None::<String>, None);
    // A backslash is only a backslash, because paths on Windows are full of them.
    for c in text.chars() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => arg.get_or_insert_default().push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                arg.get_or_insert_default();
            }
            None if c.is_whitespace() => args.extend(arg.take()),
            None => arg.get_or_insert_default().push(c),
        }
    }
    args.extend(arg);
    quote.is_none().then_some(args)
}

/// A command line that `split` takes apart into the same arguments.
pub fn join(args: &[String]) -> String {
    let quoted = args.iter().map(|arg| {
        if !arg.is_empty() && !arg.contains(|c: char| c.is_whitespace() || c == '"' || c == '\'') {
            arg.clone()
        } else if !arg.contains('"') {
            format!("\"{arg}\"")
        } else if !arg.contains('\'') {
            format!("'{arg}'")
        } else {
            arg.split('"').map(|part| format!("\"{part}\"")).collect::<Vec<_>>().join("'\"'")
        }
    });
    quoted.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::{join, split};

    #[test]
    fn a_command_line_is_split_at_spaces_except_inside_quotes() {
        assert_eq!(split("  pwsh.exe   -NoLogo ").unwrap(), ["pwsh.exe", "-NoLogo"]);
        assert_eq!(split(r#""C:\Program Files\Git\bin\bash.exe" --login"#).unwrap(), [r"C:\Program Files\Git\bin\bash.exe", "--login"]);
        assert_eq!(split("idea --line {line} '{file}'").unwrap(), ["idea", "--line", "{line}", "{file}"]);
        assert_eq!(split(r#"--name="My shell" """#).unwrap(), ["--name=My shell", ""]);
        assert!(split("   ").unwrap().is_empty());
        assert_eq!(split(r#""C:\Program Files\bash.exe --login"#), None, "a quote that is not closed is a mistake");
    }

    #[test]
    fn arguments_written_as_a_command_line_are_read_back_the_same() {
        let lists: [&[&str]; 5] =
            [&[], &["bash"], &[r"C:\my tools\x.exe", "-a", ""], &[r#"say "hi""#, "it's", r#"both ' and ""#], &[r"C:\ends in\"]];
        for list in lists {
            let args: Vec<String> = list.iter().map(|arg| arg.to_string()).collect();
            assert_eq!(split(&join(&args)).unwrap(), args, "{}", join(&args));
        }
        assert_eq!(join(&["pwsh.exe".into(), "-NoLogo".into()]), "pwsh.exe -NoLogo", "no quotes where none are needed");
    }
}
