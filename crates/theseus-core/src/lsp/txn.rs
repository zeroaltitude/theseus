//! An all-or-nothing write of several files (build 263, item 6: `lsp.rename`): every file's new
//! text is written to a temporary file beside it first; only when all of them are written is each
//! renamed into place, in order, keeping the list of those replaced. A failure while the
//! temporary files are written leaves every file as it was (the temporary ones removed); a
//! failure partway through the renames puts every file already replaced back from its
//! before-text, newest first, and says so (and names any it could not put back).

use std::path::{Path, PathBuf};

/// One file of the write: its path, the text the plan read, the text to write.
pub struct One<'a> {
    pub path: &'a Path,
    pub before: &'a str,
    pub after: &'a str,
}

/// The temporary file beside `path` that holds its new text.
fn temporary(path: &Path, n: usize) -> PathBuf {
    let dir = path.parent().unwrap_or(Path::new("."));
    dir.join(format!(
        ".{}.theseus-txn-{}-{n}",
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        std::process::id()
    ))
}

/// The new text in a temporary file beside `path`, synced, with `path`'s permissions.
fn stage(path: &Path, tmp: &Path, after: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(tmp)?;
    f.write_all(after.as_bytes())?;
    f.sync_all()?;
    let meta = std::fs::metadata(path)?;
    std::fs::set_permissions(tmp, meta.permissions())
}

/// Write every file of `files`, all or none: the paths written, in order, or why not, in a
/// sentence that says what was left as it was. `rename` moves a temporary file into place
/// (`std::fs::rename`; a test's stand-in fails one).
pub fn write_all(
    files: &[One<'_>],
    umask: Option<u32>,
    rename: &dyn Fn(&Path, &Path) -> std::io::Result<()>,
) -> Result<Vec<PathBuf>, String> {
    let mut staged: Vec<PathBuf> = Vec::new();
    for (n, f) in files.iter().enumerate() {
        let tmp = temporary(f.path, n);
        if let Err(e) = stage(f.path, &tmp, f.after) {
            let _ = std::fs::remove_file(&tmp);
            for t in &staged {
                let _ = std::fs::remove_file(t);
            }
            return Err(format!(
                "{} could not be written ({e}): nothing was written, every file is as it was",
                f.path.display()
            ));
        }
        staged.push(tmp);
    }
    let mut done: Vec<usize> = Vec::new();
    for (n, f) in files.iter().enumerate() {
        if let Err(e) = rename(&staged[n], f.path) {
            for t in &staged[n..] {
                let _ = std::fs::remove_file(t);
            }
            return Err(rolled_back(files, &done, f.path, &e, umask));
        }
        done.push(n);
    }
    Ok(files.iter().map(|f| f.path.to_path_buf()).collect())
}

/// Every file of `done` put back from its before-text, newest first, and the sentence that says
/// so: the write stopped at `at`.
fn rolled_back(
    files: &[One<'_>],
    done: &[usize],
    at: &Path,
    e: &std::io::Error,
    umask: Option<u32>,
) -> String {
    let mut back = Vec::new();
    let mut lost = Vec::new();
    for &n in done.iter().rev() {
        let f = &files[n];
        match theseus_tools::fs::write_atomic(f.path, f.before.as_bytes(), umask) {
            Ok(()) => back.push(f.path.display().to_string()),
            Err(e) => lost.push(format!("{} ({e})", f.path.display())),
        }
    }
    let mut s = format!("the write stopped at {} ({e})", at.display());
    s.push_str(&match back.len() {
        0 => "; no file had been replaced, so every file is as it was".to_string(),
        1 => format!(
            "; the 1 file already replaced was put back from its before-text: {}",
            back[0]
        ),
        n => format!(
            "; the {n} files already replaced were put back from their before-text: {}",
            back.join(", ")
        ),
    });
    if !lost.is_empty() {
        s.push_str(&format!(
            "; these could NOT be put back and hold the new text: {}",
            lost.join(", ")
        ));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn three(d: &Path) -> Vec<(PathBuf, String, String)> {
        ["a", "b", "c"]
            .iter()
            .map(|n| {
                let p = d.join(format!("{n}.fake"));
                std::fs::write(&p, format!("old {n}\n")).unwrap();
                (p, format!("old {n}\n"), format!("new {n}\n"))
            })
            .collect()
    }

    fn ones(v: &[(PathBuf, String, String)]) -> Vec<One<'_>> {
        v.iter()
            .map(|(p, b, a)| One {
                path: p,
                before: b,
                after: a,
            })
            .collect()
    }

    fn left(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(d)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    /// All three written, no temporary file left.
    #[test]
    fn every_file_is_written() {
        let d = tempfile::tempdir().unwrap();
        let v = three(d.path());
        let wrote = write_all(&ones(&v), None, &|a, b| std::fs::rename(a, b)).unwrap();
        assert_eq!(wrote.len(), 3);
        for (p, _, after) in &v {
            assert_eq!(&std::fs::read_to_string(p).unwrap(), after);
        }
        assert_eq!(left(d.path()), ["a.fake", "b.fake", "c.fake"]);
    }

    /// The middle file's rename fails: the first, already replaced, is put back from its
    /// before-text, the last never changed, no temporary file is left, and the error says so.
    #[test]
    fn a_failure_in_the_middle_puts_back_what_was_replaced() {
        let d = tempfile::tempdir().unwrap();
        let v = three(d.path());
        let middle = v[1].0.clone();
        let e = write_all(&ones(&v), None, &|a, b| {
            if b == middle {
                return Err(std::io::Error::from_raw_os_error(libc::EACCES));
            }
            std::fs::rename(a, b)
        })
        .unwrap_err();
        for (p, before, _) in &v {
            assert_eq!(&std::fs::read_to_string(p).unwrap(), before, "{e}");
        }
        assert!(e.contains("stopped at") && e.contains("b.fake"), "{e}");
        assert!(
            e.contains("the 1 file already replaced was put back"),
            "{e}"
        );
        assert!(e.contains("a.fake"), "{e}");
        assert_eq!(left(d.path()), ["a.fake", "b.fake", "c.fake"]);
    }

    /// The middle file lives in a directory no one may write: its new text cannot be staged, so
    /// nothing is written at all (no rename runs), and no temporary file is left.
    #[test]
    fn an_unwritable_file_in_the_middle_writes_nothing() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return; // root writes anywhere: nothing to show
        }
        let d = tempfile::tempdir().unwrap();
        let mut v = three(d.path());
        let sub = d.path().join("held");
        std::fs::create_dir(&sub).unwrap();
        let p = sub.join("b.fake");
        std::fs::write(&p, "old b\n").unwrap();
        v[1].0 = p;
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o555)).unwrap();
        let e = write_all(&ones(&v), None, &|a, b| std::fs::rename(a, b)).unwrap_err();
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(e.contains("nothing was written"), "{e}");
        for (p, before, _) in &v {
            assert_eq!(&std::fs::read_to_string(p).unwrap(), before);
        }
        assert_eq!(left(d.path()), ["a.fake", "b.fake", "c.fake", "held"]);
        assert_eq!(left(&sub), ["b.fake"]);
    }
}
