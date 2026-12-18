//! The command line of a self-extracting program.

use std::ffi::OsString;
use std::path::PathBuf;

/// What the program is asked to do.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Action {
    /// List the archive's files and folders.
    List,
    /// Decode every file and check its checksum, writing nothing.
    Test,
    /// Extract into a new folder inside `parent`, or beside the program.
    Extract { parent: Option<PathBuf> },
}

/// A parsed command line.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Request {
    Run {
        action: Action,
        /// Do not wait for Enter before the window closes.
        yes: bool,
    },
    Help,
    Licenses,
}

/// The usage text, with the program's name.
pub fn usage(program: &str) -> String {
    format!(
        "Usage: {program} [-l | -t | -o FOLDER] [-y]\n\
         \n\
         Without options, extract the files into a new folder beside this program,\n\
         named after it. An existing folder is never changed: the new one gets the\n\
         next free name, such as \"{program} (2)\".\n\
         \n\
         \x20 -l          list the files and folders\n\
         \x20 -t          test the files: decode each one and check its checksum\n\
         \x20 -o FOLDER   create the new folder inside FOLDER instead\n\
         \x20 -y          do not wait for Enter at the end\n\
         \x20 --licenses  show the licenses of this program and the code it includes\n\
         \x20 -h, /?      show this help\n"
    )
}

/// Parse the arguments after the program's own name.
pub fn parse<I: IntoIterator<Item = OsString>>(arguments: I) -> Result<Request, String> {
    let mut list = false;
    let mut test = false;
    let mut yes = false;
    let mut parent: Option<PathBuf> = None;
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        let Some(text) = argument.to_str() else {
            return Err("an argument is not valid text".into());
        };
        match text {
            "-h" | "--help" | "/?" | "-?" => return Ok(Request::Help),
            "--licenses" => return Ok(Request::Licenses),
            "-l" => list = true,
            "-t" => test = true,
            "-y" => yes = true,
            "-o" => {
                let Some(folder) = arguments.next() else {
                    return Err("-o needs a folder".into());
                };
                if parent.replace(PathBuf::from(folder)).is_some() {
                    return Err("-o is given twice".into());
                }
            }
            // 7-Zip's own self-extracting programs take the folder joined
            // to the option, as in -oC:\Temp.
            _ if text.len() > 2 && text.starts_with("-o") => {
                if parent.replace(PathBuf::from(&text[2..])).is_some() {
                    return Err("-o is given twice".into());
                }
            }
            _ => return Err(format!("unknown option {text}")),
        }
    }
    let action = match (list, test, parent) {
        (true, true, _) => return Err("-l and -t cannot be combined".into()),
        (true, false, Some(_)) | (false, true, Some(_)) => {
            return Err("-o applies only when extracting".into());
        }
        (true, false, None) => Action::List,
        (false, true, None) => Action::Test,
        (false, false, parent) => Action::Extract { parent },
    };
    Ok(Request::Run { action, yes })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(arguments: &[&str]) -> Result<Request, String> {
        parse(arguments.iter().map(OsString::from))
    }

    #[test]
    fn options_select_the_action() {
        assert_eq!(
            parsed(&[]),
            Ok(Request::Run {
                action: Action::Extract { parent: None },
                yes: false
            })
        );
        assert_eq!(
            parsed(&["-y", "-o", "C:\\Out put"]),
            Ok(Request::Run {
                action: Action::Extract {
                    parent: Some("C:\\Out put".into())
                },
                yes: true
            })
        );
        assert_eq!(
            parsed(&["-oD:\\x"]),
            Ok(Request::Run {
                action: Action::Extract {
                    parent: Some("D:\\x".into())
                },
                yes: false
            })
        );
        assert_eq!(
            parsed(&["-l"]),
            Ok(Request::Run {
                action: Action::List,
                yes: false
            })
        );
        assert_eq!(
            parsed(&["-t", "-y"]),
            Ok(Request::Run {
                action: Action::Test,
                yes: true
            })
        );
        assert_eq!(parsed(&["/?"]), Ok(Request::Help));
        assert_eq!(parsed(&["--licenses"]), Ok(Request::Licenses));
    }

    #[test]
    fn conflicting_or_unknown_options_are_refused() {
        for arguments in [
            &["-l", "-t"][..],
            &["-l", "-o", "x"],
            &["-o"],
            &["-o", "a", "-o", "b"],
            &["--run", "setup.exe"],
            &["file.txt"],
        ] {
            assert!(parsed(arguments).is_err(), "{arguments:?}");
        }
    }
}
