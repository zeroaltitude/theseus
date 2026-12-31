//! Whether a folder is cargo's build output, by what is in it and never by its name.
//!
//! Every entry of the first two levels must be one cargo (or nextest) makes, from a closed list; a program or library
//! at a profile's top must be the file in `deps` (cargo links them) or have the `.d` cargo wrote for it. Below that,
//! the whole folder is walked: a repository, a link that leaves the root, another filesystem, or a directory that
//! cannot be read is a no. What the walk cannot tell is a file somebody put by hand under a name cargo would give it.

use std::collections::HashSet;
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// One build folder, and every inode in it: a program that has one open is using the folder, by whatever path.
#[derive(Debug)]
pub(super) struct Folder {
    pub path: PathBuf,
    pub dev: u64,
    pub inodes: HashSet<u64>,
}

type Is<T> = Result<T, String>;

const PROFILE_DIRS: [&str; 5] = [".fingerprint", "build", "deps", "examples", "incremental"];
const LOCKS: [&str; 3] = [".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock"];
const TAG: &str = "Signature: 8a477f597d28d172789f06886806bc55";

fn cannot(p: &Path, e: std::io::Error) -> String {
    format!("{} could not be read ({e})", p.display())
}

fn meta(p: &Path) -> Is<Metadata> {
    p.symlink_metadata().map_err(|e| cannot(p, e))
}

/// A directory's entries: name, path, and what each is, a link not followed.
fn entries(dir: &Path) -> Is<Vec<(String, PathBuf, Metadata)>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).map_err(|e| cannot(dir, e))? {
        let p = e.map_err(|e| cannot(dir, e))?.path();
        let name = p.file_name().and_then(|n| n.to_str());
        let name = name.ok_or_else(|| odd(&p))?.to_string();
        let m = meta(&p)?;
        out.push((name, p, m));
    }
    Ok(out)
}

fn odd(p: &Path) -> String {
    format!("{} is not something cargo puts there", p.display())
}

fn starts(p: &Path, with: &str) -> Is<bool> {
    use std::io::Read;
    let mut head = Vec::new();
    let f = std::fs::File::open(p).map_err(|e| cannot(p, e))?;
    f.take(with.len() as u64)
        .read_to_end(&mut head)
        .map_err(|e| cannot(p, e))?;
    Ok(head == with.as_bytes())
}

/// Whether `name` carries the hash cargo ends a unit's name with: `serde-0123456789abcdef`, then nothing or a suffix.
fn hashed(name: &str) -> bool {
    name.match_indices('-').any(|(i, _)| {
        let rest = &name.as_bytes()[i + 1..];
        let hex = |c: &u8| c.is_ascii_digit() || (b'a'..=b'f').contains(c);
        rest.len() >= 16 && rest[..16].iter().all(hex) && matches!(rest.get(16), None | Some(b'.'))
    })
}

impl Folder {
    /// `path`, a direct child of `root` (both resolved), read as cargo's output, or why it is not.
    pub fn read(root: &Path, path: &Path, me: u32, until: Instant) -> Is<Self> {
        let (at, m) = (meta(root)?, meta(path)?);
        if !m.is_dir() {
            return Err(format!("{} is not a real directory", path.display()));
        }
        if m.uid() != me || m.dev() != at.dev() {
            return Err(format!(
                "{} is another user's, or another filesystem",
                path.display()
            ));
        }
        cargos(path)?;
        let mut f = Self {
            path: path.to_path_buf(),
            dev: m.dev(),
            inodes: HashSet::from([m.ino()]),
        };
        f.walk(root, until)?;
        Ok(f)
    }

    fn walk(&mut self, root: &Path, until: Instant) -> Is<()> {
        let mut dirs = vec![self.path.clone()];
        while let Some(dir) = dirs.pop() {
            if Instant::now() > until {
                return Err(format!("{} took too long to read", self.path.display()));
            }
            for e in std::fs::read_dir(&dir).map_err(|e| cannot(&dir, e))? {
                let e = e.map_err(|e| cannot(&dir, e))?;
                let p = e.path();
                let m = e.metadata().map_err(|e| cannot(&p, e))?;
                if e.file_name() == ".git" {
                    return Err(format!("{} is a repository", dir.display()));
                }
                if m.dev() != self.dev {
                    return Err(format!("{} is another filesystem", p.display()));
                }
                let kind = m.file_type();
                if kind.is_symlink() {
                    let inside = p.canonicalize().is_ok_and(|to| to.starts_with(root));
                    if !inside {
                        return Err(format!("{} is a link out of the build root", p.display()));
                    }
                } else if kind.is_dir() {
                    dirs.push(p);
                } else if !kind.is_file() {
                    return Err(odd(&p));
                }
                self.inodes.insert(m.ino());
            }
        }
        Ok(())
    }
}

/// Whether the first levels of `dir` are cargo's: what `rustc` answered, at least one profile, and nothing else.
fn cargos(dir: &Path) -> Is<()> {
    let info = dir.join(".rustc_info.json");
    if !meta(&info).is_ok_and(|m| m.is_file()) || !starts(&info, "{\"rustc_fingerprint\":")? {
        return Err(format!(
            "{} holds no record of a cargo build",
            dir.display()
        ));
    }
    let mut profiles = 0;
    for (name, p, m) in entries(dir)? {
        match name.as_str() {
            ".rustc_info.json" => {}
            "CACHEDIR.TAG" if m.is_file() && starts(&p, TAG)? => {}
            // A build's temporary directory, by convention: anything may be in it, so only an empty one is known.
            "tmp" if m.is_dir() && entries(&p)?.is_empty() => {}
            "nextest" if m.is_dir() => nextest(&p)?,
            _ if m.is_dir() && p.join(".fingerprint").is_dir() => {
                profile(&p)?;
                profiles += 1;
            }
            // `<target triple>/<profile>`.
            _ if m.is_dir() && name.contains('-') => {
                for (name, p, m) in entries(&p)? {
                    match name.as_str() {
                        "CACHEDIR.TAG" if m.is_file() && starts(&p, TAG)? => {}
                        _ if m.is_dir() => {
                            profile(&p)?;
                            profiles += 1;
                        }
                        _ => return Err(odd(&p)),
                    }
                }
            }
            _ => return Err(odd(&p)),
        }
    }
    match profiles {
        0 => Err(format!("{} holds no cargo profile", dir.display())),
        _ => Ok(()),
    }
}

/// `nextest/<profile>/junit.xml`, and nothing else.
fn nextest(dir: &Path) -> Is<()> {
    for (_, p, m) in entries(dir)? {
        if !m.is_dir() {
            return Err(odd(&p));
        }
        for (name, p, m) in entries(&p)? {
            if name != "junit.xml" || !m.is_file() {
                return Err(odd(&p));
            }
        }
    }
    Ok(())
}

/// One profile's directory (`debug`).
fn profile(dir: &Path) -> Is<()> {
    let (mut units, mut tops) = (HashSet::new(), Vec::new());
    let mut seen = HashSet::new();
    for (name, p, m) in entries(dir)? {
        if let Some(known) = PROFILE_DIRS.iter().find(|d| **d == name) {
            if !m.is_dir() {
                return Err(odd(&p));
            }
            seen.insert(*known);
            for (name, p, m) in entries(&p)? {
                match *known {
                    "deps" | "examples" => {
                        units.insert(m.ino());
                    }
                    _ if !m.is_dir() => return Err(odd(&p)),
                    _ => {}
                }
                // An example is linked beside its hashed name, and an incremental directory has a hash of its own.
                if ["deps", "build", ".fingerprint"].contains(known) && !hashed(&name) {
                    return Err(odd(&p));
                }
            }
        } else if !m.is_file() {
            return Err(odd(&p));
        } else if !LOCKS.contains(&name.as_str()) {
            tops.push((name, p, m));
        }
    }
    if !seen.contains(".fingerprint") || !seen.contains("deps") {
        return Err(format!("{} is not a cargo profile", dir.display()));
    }
    for (name, p, m) in tops {
        // A `.d` says what it is for: the path of a file beside it, then a colon.
        let (made, d) = match name.ends_with(".d") {
            true => (p.with_extension(""), p.clone()),
            false => (p.clone(), p.with_extension("d")),
        };
        let written = || starts(&d, &made.display().to_string().replace(' ', "\\ "));
        if !units.contains(&m.ino()) && !(meta(&d).is_ok_and(|m| m.is_file()) && written()?) {
            return Err(odd(&p));
        }
    }
    Ok(())
}
