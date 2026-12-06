// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The shell completions and man page that release tarballs and packages install (`cargo xtask
//! dist`, DESIGN.md §6.4), made from the command-line definition.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clap::CommandFactory as _;
use clap_complete::Shell;

use crate::cli::Cli;

/// Each shell's completions and the name of their file, as each shell looks for it.
pub const COMPLETIONS: [(Shell, &str); 3] = [
    (Shell::Bash, "sap.bash"),
    (Shell::Zsh, "_sap"),
    (Shell::Fish, "sap.fish"),
];

/// The man page's file name.
pub const MAN_PAGE: &str = "sap.1";

/// One shell's completion script.
#[must_use]
pub fn completions(shell: Shell) -> Vec<u8> {
    let mut command = Cli::command();
    let mut script = Vec::new();
    clap_complete::generate(shell, &mut command, "sap", &mut script);
    script
}

/// The man page's own sections, after the options: examples, the environment and the files (as
/// DESIGN.md §4.8 and §4.9 have them), in roff.
const MAN_SECTIONS: &str = r#".SH EXAMPLES
.TP
\fBsap\fR
Restore the last session, in full screen or inline
.TP
\fBsap ~/Music/Rush\fR
Play a folder inline
.TP
\fBsap intro.flac "Road Trip"\fR
Play a file, then the playlist named Road Trip
.TP
\fBsap \-s shuffle ~/Music/Blues\fR
Play a folder shuffled
.TP
\fBfd \-e flac | sap \-\fR
Play the paths piped in
.SH ENVIRONMENT
.TP
\fBSAP_CONFIG_DIR\fR
The config directory, instead of \fI~/.config/sap\fR
.TP
\fBSAP_LOG\fR
The log's levels, as \fBtracing\fR target directives (such as \fBwarn,sap_library=trace\fR), instead of the default
.TP
\fBXDG_CONFIG_HOME\fR, \fBXDG_DATA_HOME\fR, \fBXDG_STATE_HOME\fR, \fBXDG_CACHE_HOME\fR
Where the directories below are
.SH FILES
.TP
\fI~/.config/sap/config.toml\fR
The configuration, also edited in Settings
.TP
\fI~/.config/sap/themes/*.toml\fR
Your own themes
.TP
\fI~/.local/share/sap/library.db\fR
The library database
.TP
\fI~/Music/Playlists\fR
The playlist directory (\fBplaylists.dir\fR), or \fI~/.local/share/sap/playlists\fR without a music folder
.TP
\fI~/.local/state/sap/\fR
The preferences, the last session and its queue
.TP
\fI~/.local/state/sap/sap.log\fR
The log (\fB\-v\fR for more)
.TP
\fI~/.cache/sap/art/\fR
Artwork thumbnails, safe to delete
"#;

/// The man page, in roff.
///
/// # Errors
///
/// Never in practice: it's written to memory.
pub fn man_page() -> io::Result<Vec<u8>> {
    let man = clap_mangen::Man::new(Cli::command());
    let mut page = Vec::new();
    man.render_title(&mut page)?;
    man.render_name_section(&mut page)?;
    man.render_synopsis_section(&mut page)?;
    man.render_description_section(&mut page)?;
    man.render_options_section(&mut page)?;
    page.extend_from_slice(MAN_SECTIONS.as_bytes());
    man.render_version_section(&mut page)?;
    man.render_authors_section(&mut page)?;
    Ok(page)
}

/// Writes the completions into `dir/completions` and the man page into `dir/man`, making the
/// directories, and returns the files written.
///
/// # Errors
///
/// A directory or file can't be written.
pub fn write(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let completions_dir = dir.join("completions");
    let man_dir = dir.join("man");
    fs::create_dir_all(&completions_dir)?;
    fs::create_dir_all(&man_dir)?;
    let mut written = Vec::new();
    for (shell, name) in COMPLETIONS {
        let path = completions_dir.join(name);
        fs::write(&path, completions(shell))?;
        written.push(path);
    }
    let path = man_dir.join(MAN_PAGE);
    fs::write(&path, man_page()?)?;
    written.push(path);
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::{COMPLETIONS, completions, man_page, write};

    /// Every long option, which each completion script and the man page should name.
    const OPTIONS: [&str; 8] = [
        "--playlist",
        "--sort",
        "--fullscreen",
        "--inline",
        "--theme",
        "--no-art",
        "--config",
        "--verbose",
    ];

    #[test]
    fn each_shells_completions_name_the_options() {
        for (shell, _) in COMPLETIONS {
            let script = String::from_utf8(completions(shell)).unwrap();
            for option in OPTIONS {
                // zsh and fish write the option without its dashes in places, so look for the
                // name.
                let name = option.trim_start_matches('-');
                assert!(script.contains(name), "{shell}: no {option}");
            }
        }
    }

    #[test]
    fn the_man_page_names_sap_and_its_options() {
        let page = String::from_utf8(man_page().unwrap()).unwrap();
        assert!(page.starts_with(".ie"), "roff: {}", &page[..40]);
        assert!(page.contains(".TH sap 1"), "{page}");
        assert!(page.contains("terminal music player"));
        let sections: Vec<_> = page
            .lines()
            .filter_map(|line| line.strip_prefix(".SH "))
            .collect();
        assert_eq!(
            sections,
            [
                "NAME",
                "SYNOPSIS",
                "DESCRIPTION",
                "OPTIONS",
                "EXAMPLES",
                "ENVIRONMENT",
                "FILES",
                "VERSION",
                "AUTHORS"
            ]
        );
        for option in OPTIONS {
            // roff escapes each dash.
            let escaped = option.replace('-', "\\-");
            assert!(page.contains(&escaped), "no {option}");
        }
    }

    #[test]
    fn write_puts_the_completions_and_man_page_in_their_directories() {
        let dir = tempfile::tempdir().unwrap();
        let written = write(dir.path()).unwrap();
        let names: Vec<_> = written
            .iter()
            .map(|path| path.strip_prefix(dir.path()).unwrap().to_owned())
            .collect();
        assert_eq!(
            names,
            [
                "completions/sap.bash",
                "completions/_sap",
                "completions/sap.fish",
                "man/sap.1"
            ]
            .map(std::path::PathBuf::from)
        );
        assert!(
            written
                .iter()
                .all(|path| path.metadata().unwrap().len() > 0)
        );
    }
}
