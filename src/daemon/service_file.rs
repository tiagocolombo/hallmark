//! What the login service's definition says, for each kind of manager: the
//! text `hall` writes, and the program and home an existing one names.
//! Pure text, so every format is tested on every OS.

use super::service::LABEL;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Format {
    /// A launchd property list.
    Launchd,
    /// A systemd unit.
    Systemd,
    /// A Task Scheduler task, as `schtasks /Query /XML` prints it.
    Schtasks,
}

/// What a definition runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Named {
    pub program: String,
    /// The `HALL_HOME` it sets, if any.
    pub home: Option<String>,
}

impl Format {
    pub fn native() -> Format {
        if cfg!(target_os = "macos") {
            Format::Launchd
        } else if cfg!(windows) {
            Format::Schtasks
        } else {
            Format::Systemd
        }
    }

    /// The names service-manager gives them.
    pub fn file_name(self) -> &'static str {
        match self {
            Format::Launchd => "dev.hallmark.daemon.plist",
            Format::Systemd => "hallmark-daemon.service",
            Format::Schtasks => "dev.hallmark.daemon.xml",
        }
    }

    /// The definition that runs `<program> daemon run` in `dir` at login.
    pub fn render(self, program: &str, env: &[(String, String)], dir: &str) -> String {
        match self {
            Format::Launchd => {
                let vars: String = env
                    .iter()
                    .map(|(k, v)| {
                        format!(
                            "\t\t<key>{}</key>\n\t\t<string>{}</string>\n",
                            xml(k),
                            xml(v)
                        )
                    })
                    .collect();
                format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
                     <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
                     \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
                     <plist version=\"1.0\">\n<dict>\n\
                     \t<key>Label</key>\n\t<string>{LABEL}</string>\n\
                     \t<key>ProgramArguments</key>\n\t<array>\n\
                     \t\t<string>{}</string>\n\t\t<string>daemon</string>\n\
                     \t\t<string>run</string>\n\t</array>\n\
                     \t<key>WorkingDirectory</key>\n\t<string>{}</string>\n\
                     \t<key>EnvironmentVariables</key>\n\t<dict>\n{vars}\t</dict>\n\
                     \t<key>RunAtLoad</key>\n\t<true/>\n</dict>\n</plist>\n",
                    xml(program),
                    xml(dir),
                )
            }
            Format::Systemd => {
                let vars: String = env
                    .iter()
                    .map(|(k, v)| format!("Environment={}\n", unit_quote(&format!("{k}={v}"))))
                    .collect();
                format!(
                    "[Unit]\nDescription={LABEL}\n\n[Service]\n\
                     WorkingDirectory={}\n{vars}ExecStart={} daemon run\nRestart=no\n\n\
                     [Install]\nWantedBy=default.target\n",
                    dir.replace('%', "%%"),
                    unit_quote(program),
                )
            }
            Format::Schtasks => format!(
                "<Task><Actions><Exec><Command>\"{}\"</Command>\
                 <Arguments>daemon run</Arguments></Exec></Actions></Task>\n",
                xml(program)
            ),
        }
    }

    /// What the definition runs; `None` when it can't be made out.
    pub fn parse(self, bytes: &[u8]) -> Option<Named> {
        match self {
            Format::Launchd => {
                let v = plist::Value::from_reader(std::io::Cursor::new(bytes)).ok()?;
                let d = v.as_dictionary()?;
                let program = d
                    .get("ProgramArguments")
                    .and_then(|a| a.as_array()?.first()?.as_string())
                    .or_else(|| d.get("Program")?.as_string())?;
                let home = d
                    .get("EnvironmentVariables")
                    .and_then(|e| e.as_dictionary()?.get("HALL_HOME")?.as_string());
                Some(Named {
                    program: program.into(),
                    home: home.map(String::from),
                })
            }
            Format::Systemd => {
                let text = std::str::from_utf8(bytes).ok()?;
                let mut program = None;
                let mut home = None;
                for line in text.lines() {
                    if let Some(cmd) = line.strip_prefix("ExecStart=") {
                        // An unquoted path with spaces comes apart: what
                        // precedes `daemon run` is the program.
                        let words = shlex::split(cmd)?;
                        let end = words.len().checked_sub(2)?;
                        program = Some(words[..end].join(" ").replace("%%", "%"));
                    } else if let Some(vars) = line.strip_prefix("Environment=") {
                        for var in shlex::split(vars)? {
                            if let Some(h) = var.strip_prefix("HALL_HOME=") {
                                home = Some(h.replace("%%", "%"));
                            }
                        }
                    }
                }
                program
                    .filter(|p| !p.is_empty())
                    .map(|program| Named { program, home })
            }
            Format::Schtasks => {
                // A path outside UTF-8 comes in the console's code page:
                // unknown, rather than a file that looks missing.
                let text = std::str::from_utf8(bytes).ok()?;
                let (_, rest) = text.split_once("<Command>")?;
                let (command, _) = rest.split_once("</Command>")?;
                let program = command
                    .replace("&quot;", "\"")
                    .replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&apos;", "'")
                    .replace("&amp;", "&");
                Some(Named {
                    program: program.trim().trim_matches('"').to_string(),
                    home: None,
                })
            }
        }
    }
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// A double-quoted word of a systemd unit.
fn unit_quote(s: &str) -> String {
    let s = s
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    format!("\"{s}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROGRAM: &str = "/Users/me & co/100% \"mine\"/bin/hall";
    const HOME: &str = "/Users/me & co/Application Support/hallmark";

    #[test]
    fn each_format_reads_back_what_it_wrote() {
        let env = [
            ("PATH".to_string(), "/usr/bin:/bin".to_string()),
            ("HALL_HOME".to_string(), HOME.to_string()),
        ];
        for f in [Format::Launchd, Format::Systemd] {
            let text = f.render(PROGRAM, &env, "/tmp/a & b");
            assert_eq!(
                f.parse(text.as_bytes()),
                Some(Named {
                    program: PROGRAM.into(),
                    home: Some(HOME.into())
                }),
                "{text}"
            );
        }
        // A scheduled task carries no environment.
        let win = r"C:\Users\me & co\bin\hall.exe";
        let text = Format::Schtasks.render(win, &env, "");
        assert_eq!(
            Format::Schtasks.parse(text.as_bytes()),
            Some(Named {
                program: win.into(),
                home: None
            })
        );
    }

    #[test]
    fn reads_an_unquoted_unit_and_gives_up_on_garbage() {
        let unit = "[Service]\nExecStart=/opt/my tools/hall daemon run\n\
                    Environment=\"HALL_HOME=/tmp/x\"\n";
        assert_eq!(
            Format::Systemd.parse(unit.as_bytes()),
            Some(Named {
                program: "/opt/my tools/hall".into(),
                home: Some("/tmp/x".into())
            })
        );
        for f in [Format::Launchd, Format::Systemd, Format::Schtasks] {
            assert_eq!(f.parse(b"not a definition"), None, "{f:?}");
            assert_eq!(f.parse(&[0xff, 0xfe, 0x00]), None, "{f:?}");
        }
    }
}
