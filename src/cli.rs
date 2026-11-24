//! Hand-written CLI parser. Keeping only `std` avoids a `clap` dependency and
//! keeps the released binary small.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    Low,
    Medium,
    High,
    Closest,
}

impl Quality {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.to_ascii_lowercase().as_str() {
            "low" => Ok(Self::Low),
            "medium" => Ok(Self::Medium),
            "high" => Ok(Self::High),
            "closest" => Ok(Self::Closest),
            other => Err(format!(
                "unknown quality '{other}' (expected low, medium, high or closest)"
            )),
        }
    }

}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuMode {
    On,
    Off,
    Auto,
}

impl GpuMode {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.to_ascii_lowercase().as_str() {
            "on" => Ok(Self::On),
            "off" => Ok(Self::Off),
            "auto" => Ok(Self::Auto),
            other => Err(format!("unknown GPU mode '{other}' (expected on, off or auto)")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Reserved extension point: registry install/uninstall commands will be
    /// added by another worker without changing the parser's shape.
    Probe {
        file: String,
        verbose: bool,
    },
    Convert {
        input: String,
        output_format: String,
        quality: Quality,
        output: Option<String>,
        gpu: GpuMode,
        overwrite: bool,
        verbose: bool,
    },
    SelfTest {
        verbose: bool,
    },
}

pub const HELP: &str = "\
ffctx - ffmpeg context-menu converter

Usage:
  ffctx probe <file> [--verbose]
  ffctx convert <input> <output-format> [quality] [--output <path>] [--gpu <on|off|auto>] [--overwrite] [--verbose]
  ffctx self-test [--verbose]

Default quality: closest. GPU mode defaults to auto (enabled when available).
Success prints only the resulting output file path on stdout.";

/// Parses a command line. The first argument is the subcommand.
pub fn parse(args: &[String]) -> Result<Command, String> {
    let mut iter = args.iter();
    let subcommand = iter
        .next()
        .ok_or_else(|| format!("missing subcommand\n\n{HELP}"))?;

    match subcommand.as_str() {
        "probe" => {
            let mut file: Option<String> = None;
            let mut verbose = false;
            let mut options_done = false;
            parse_flags(iter, &mut |flag, attached, _iter| {
                if options_done {
                    if file.is_none() {
                        file = Some(flag.to_string());
                        return Ok(());
                    }
                    return Err("probe accepts exactly one file".to_string());
                }
                match (flag, attached) {
                    ("--", _) => options_done = true,
                    ("--verbose", None) => verbose = true,
                    _ if flag.starts_with('-') => return Err(format!("unknown option '{flag}' for probe")),
                    _ if file.is_none() => file = Some(flag.to_string()),
                    _ => return Err("probe accepts exactly one file".to_string()),
                }
                Ok(())
            })?;
            Ok(Command::Probe {
                file: file.ok_or_else(|| "probe requires <file>".to_string())?,
                verbose,
            })
        }
        "convert" => {
            let mut positional: Vec<String> = Vec::new();
            let mut output: Option<String> = None;
            let mut gpu = GpuMode::Auto;
            let mut overwrite = false;
            let mut verbose = false;
            let mut options_done = false;

            parse_flags(iter, &mut |flag, attached, iter| {
                if options_done {
                    positional.push(flag.to_string());
                    return Ok(());
                }
                match flag {
                    // Windows Registry verb command lines may contain the
                    // stop-parsing token. The OS removes it before exec, but
                    // accepting it here also makes those command lines valid
                    // when passed directly to ffctx (and in tests).
                    "--%" => {}
                    "--" => options_done = true,
                    "--output" | "--gpu" => {
                        let value = match attached {
                            Some(value) => value.to_string(),
                            None => iter
                                .next()
                                .ok_or_else(|| format!("{flag} requires a value"))?
                                .clone(),
                        };
                        if flag == "--output" {
                            output = Some(value);
                        } else {
                            gpu = GpuMode::parse(&value)?;
                        }
                    }
                    "--overwrite" => overwrite = true,
                    "--verbose" => verbose = true,
                    _ if flag.starts_with('-') => {
                        return Err(format!("unknown option '{flag}' for convert"))
                    }
                    _ => positional.push(flag.to_string()),
                }
                Ok(())
            })?;

            if !(2..=3).contains(&positional.len()) {
                return Err(format!(
                    "convert requires <input> <output-format> [quality], got {} positional argument(s)",
                    positional.len()
                ));
            }
            let quality = match positional.get(2) {
                Some(value) => Quality::parse(value)?,
                None => Quality::Closest,
            };
            Ok(Command::Convert {
                input: positional[0].clone(),
                output_format: positional[1].clone(),
                quality,
                output,
                gpu,
                overwrite,
                verbose,
            })
        }
        "self-test" | "selftest" => {
            let mut verbose = false;
            parse_flags(iter, &mut |flag, attached, _iter| match (flag, attached) {
                ("--verbose", None) => {
                    verbose = true;
                    Ok(())
                }
                _ if flag.starts_with('-') => {
                    Err(format!("unknown option '{flag}' for self-test"))
                }
                _ => Err("self-test takes no positional arguments".to_string()),
            })?;
            Ok(Command::SelfTest { verbose })
        }
        "help" | "-h" | "--help" => Err(format!("__HELP__{HELP}")),
        other => Err(format!("unknown subcommand '{other}'\n\n{HELP}")),
    }
}

/// Shared flag scanner. Values may be written as `--gpu=off` or `--gpu off`.
/// A leading `--` stops option parsing, so file names that start with a dash
/// can still be passed as positional arguments.
fn parse_flags<'a, I, F>(iter: I, handle: &mut F) -> Result<(), String>
where
    I: Iterator<Item = &'a String>,
    F: FnMut(&str, Option<&str>, &mut I) -> Result<(), String>,
{
    let mut iter = iter;
    while let Some(arg) = iter.next() {
        if let Some((flag, value)) = arg.split_once('=') {
            handle(flag, Some(value), &mut iter)?;
        } else {
            handle(arg, None, &mut iter)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_convert_with_defaults() {
        let cmd = parse(&argv(&["convert", "in.mkv", "mp4"])).unwrap();
        assert_eq!(
            cmd,
            Command::Convert {
                input: "in.mkv".into(),
                output_format: "mp4".into(),
                quality: Quality::Closest,
                output: None,
                gpu: GpuMode::Auto,
                overwrite: false,
                verbose: false,
            }
        );
    }

    #[test]
    fn parses_all_convert_options() {
        let cmd = parse(&argv(&[
            "convert",
            "input -dash.mkv",
            "mp4",
            "HIGH",
            "--output=out.mp4",
            "--gpu",
            "off",
            "--overwrite",
            "--verbose",
        ]))
        .unwrap();
        match cmd {
            Command::Convert {
                input,
                quality,
                output,
                gpu,
                overwrite,
                verbose,
                ..
            } => {
                assert_eq!(input, "input -dash.mkv");
                assert_eq!(quality, Quality::High);
                assert_eq!(output.as_deref(), Some("out.mp4"));
                assert_eq!(gpu, GpuMode::Off);
                assert!(overwrite);
                assert!(verbose);
            }
            _ => panic!("expected convert command"),
        }
    }

    #[test]
    fn rejects_bad_arguments() {
        assert!(parse(&argv(&["convert", "in.mkv"])).is_err());
        assert!(parse(&argv(&["convert", "in.mkv", "mp4", "ultra"])).is_err());
        assert!(parse(&argv(&["convert", "in.mkv", "mp4", "--gpu", "maybe"])).is_err());
        assert!(parse(&argv(&["nope"])).is_err());
        assert!(parse(&argv(&[])).is_err());
    }

    #[test]
    fn parses_probe_and_self_test() {
        assert_eq!(
            parse(&argv(&["probe", "a.mp4", "--verbose"])).unwrap(),
            Command::Probe {
                file: "a.mp4".into(),
                verbose: true,
            }
        );
        assert_eq!(
            parse(&argv(&["self-test"])).unwrap(),
            Command::SelfTest { verbose: false }
        );
    }

    #[test]
    fn respects_end_of_options_marker() {
        let cmd = parse(&argv(&["probe", "--", "--weird-name.mp4"])).unwrap();
        assert_eq!(
            cmd,
            Command::Probe {
                file: "--weird-name.mp4".into(),
                verbose: false,
            }
        );
    }

    #[test]
    fn ignores_windows_stop_parsing_marker() {
        let cmd = parse(&argv(&[
            "convert",
            "--%",
            r"C:\Videos\my movie.mkv",
            "mp4",
            "high",
        ]))
        .unwrap();
        match cmd {
            Command::Convert {
                input,
                output_format,
                quality,
                ..
            } => {
                assert_eq!(input, r"C:\Videos\my movie.mkv");
                assert_eq!(output_format, "mp4");
                assert_eq!(quality, Quality::High);
            }
            _ => panic!("expected convert command"),
        }
    }

    #[test]
    fn registered_menu_command_line_parses() {
        // Mirrors menu::command_line and its unit test. Split the registry
        // command line with basic Windows-style quoting rules: the first
        // token is the executable; the rest are passed to the CLI parser.
        let line = r#""C:\Program Files\ffctx\ffctx.exe" convert --% "%1" mkv low"#;
        let tokens = split_command_line(line);
        assert_eq!(tokens[0], r"C:\Program Files\ffctx\ffctx.exe");
        let args: Vec<String> = tokens[1..].to_vec();
        assert_eq!(
            args,
            vec!["convert", "--%", "%1", "mkv", "low"]
        );
        let cmd = parse(&args).unwrap();
        match cmd {
            Command::Convert {
                input,
                output_format,
                quality,
                ..
            } => {
                assert_eq!(input, "%1");
                assert_eq!(output_format, "mkv");
                assert_eq!(quality, Quality::Low);
            }
            _ => panic!("expected convert command"),
        }
    }

    /// Minimal CommandLineToArgvW-like tokenizer for quoted arguments.
    fn split_command_line(line: &str) -> Vec<String> {
        let mut tokens = Vec::new();
        let mut current = String::new();
        let mut in_quotes = false;
        let mut active = false;
        for ch in line.chars() {
            match ch {
                '"' => {
                    in_quotes = !in_quotes;
                    active = true;
                }
                c if c.is_whitespace() && !in_quotes => {
                    if active {
                        tokens.push(std::mem::take(&mut current));
                        active = false;
                    }
                }
                c => {
                    current.push(c);
                    active = true;
                }
            }
        }
        if active {
            tokens.push(current);
        }
        tokens
    }
}
