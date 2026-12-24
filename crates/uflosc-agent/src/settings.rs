// SPDX-License-Identifier: AGPL-3.0-or-later
//! The settings an agent can apply. Each one is written here by hand: what is not here, a cloud cannot do to a
//! machine. Here: the SSH public keys let in, in a marked part of `~/.ssh/authorized_keys` – every other line of
//! the file stays as it is. In [`crate::link`]: the way into the machine's networks.

use std::{
    fs,
    io::{self, Write},
    path::Path,
};

use uflosc_protocol::Settings;

const BEGIN: &str = "# uflosc begin – this part is written by uflosc-agent";
const END: &str = "# uflosc end";

/// The file with these lines in the marked part, and everything else as it was.
pub fn marked(before: &str, ours: &[String]) -> String {
    let mut inside = false;
    let mut lines: Vec<&str> = Vec::new();
    for line in before.lines() {
        match line {
            BEGIN => inside = true,
            END if inside => inside = false,
            _ if !inside => lines.push(line),
            _ => {}
        }
    }
    if !ours.is_empty() {
        lines.push(BEGIN);
        lines.extend(ours.iter().map(String::as_str));
        lines.push(END);
    }
    let mut text = lines.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    text
}

/// Writes a file at once, readable by its owner only.
pub fn write_private(path: &Path, content: &[u8]) -> io::Result<()> {
    let folder = path.parent().ok_or_else(|| io::Error::other("a file without a folder"))?;
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)?;
    let new = path.with_extension("uflosc-new");
    let _ = fs::remove_file(&new);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&new)?;
    file.write_all(content)?;
    file.sync_all()?;
    fs::rename(new, path)
}

/// Brings the machine to the settings, but for its link ([`crate::link`]); does nothing where it is there already.
pub fn apply(settings: &Settings, home: &Path) -> io::Result<()> {
    if settings.ssh_keys.iter().any(|key| key.chars().any(char::is_control)) {
        return Err(io::Error::other("a key with a line break"));
    }
    let path = home.join(".ssh/authorized_keys");
    let before = match fs::read_to_string(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        read => read?,
    };
    let after = marked(&before, &settings.ssh_keys);
    if after == before { Ok(()) } else { write_private(&path, after.as_bytes()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_keys_stay() {
        let mine = "ssh-ed25519 mine\n";
        let both = marked(mine, &["ssh-ed25519 cloud".into()]);
        assert_eq!(both, format!("{mine}{BEGIN}\nssh-ed25519 cloud\n{END}\n"));
        assert_eq!(marked(&both, &["ssh-ed25519 cloud".into()]), both);
        assert_eq!(marked(&both, &[]), mine);
        assert_eq!(marked("", &[]), "");
    }
}
