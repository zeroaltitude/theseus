//! The light mask (2026-12-05; the owner's yes of 09:53 to the design of 09:40). A shell child at
//! L0, a `proc.run` job's command or a terminal's program, starts in a user and mount namespace of
//! its own. In it, each path it is told to hide (Theseus's floor, the daemon's socket, the owner's
//! terminal multiplexers' control sockets) is covered: an empty read-only directory over a
//! directory, an empty read-only file over anything else. Nothing else of L1 is applied: the
//! network, writes elsewhere and `/proc` are as at L0, and the child runs as the operator's own uid
//! and gid. Since the gate reads no command line (the same day), this is what keeps a shell's
//! command from reading Theseus's own state, whatever the command says.
//!
//! How, in the child, between its clone (or fork) and its exec:
//! 1. `unshare(CLONE_NEWUSER | CLONE_NEWNS)`, `setgroups` denied, the uid and the gid each mapped
//!    to itself, and `/` made recursively private, so no mount of the host reaches the child after
//!    it starts and none of its own leaves it;
//! 2. each veil (below), so the covers after it are made on what it shows; then a small tmpfs on
//!    the first directory to hide, an empty file made in it and bound read-only over each file to
//!    hide, then unlinked, and that tmpfs made read-only: the first directory's cover. A fresh
//!    read-only tmpfs over each other directory;
//! 3. the working directory taken again, under the covers (`/` if it is hidden), so the child
//!    keeps no hold on a directory under one; `PR_SET_NO_NEW_PRIVS` (no setuid program and no file
//!    capability raises the child again), then the exec, which drops every capability the
//!    namespace gave, since the uid is not 0 in it. So the child cannot unmount a cover; a namespace it makes of its own gets the covers
//!    locked (`MNT_LOCKED`), so it cannot lift one there either; and `/proc/<pid>/root` of a
//!    process outside is refused, being another user namespace's.
//!
//! A directory the spec calls private (`MaskSpec::private`: the owner's runtime directory, tmux's)
//! gets a fresh, empty, WRITABLE tmpfs instead: what the owner's services keep there is hidden, and
//! the child may make its own (a lock, a server's socket) where nothing of the owner's is.
//!
//! A directory the spec veils (`MaskSpec::veil`, issue 77 line 1: another agent's home, which holds
//! its credentials beside a workspace a job may work in) is shown but for some of its entries: a
//! fresh tmpfs over it, and each entry it shows bound back into it from the real directory, through
//! a descriptor of it taken before the tmpfs (a directory, a file, or a link made again); every other
//! entry, a socket, and one made after the child starts are not there. The cover is the directory's,
//! so the owner's program replacing a hidden file by a rename does not lift it, as it lifts a file's
//! own cover (a mount on a path another namespace renames over or unlinks is detached).
//!
//! A door (`MaskSpec::doors`, issue 79) is a socket the daemon serves, shown inside one of those
//! private directories: the signing door, which a job's gpg finds where it looks for the owner's
//! gpg-agent, and which passes on only what signing needs (`theseus_core::signing`). The child takes
//! the door's socket by an `O_PATH` descriptor right after its namespaces are made, before any
//! cover can hide where it is, and binds it once the private directories are made, the directories
//! between made its own (0700). The descriptor is bound only when it is the daemon's socket itself:
//! opened without following a link in its last part, and of the device and inode the daemon
//! recorded when it bound it (`MaskDoor::dev`, `ino`), so a path swapped since, for another socket or
//! a link to one, shows the child nothing (review r1's B1). A door that cannot be made is passed
//! over: the child starts without it, as it would with no door, since a door is something a job may
//! use, never a cover.
//!
//! A path is hidden wherever the child could see it ([`Mounts::exposures`]): the same directory or
//! file seen through another mount of its filesystem (WSL shows its root filesystem a second time
//! at `/mnt/wslg/distro`), a mount elsewhere whose root is a part of it (a bind of a file or a
//! directory inside it), and the same for each filesystem mounted below it.
//!
//! What it does not do: signals still reach the daemon (the same uid); a path that does not exist
//! when the child starts is not covered if it appears later (a bind needs a target); and a daemon
//! that runs as root gets no mask, since root keeps every capability over its own namespace
//! ([`ROOT_REFUSED`]): the job does not start.
//!
//! Everything the child does is a raw system call on memory made before ([`Mask::new`]): nothing
//! is allocated there.

use std::ffi::{CStr, CString};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// What a wrapper is told to hide (`--mask <json>`): absolute paths, nothing else.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MaskSpec {
    /// Covered read-only: an empty directory over a directory, an empty file over anything else.
    pub hide: Vec<PathBuf>,
    /// Directories covered by an empty, writable tmpfs of the child's own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub private: Vec<PathBuf>,
    /// Directories shown but for some of their entries ([`Veil`]), made before every other cover.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub veil: Vec<Veil>,
    /// Sockets the daemon serves, each bound inside one of `private` once it is made
    /// ([`MaskDoor`]); at most [`MAX_DOORS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub doors: Vec<MaskDoor>,
    /// Paths held in place, each bound onto itself before any other cover (issue 79, the final
    /// read's B1): a file shown as it is but read-only, a directory as it is and as writable as it
    /// was. A mount point can be neither renamed nor removed in the child's namespace (EBUSY), so
    /// no job can write a pinned file, nor put another file or directory in a pinned one's place,
    /// nor move a pinned directory away with the covers inside it. Every other place either is seen
    /// at is pinned the same way.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pin: Vec<PathBuf>,
    /// Paths shown as they are and read-only, each bound onto itself (its own mounts with it) and
    /// that bind made read-only, after the veils and before every cover (issue 96: a self build's
    /// view of the loop's git directory and of main's gate, which the daemon reads after the
    /// build). Every other place one is seen at is made read-only the same way. A mount below one
    /// keeps its own flags: name it too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read_only: Vec<PathBuf>,
    /// Directories whose writes vanish with the child (issue 96, review r1's B2: what L1's overlays
    /// gave a self build): an overlay of the directory over itself, its upper layer in the
    /// [`Overlay::scratch`] the caller made for this child alone, after the veils and before the
    /// read-only binds. Every other place the directory is seen at is made read-only. Where the
    /// overlay cannot be mounted, the directory is shown read-only instead: never writable.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overlay: Vec<Overlay>,
}

/// A directory whose writes land in `scratch` and vanish with it (`MaskSpec::overlay`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Overlay {
    /// The directory, absolute.
    pub dir: PathBuf,
    /// An empty directory of this child's alone, on a filesystem that takes user extended
    /// attributes: the overlay's upper and work directories are made in it.
    pub scratch: PathBuf,
}

/// A directory shown but for some of its entries (issue 77, line 1): a read-only tmpfs over it,
/// into which each entry `show` names is bound back from the real directory as it is (a directory
/// or a file, writable as it was; a link made again with its target). Any other entry is not there,
/// nor one made after the child starts, nor anything that is not a directory, a file or a link (a
/// socket). Every other place the directory is seen at is covered whole.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Veil {
    /// The directory, absolute.
    pub dir: PathBuf,
    /// The names of the entries shown, one path component each.
    pub show: Vec<PathBuf>,
}

/// A socket the daemon serves (`from`, its path in the daemon's view), shown to the child at `at`,
/// which is inside one of the spec's private directories: the directories between are made the
/// child's own (0700), and the socket is bound over an empty file made there. `dev` and `ino` are
/// the socket file's own, as the daemon read them once it had bound it: the child binds nothing
/// else.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MaskDoor {
    pub from: PathBuf,
    pub at: PathBuf,
    pub dev: u64,
    pub ino: u64,
}

/// A `stat` field as the spec's u64: the same type on the targets built here, not by definition.
fn wide<T: Into<u64>>(n: T) -> u64 {
    n.into()
}

/// How many doors one child gets, at most: the child holds their descriptors on its stack.
pub const MAX_DOORS: usize = 4;

/// Why a daemon that runs as root starts no masked child.
pub const ROOT_REFUSED: &str = "the daemon runs as root, who keeps every capability over a \
     namespace of its own, so the mask over Theseus's own state could not hold: run theseusd as \
     an ordinary user";

/// Why no mask can be made for a daemon of `uid`, or None.
pub fn refusal(uid: libc::uid_t) -> Option<&'static str> {
    (uid == 0).then_some(ROOT_REFUSED)
}

/// Why no mask can be made in this process at all, or None.
pub fn refused_here() -> Option<&'static str> {
    // SAFETY: geteuid cannot fail.
    refusal(unsafe { libc::geteuid() })
}

/// The step of the mask that failed in the child, as its spawn reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Namespaces = 1,
    Setgroups,
    UidMap,
    GidMap,
    Private,
    Stage,
    Empty,
    File,
    Dir,
    NoNewPrivs,
    Own,
    Veil,
    Shown,
    Pin,
    ReadOnly,
    Overlay,
}

impl Step {
    pub fn from_code(n: i32) -> Option<Step> {
        use Step::*;
        [
            Namespaces, Setgroups, UidMap, GidMap, Private, Stage, Empty, File, Dir, NoNewPrivs,
            Own, Veil, Shown, Pin, ReadOnly, Overlay,
        ]
        .into_iter()
        .find(|s| *s as i32 == n)
    }

    /// What it was doing, in words.
    pub fn doing(self) -> &'static str {
        match self {
            Step::Namespaces => "making its user and mount namespace",
            Step::Setgroups => "denying setgroups",
            Step::UidMap => "mapping the uid",
            Step::GidMap => "mapping the gid",
            Step::Private => "making its mounts private",
            Step::Stage => "mounting the first cover",
            Step::Empty => "making the empty file",
            Step::File => "covering a file",
            Step::Dir => "covering a directory",
            Step::NoNewPrivs => "setting no_new_privs",
            Step::Own => "mounting a directory of its own",
            Step::Veil => "veiling a directory",
            Step::Shown => "showing a veiled directory's entry",
            Step::Pin => "holding a path in place",
            Step::ReadOnly => "showing a path read-only",
            Step::Overlay => "overlaying a directory",
        }
    }
}

/// A mask made ready before the clone: the child only reads it.
#[derive(Debug)]
pub struct Mask {
    uid_map: CString,
    gid_map: CString,
    /// The first directory to hide: a tmpfs is mounted there, the empty file each file's cover
    /// is bound from is made in it, and then it is made read-only.
    stage: Option<CString>,
    /// `<stage>/.theseus-mask`, when there is a file to cover.
    empty: Option<CString>,
    dirs: Vec<CString>,
    files: Vec<CString>,
    /// The directories given an empty, writable tmpfs of the child's own.
    own: Vec<CString>,
    /// The veils, in the spec's order, each made before any other cover.
    veils: Vec<Veiled>,
    /// The working directory the child takes again once the covers are made.
    cwd: Option<CString>,
    /// The doors, bound once `own` is made ([`MAX_DOORS`] at most).
    doors: Vec<Door>,
    /// The paths held in place, each with whether it is a directory, before any other cover.
    pins: Vec<(CString, bool)>,
    /// Every path held in place, each alias included, for the tests.
    pub pinned: Vec<PathBuf>,
    /// The paths shown read-only, each alias included, made after the veils.
    read_only: Vec<CString>,
    /// Every path shown read-only, each alias included, for the job's record and the tests.
    pub read_only_at: Vec<PathBuf>,
    /// The overlays: each directory and its mount's options, made after the veils.
    overlays: Vec<(CString, CString)>,
    /// Every directory overlaid, for the job's record and the tests.
    pub overlaid: Vec<PathBuf>,
    /// Every path covered, each alias included, for the job's record and the tests.
    pub covered: Vec<PathBuf>,
    /// Where each door is shown in the child, for the tests.
    pub shown: Vec<PathBuf>,
}

/// A door made ready before the clone.
#[derive(Debug)]
struct Door {
    /// The daemon's socket, opened `O_PATH` in the child before any cover.
    from: CString,
    /// The directories to make between the private directory and `at`, outermost first.
    dirs: Vec<CString>,
    at: CString,
    /// The socket file's device and inode, as the daemon bound it.
    dev: u64,
    ino: u64,
}

impl Door {
    /// `d`, when its socket is there and `at` is inside one of `private` (as given, or as made
    /// canonical: the door is bound under the canonical path, where the tmpfs is mounted), with no
    /// `.` or `..` in what is below it. None otherwise: that door is not made.
    fn new(d: &MaskDoor, private: &[(PathBuf, PathBuf)]) -> io::Result<Option<Door>> {
        let Some((from, false)) = there(&d.from) else {
            return Ok(None);
        };
        let Some((root, rest)) = private.iter().find_map(|(given, real)| {
            let rest =
                d.at.strip_prefix(given)
                    .or_else(|_| d.at.strip_prefix(real))
                    .ok()?;
            Some((real, rest.to_path_buf()))
        }) else {
            return Ok(None);
        };
        let plain = rest
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
        if !plain || rest.as_os_str().is_empty() {
            return Ok(None);
        }
        let mut dirs = Vec::new();
        let mut at = root.clone();
        let parts: Vec<_> = rest.components().collect();
        for (i, part) in parts.iter().enumerate() {
            at.push(part);
            if i + 1 < parts.len() {
                dirs.push(c(&at)?);
            }
        }
        Ok(Some(Door {
            from: c(&from)?,
            dirs,
            at: c(&at)?,
            dev: d.dev,
            ino: d.ino,
        }))
    }

    /// The door's socket opened `O_PATH` in the child, its last part never followed as a link, or
    /// -1 when what is there is not the daemon's socket itself (a socket of another device or
    /// inode, a link, anything else).
    ///
    /// # Safety
    /// In the child, as [`Mask::apply`]: raw system calls on what `new` made.
    unsafe fn open(&self) -> libc::c_int {
        let flags = libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        let fd = libc::open(self.from.as_ptr(), flags);
        if fd < 0 {
            return -1;
        }
        let mut st: libc::stat = std::mem::zeroed();
        let it = libc::fstat(fd, &mut st) == 0
            && st.st_mode & libc::S_IFMT == libc::S_IFSOCK
            && wide(st.st_dev) == self.dev
            && wide(st.st_ino) == self.ino;
        if !it {
            libc::close(fd);
            return -1;
        }
        fd
    }
}

/// A veil made ready: the directory, its tmpfs's options, and what is shown in it.
#[derive(Debug)]
struct Veiled {
    dir: CString,
    data: CString,
    shown: Vec<Shown>,
}

/// An entry a veil shows: its name in the directory, its path, and what it is.
#[derive(Debug)]
struct Shown {
    name: CString,
    at: CString,
    kind: Kind,
}

#[derive(Debug)]
enum Kind {
    Dir,
    File,
    /// A link, made again in the veil with this target.
    Link(CString),
}

/// The covers a spec comes to, each path once.
#[derive(Default)]
struct Covers {
    dirs: Vec<PathBuf>,
    files: Vec<PathBuf>,
    own: Vec<PathBuf>,
}

impl Covers {
    fn add(&mut self, at: PathBuf, is_dir: bool) {
        let list = if is_dir {
            &mut self.dirs
        } else {
            &mut self.files
        };
        if !list.contains(&at) {
            list.push(at);
        }
    }
}

/// An overlay's directory and options, the directories, and their other places.
type Overlays = (Vec<(CString, CString)>, Vec<PathBuf>, Vec<PathBuf>);

/// The overlays of `wanted` whose directories are there, made ready: each directory's mount options
/// (its upper and work directories made in its scratch now), the directories, and every other place
/// one is seen at, which the child sees read-only. A path that would not read back from the options
/// (a `,`, a `:` or a `\\` in it) is an error: no option is guessed.
fn overlays_of(wanted: &[Overlay], mounts: &Mounts) -> io::Result<Overlays> {
    let (mut made, mut dirs, mut aliases) = (Vec::new(), Vec::new(), Vec::new());
    for o in wanted
        .iter()
        .filter(|o| o.dir.is_absolute() && o.scratch.is_absolute())
    {
        let Some((real, true)) = there(&o.dir) else {
            continue;
        };
        let (upper, work) = (o.scratch.join("upper"), o.scratch.join("work"));
        std::fs::create_dir_all(&upper)?;
        std::fs::create_dir_all(&work)?;
        for p in [&real, &upper, &work] {
            let t = p.to_string_lossy();
            if t.contains([',', ':', '\\']) {
                return Err(io::Error::other(format!(
                    "{} cannot be named in an overlay's options",
                    p.display()
                )));
            }
        }
        let data = format!(
            "lowerdir={},upperdir={},workdir={},userxattr",
            real.display(),
            upper.display(),
            work.display()
        );
        made.push((
            c(&real)?,
            CString::new(data).map_err(|_| io::Error::other("a NUL byte"))?,
        ));
        aliases.extend(mounts.exposed(&real).into_iter().map(|(p, _)| p));
        dirs.push(real);
    }
    Ok((made, dirs, aliases))
}

/// An overlay of `dir` over itself with `data`'s layers: what the child writes there lands in the
/// upper layer, and the directory itself is unchanged.
unsafe fn overlay(dir: &CStr, data: &CStr) -> Result<(), libc::c_int> {
    let flags = libc::MS_NOSUID | libc::MS_NODEV;
    match libc::mount(
        c"overlay".as_ptr(),
        dir.as_ptr(),
        c"overlay".as_ptr(),
        flags,
        data.as_ptr().cast(),
    ) {
        0 => Ok(()),
        _ => Err(errno()),
    }
}

/// Each of `paths` that is there, made canonical, and every other place it is seen at
/// ([`Mounts::exposed`]), each once, with whether it is a directory: what a pin or a read-only bind
/// is made at.
fn every_place(paths: &[PathBuf], mounts: &Mounts) -> Vec<(PathBuf, bool)> {
    let mut out: Vec<(PathBuf, bool)> = Vec::new();
    for p in paths.iter().filter(|p| p.is_absolute()) {
        let Some((real, is_dir)) = there(p) else {
            continue;
        };
        for at in std::iter::once((real.clone(), is_dir)).chain(mounts.exposed(&real)) {
            if !out.contains(&at) {
                out.push(at);
            }
        }
    }
    out
}

/// `p` made canonical, when it is there and is not `/`, and whether it is a directory.
fn there(p: &Path) -> Option<(PathBuf, bool)> {
    let real = std::fs::canonicalize(p).ok()?;
    let meta = std::fs::metadata(&real).ok()?;
    (real != Path::new("/")).then_some((real, meta.is_dir()))
}

fn c(p: &Path) -> io::Result<CString> {
    CString::new(p.as_os_str().as_bytes()).map_err(|_| io::Error::other("a path holds a NUL byte"))
}

impl Mask {
    /// The mask of `spec`: each path to hide that is there now, as a directory or as anything else,
    /// each private directory that is there, and every other place either is seen at
    /// ([`Mounts::exposed`]), covered read-only. A path that is not there has nothing to hide, and
    /// `/` is never covered. An error when this process is root ([`ROOT_REFUSED`]), or when there
    /// are files to cover and no directory to make their empty file in.
    pub fn new(spec: &MaskSpec) -> io::Result<Mask> {
        if let Some(why) = refused_here() {
            return Err(io::Error::other(why));
        }
        // SAFETY: neither can fail.
        let (uid, gid) = unsafe { (libc::geteuid(), libc::getegid()) };
        let mounts = Mounts::read();
        let mut covers = Covers::default();
        let (veils, veiled) = veils_of(spec, &mounts, &mut covers)?;
        let pinned = every_place(&spec.pin, &mounts);
        let (overlays, overlaid, aliases) = overlays_of(&spec.overlay, &mounts)?;
        let read_only: Vec<PathBuf> = every_place(&spec.read_only, &mounts)
            .into_iter()
            .map(|(p, _)| p)
            .chain(aliases)
            .collect();
        for p in spec.hide.iter().filter(|p| p.is_absolute()) {
            let Some((real, is_dir)) = there(p) else {
                continue;
            };
            covers.add(real.clone(), is_dir);
            for (at, is_dir) in mounts.exposed(&real) {
                covers.add(at, is_dir);
            }
        }
        let mut private: Vec<(PathBuf, PathBuf)> = Vec::new();
        for p in spec.private.iter().filter(|p| p.is_absolute()) {
            let Some((real, true)) = there(p) else {
                continue;
            };
            for (at, is_dir) in mounts.exposed(&real) {
                covers.add(at, is_dir);
            }
            private.push((p.clone(), real.clone()));
            if !covers.own.contains(&real) {
                covers.own.push(real);
            }
        }
        let mut doors = Vec::new();
        for d in spec.doors.iter().take(MAX_DOORS) {
            if let Some(door) = Door::new(d, &private)? {
                doors.push(door);
            }
        }
        let shown = doors
            .iter()
            .map(|d| PathBuf::from(std::ffi::OsStr::from_bytes(d.at.as_bytes())))
            .collect();
        let Covers { dirs, files, own } = covers;
        let cwd = std::env::current_dir().ok().map(|d| c(&d)).transpose()?;
        let stage = dirs.first().cloned();
        if !files.is_empty() && stage.is_none() {
            return Err(io::Error::other(
                "the mask has files to cover and no directory to make their cover in",
            ));
        }
        let empty = match (&stage, files.is_empty()) {
            (Some(s), false) => Some(c(&s.join(".theseus-mask"))?),
            _ => None,
        };
        let covered = veiled
            .iter()
            .chain(&dirs)
            .chain(&files)
            .chain(&own)
            .cloned()
            .collect();
        Ok(Mask {
            uid_map: CString::new(format!("{uid} {uid} 1")).expect("digits"),
            gid_map: CString::new(format!("{gid} {gid} 1")).expect("digits"),
            stage: stage.as_deref().map(c).transpose()?,
            empty,
            dirs: dirs
                .iter()
                .skip(1)
                .map(|d| c(d))
                .collect::<io::Result<_>>()?,
            files: files.iter().map(|f| c(f)).collect::<io::Result<_>>()?,
            own: own.iter().map(|d| c(d)).collect::<io::Result<_>>()?,
            veils,
            cwd,
            doors,
            pins: pinned
                .iter()
                .map(|(p, d)| Ok((c(p)?, *d)))
                .collect::<io::Result<_>>()?,
            pinned: pinned.into_iter().map(|(p, _)| p).collect(),
            read_only: read_only.iter().map(|p| c(p)).collect::<io::Result<_>>()?,
            read_only_at: read_only,
            overlays,
            overlaid,
            covered,
            shown,
        })
    }

    /// The mask, in the child before its exec: raw system calls on what `new` made. The step that
    /// failed and its errno. A cover whose target is gone (ENOENT: it was removed, or an earlier
    /// cover hides it) is passed over; anything else ends the child.
    ///
    /// # Safety
    /// Only in a child that is about to exec (or exit), single-threaded: it changes this process's
    /// namespaces and credentials for good.
    pub unsafe fn apply(&self) -> Result<(), (Step, libc::c_int)> {
        self.namespaces()?;
        // Each door's socket, taken in this namespace before any cover hides where it is: a bind
        // takes its source from the child's own mounts, so it is opened after the unshare.
        let mut held: [libc::c_int; MAX_DOORS] = [-1; MAX_DOORS];
        for (fd, d) in held.iter_mut().zip(&self.doors) {
            *fd = d.open();
        }
        // Held in place before any cover, so each cover inside a pinned directory is made in the
        // pinned mount and moves nowhere with it.
        for (at, is_dir) in &self.pins {
            pin(at, *is_dir)?;
        }
        for v in &self.veils {
            veil(v)?;
        }
        // After the veils; a directory whose overlay cannot be mounted is shown read-only instead.
        for (dir, data) in &self.overlays {
            if overlay(dir, data).is_err() {
                shown_read_only(dir)?;
            }
        }
        // After the veils, so a path shown read-only inside a veiled directory is made read-only
        // where the veil shows it; before the covers, so a cover inside one is still made.
        for at in &self.read_only {
            shown_read_only(at)?;
        }
        if let Some(stage) = &self.stage {
            self.staged(stage)?;
        }
        for d in &self.dirs {
            cover_dir(d)?;
        }
        for d in &self.own {
            own_dir(d)?;
        }
        for (fd, d) in held.into_iter().zip(&self.doors) {
            if fd >= 0 {
                bind_door(fd, d);
                libc::close(fd);
            }
        }
        // A working directory the clone kept is the real one, under any cover over it, and `..` from
        // it climbs the real tree: it is taken again by its path, now under the covers, or `/` when
        // a cover hides it. A caller that names one (a job's `cwd`) takes that one after this.
        if let Some(cwd) = &self.cwd {
            if libc::chdir(cwd.as_ptr()) != 0 {
                libc::chdir(c"/".as_ptr());
            }
        }
        let (on, none): (libc::c_ulong, libc::c_ulong) = (1, 0);
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, on, none, none, none) != 0 {
            return Err((Step::NoNewPrivs, errno()));
        }
        Ok(())
    }

    /// A user and mount namespace of its own, the uid and gid mapped to themselves, and every
    /// mount private.
    unsafe fn namespaces(&self) -> Result<(), (Step, libc::c_int)> {
        if libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNS) != 0 {
            return Err((Step::Namespaces, errno()));
        }
        write_file(c"/proc/self/setgroups", b"deny").map_err(|e| (Step::Setgroups, e))?;
        write_file(c"/proc/self/uid_map", self.uid_map.as_bytes())
            .map_err(|e| (Step::UidMap, e))?;
        write_file(c"/proc/self/gid_map", self.gid_map.as_bytes())
            .map_err(|e| (Step::GidMap, e))?;
        let flags = libc::MS_REC | libc::MS_PRIVATE;
        if libc::mount(NULL, c"/".as_ptr(), NULL, flags, NULL.cast()) != 0 {
            return Err((Step::Private, errno()));
        }
        Ok(())
    }

    /// The first directory's cover, and every file's from the empty file made in it.
    unsafe fn staged(&self, stage: &CStr) -> Result<(), (Step, libc::c_int)> {
        let data = c"mode=0700,size=16k";
        if libc::mount(
            TMPFS_NAME.as_ptr(),
            stage.as_ptr(),
            TMPFS.as_ptr(),
            HARD,
            data.as_ptr().cast(),
        ) != 0
        {
            return Err((Step::Stage, errno()));
        }
        if let Some(empty) = &self.empty {
            let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC;
            let mode: libc::c_uint = 0o444;
            let fd = libc::open(empty.as_ptr(), flags, mode);
            if fd < 0 {
                return Err((Step::Empty, errno()));
            }
            libc::close(fd);
            for f in &self.files {
                cover_file(empty, f)?;
            }
            // The binds hold the file; the stage keeps nothing.
            if libc::unlink(empty.as_ptr()) != 0 {
                return Err((Step::Empty, errno()));
            }
        }
        read_only(stage).map_err(|e| (Step::Stage, e))
    }
}

const NULL: *const libc::c_char = std::ptr::null();
const TMPFS: &CStr = c"tmpfs";
/// A cover's name in the child's mountinfo.
const TMPFS_NAME: &CStr = c"theseus-mask";
/// Every cover: nothing set-user-id, no device, nothing run from it.
const HARD: libc::c_ulong = libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;

fn errno() -> libc::c_int {
    // SAFETY: this thread's errno.
    unsafe { *libc::__errno_location() }
}

/// The mount at `at` made read-only, as every cover is.
unsafe fn read_only(at: &CStr) -> Result<(), libc::c_int> {
    let flags = libc::MS_REMOUNT | libc::MS_BIND | libc::MS_RDONLY | HARD;
    match libc::mount(NULL, at.as_ptr(), NULL, flags, NULL.cast()) {
        0 => Ok(()),
        _ => Err(errno()),
    }
}

/// `empty` bound read-only over the file at `f`; passed over when `f` is gone.
unsafe fn cover_file(empty: &CStr, f: &CStr) -> Result<(), (Step, libc::c_int)> {
    if libc::mount(empty.as_ptr(), f.as_ptr(), NULL, libc::MS_BIND, NULL.cast()) != 0 {
        return match errno() {
            libc::ENOENT => Ok(()),
            n => Err((Step::File, n)),
        };
    }
    read_only(f).map_err(|e| (Step::File, e))
}

/// The path `at` bound onto itself, its own mounts with it, so it is a mount point of the child's
/// namespace (no rename or removal of it there: EBUSY), and made read-only when it is a file
/// (`MaskSpec::pin`); passed over when it is gone.
unsafe fn pin(at: &CStr, is_dir: bool) -> Result<(), (Step, libc::c_int)> {
    let flags = libc::MS_BIND | libc::MS_REC;
    if libc::mount(at.as_ptr(), at.as_ptr(), NULL, flags, NULL.cast()) != 0 {
        return match errno() {
            libc::ENOENT => Ok(()),
            n => Err((Step::Pin, n)),
        };
    }
    if is_dir {
        return Ok(());
    }
    read_only_as_is(at).map_err(|e| (Step::Pin, e))
}

/// The path `at` bound onto itself, its own mounts with it, and that bind made read-only, a file or
/// a directory alike (`MaskSpec::read_only`); passed over when it is gone. Only the bind at `at` is
/// read-only: a mount below it keeps its flags.
unsafe fn shown_read_only(at: &CStr) -> Result<(), (Step, libc::c_int)> {
    let flags = libc::MS_BIND | libc::MS_REC;
    if libc::mount(at.as_ptr(), at.as_ptr(), NULL, flags, NULL.cast()) != 0 {
        return match errno() {
            libc::ENOENT => Ok(()),
            n => Err((Step::ReadOnly, n)),
        };
    }
    read_only_as_is(at).map_err(|e| (Step::ReadOnly, e))
}

/// The bind at `at` made read-only with every other flag of its mount kept: it is a mount copied
/// into this namespace, whose flags are locked (`nosuid`, `nodev`, `noexec`, the atime ones), and a
/// remount that changed one would be refused.
unsafe fn read_only_as_is(at: &CStr) -> Result<(), libc::c_int> {
    // statvfs's flags are the kernel's own (`ST_VALID`, since 2.6.36): no mount table is read.
    let mut st: libc::statvfs = std::mem::zeroed();
    if libc::statvfs(at.as_ptr(), &mut st) != 0 {
        return Err(errno());
    }
    let has = st.f_flag as libc::c_ulong;
    let mut flags = libc::MS_REMOUNT | libc::MS_BIND | libc::MS_RDONLY;
    for (kept, as_flag) in [
        (libc::ST_NOSUID, libc::MS_NOSUID),
        (libc::ST_NODEV, libc::MS_NODEV),
        (libc::ST_NOEXEC, libc::MS_NOEXEC),
        (libc::ST_NOATIME, libc::MS_NOATIME),
        (libc::ST_NODIRATIME, libc::MS_NODIRATIME),
        (libc::ST_RELATIME, libc::MS_RELATIME),
    ] {
        if has & kept != 0 {
            flags |= as_flag;
        }
    }
    if has & (libc::ST_NOATIME | libc::ST_RELATIME) == 0 {
        flags |= libc::MS_STRICTATIME;
    }
    match libc::mount(NULL, at.as_ptr(), NULL, flags, NULL.cast()) {
        0 => Ok(()),
        _ => Err(errno()),
    }
}

/// A fresh, empty, read-only tmpfs over the directory at `d`; passed over when `d` is gone.
unsafe fn cover_dir(d: &CStr) -> Result<(), (Step, libc::c_int)> {
    let data = c"mode=0555,size=4k";
    let flags = libc::MS_RDONLY | HARD;
    if libc::mount(
        TMPFS_NAME.as_ptr(),
        d.as_ptr(),
        TMPFS.as_ptr(),
        flags,
        data.as_ptr().cast(),
    ) != 0
    {
        return match errno() {
            libc::ENOENT => Ok(()),
            n => Err((Step::Dir, n)),
        };
    }
    Ok(())
}

/// A fresh, empty, writable tmpfs over the directory at `d`, the child's own: what it makes there
/// is seen by its own processes alone, and nothing of what was there is. Passed over when `d` is
/// gone.
unsafe fn own_dir(d: &CStr) -> Result<(), (Step, libc::c_int)> {
    let data = c"mode=0700,size=64m";
    let flags = libc::MS_NOSUID | libc::MS_NODEV;
    if libc::mount(
        TMPFS_NAME.as_ptr(),
        d.as_ptr(),
        TMPFS.as_ptr(),
        flags,
        data.as_ptr().cast(),
    ) != 0
    {
        return match errno() {
            libc::ENOENT => Ok(()),
            n => Err((Step::Own, n)),
        };
    }
    Ok(())
}

/// The door `d`, its socket held at `fd`, bound where the child is shown it: the directories
/// between made its own (0700), an empty file made there, the socket bound over it, and the bind
/// made read-only where the filesystem's locked flags allow it, so the child cannot change the
/// socket's mode for the daemon. Passed over at the first step that fails (the file it made is
/// removed): a door is what a job may use, never what hides something from it, so the child starts
/// without it.
unsafe fn bind_door(fd: libc::c_int, d: &Door) {
    for dir in &d.dirs {
        if libc::mkdir(dir.as_ptr(), 0o700) != 0 && errno() != libc::EEXIST {
            return;
        }
    }
    let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC;
    let mode: libc::c_uint = 0o600;
    let target = libc::open(d.at.as_ptr(), flags, mode);
    if target < 0 {
        return;
    }
    libc::close(target);
    let mut path = [0u8; 32];
    let from = fd_path(&mut path, fd);
    if libc::mount(from, d.at.as_ptr(), NULL, libc::MS_BIND, NULL.cast()) != 0 {
        libc::unlink(d.at.as_ptr());
        return;
    }
    // A filesystem whose locked flags a remount may not change keeps the bind writable: the
    // socket is the door either way.
    let _ = read_only(&d.at);
}

/// The veils of `spec` whose directories are there, made ready, and those directories; every other
/// place one is seen at (WSL's second mount of the root, a bind of it) goes into `covers`, whole.
fn veils_of(
    spec: &MaskSpec,
    mounts: &Mounts,
    covers: &mut Covers,
) -> io::Result<(Vec<Veiled>, Vec<PathBuf>)> {
    let (mut veils, mut veiled) = (Vec::new(), Vec::new());
    for v in spec.veil.iter().filter(|v| v.dir.is_absolute()) {
        let Some((real, true)) = there(&v.dir) else {
            continue;
        };
        for (at, is_dir) in mounts.exposed(&real) {
            covers.add(at, is_dir);
        }
        veils.push(veiled_dir(&real, &v.show)?);
        veiled.push(real);
    }
    Ok((veils, veiled))
}

/// The veil of the directory at `real`, made ready: its tmpfs takes the real directory's mode, and
/// each name `show` gives that is one path component and an entry there now, a directory, a file or
/// a link, is shown. Anything else (a socket, a device, a name that is not there) is not.
fn veiled_dir(real: &Path, show: &[PathBuf]) -> io::Result<Veiled> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(real)?.permissions().mode() & 0o7777;
    let mut shown = Vec::new();
    for name in show {
        let mut parts = name.components();
        let (Some(std::path::Component::Normal(one)), None) = (parts.next(), parts.next()) else {
            continue;
        };
        let at = real.join(one);
        let Ok(meta) = std::fs::symlink_metadata(&at) else {
            continue;
        };
        let kind = if meta.is_dir() {
            Kind::Dir
        } else if meta.is_file() {
            Kind::File
        } else if meta.is_symlink() {
            Kind::Link(c(&std::fs::read_link(&at)?)?)
        } else {
            continue;
        };
        shown.push(Shown {
            name: c(Path::new(one))?,
            at: c(&at)?,
            kind,
        });
    }
    Ok(Veiled {
        dir: c(real)?,
        data: CString::new(format!("mode={mode:o},size=1m")).expect("digits"),
        shown,
    })
}

/// The veil `v`: a descriptor of the real directory taken first, a tmpfs over the directory, each
/// entry shown made in it and the real one bound over it through that descriptor, then the tmpfs
/// made read-only. Passed over when the directory is gone.
unsafe fn veil(v: &Veiled) -> Result<(), (Step, libc::c_int)> {
    let flags = libc::O_PATH | libc::O_DIRECTORY | libc::O_CLOEXEC;
    let real = libc::open(v.dir.as_ptr(), flags);
    if real < 0 {
        return match errno() {
            libc::ENOENT => Ok(()),
            n => Err((Step::Veil, n)),
        };
    }
    if libc::mount(
        TMPFS_NAME.as_ptr(),
        v.dir.as_ptr(),
        TMPFS.as_ptr(),
        HARD,
        v.data.as_ptr().cast(),
    ) != 0
    {
        let n = errno();
        libc::close(real);
        return Err((Step::Veil, n));
    }
    for s in &v.shown {
        if let Err(n) = show(real, s) {
            libc::close(real);
            return Err((Step::Shown, n));
        }
    }
    // The child keeps no descriptor of the real directory: `..` from one climbs the real tree.
    libc::close(real);
    read_only(&v.dir).map_err(|e| (Step::Veil, e))
}

/// One entry of a veil: its stand-in made in the veil's tmpfs, and the real entry (opened through
/// `real`, the real directory's descriptor, never following a link) bound over it, its own mounts
/// with it. A link is made again instead. An entry gone since, or no longer of the kind it was, is
/// passed over: its stand-in stays, empty.
unsafe fn show(real: libc::c_int, s: &Shown) -> Result<(), libc::c_int> {
    let want = match &s.kind {
        Kind::Link(target) => {
            return match libc::symlink(target.as_ptr(), s.at.as_ptr()) {
                0 => Ok(()),
                _ => Err(errno()),
            };
        }
        Kind::Dir => {
            if libc::mkdir(s.at.as_ptr(), 0o700) != 0 {
                return Err(errno());
            }
            libc::S_IFDIR
        }
        Kind::File => {
            let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC;
            let fd = libc::open(s.at.as_ptr(), flags, 0o600 as libc::c_uint);
            if fd < 0 {
                return Err(errno());
            }
            libc::close(fd);
            libc::S_IFREG
        }
    };
    let flags = libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    let fd = libc::openat(real, s.name.as_ptr(), flags);
    if fd < 0 {
        return match errno() {
            libc::ENOENT => Ok(()),
            n => Err(n),
        };
    }
    let mut st: libc::stat = std::mem::zeroed();
    if libc::fstat(fd, &mut st) != 0 || st.st_mode & libc::S_IFMT != want {
        libc::close(fd);
        return Ok(());
    }
    let mut buf = [0u8; 32];
    let from = fd_path(&mut buf, fd);
    let flags = libc::MS_BIND | libc::MS_REC;
    let done = libc::mount(from, s.at.as_ptr(), NULL, flags, NULL.cast());
    let n = errno();
    libc::close(fd);
    match done {
        0 => Ok(()),
        _ => Err(n),
    }
}

/// `/proc/self/fd/<fd>`, written into `buf`, NUL-ended: the path a mount takes a descriptor by.
fn fd_path(buf: &mut [u8; 32], fd: libc::c_int) -> *const libc::c_char {
    const HEAD: &[u8] = b"/proc/self/fd/";
    buf[..HEAD.len()].copy_from_slice(HEAD);
    let mut digits = [0u8; 10];
    let (mut n, mut k) = (fd.unsigned_abs(), 0);
    loop {
        digits[k] = b'0' + (n % 10) as u8;
        k += 1;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    for i in 0..k {
        buf[HEAD.len() + i] = digits[k - 1 - i];
    }
    buf[HEAD.len() + k] = 0;
    buf.as_ptr().cast()
}

/// `bytes` into the file at `path`: open, one write, close. The errno when it was not all written.
unsafe fn write_file(path: &CStr, bytes: &[u8]) -> Result<(), libc::c_int> {
    let fd = libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
    if fd < 0 {
        return Err(errno());
    }
    let n = libc::write(fd, bytes.as_ptr().cast(), bytes.len());
    let e = errno();
    libc::close(fd);
    match n {
        n if n == bytes.len() as isize => Ok(()),
        n if n < 0 => Err(e),
        _ => Err(libc::EIO),
    }
}

/// The mounts this process sees (`/proc/self/mountinfo`): for each, its filesystem's device, the
/// path inside that filesystem it shows, and where.
struct Mounts(Vec<Mounted>);

struct Mounted {
    dev: String,
    root: PathBuf,
    at: PathBuf,
}

/// A mountinfo field, with its octal escapes (`\040` for a space) read back.
fn unescape(s: &str) -> PathBuf {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let octal = |j: usize| {
            b.get(j)
                .filter(|c| (b'0'..=b'7').contains(c))
                .map(|c| c - b'0')
        };
        if b[i] == b'\\' {
            if let (Some(x), Some(y), Some(z)) = (octal(i + 1), octal(i + 2), octal(i + 3)) {
                out.push(x * 64 + y * 8 + z);
                i += 4;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    use std::os::unix::ffi::OsStringExt;
    PathBuf::from(std::ffi::OsString::from_vec(out))
}

impl Mounts {
    fn read() -> Mounts {
        let text = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
        Mounts(text.lines().filter_map(Mounted::parse).collect())
    }

    /// Every other place what is at `real` can be seen ([`Self::exposures`]) that this process
    /// can reach now, with whether it is a directory. The mount table says what each shows, and the
    /// files are not asked to agree: a filesystem mounted over the path a part of the hidden
    /// directory came from changes what that path shows, not what its bind elsewhere shows (review
    /// r2's B3), and a file's device need not be its mount's on every filesystem (overlayfs,
    /// btrfs). So a place is covered whatever it shows now, which hides more, never less; one this
    /// process cannot reach, the child cannot reach either.
    fn exposed(&self, real: &Path) -> Vec<(PathBuf, bool)> {
        self.exposures(real)
            .into_iter()
            .filter_map(|(at, _)| Some((at.clone(), std::fs::metadata(&at).ok()?.is_dir())))
            .collect()
    }

    /// Where what is at `real` can be seen other than at `real` and below it, read off the mount
    /// table alone: each place with the path in this process's view that shows the same object.
    /// What `real` covers is its own place in the filesystem it is on (the deepest mount that
    /// holds it, of those at one place the last mounted) and the whole of each filesystem mounted
    /// below it. Another mount of the same filesystem shows one of those either whole, when its
    /// root is the place or above it (the place is then at the same path under that mount), or in
    /// part, when its root is inside the place (that mount is then a part of it, whatever its
    /// name).
    fn exposures(&self, real: &Path) -> Vec<(PathBuf, PathBuf)> {
        let mut hidden: Vec<(&str, PathBuf, PathBuf)> = Vec::new();
        if let Some(on) = self
            .0
            .iter()
            .filter(|m| real.starts_with(&m.at))
            .max_by_key(|m| m.at.components().count())
        {
            if let Ok(rel) = real.strip_prefix(&on.at) {
                hidden.push((on.dev.as_str(), under(&on.root, rel), real.to_path_buf()));
            }
        }
        for m in self
            .0
            .iter()
            .filter(|m| m.at != real && m.at.starts_with(real))
        {
            hidden.push((m.dev.as_str(), m.root.clone(), m.at.clone()));
        }
        let mut out: Vec<(PathBuf, PathBuf)> = Vec::new();
        for (dev, place, seen) in &hidden {
            for m in self
                .0
                .iter()
                .filter(|m| m.dev == *dev && !m.at.starts_with(real))
            {
                let found = if let Ok(rest) = place.strip_prefix(&m.root) {
                    Some((under(&m.at, rest), seen.clone()))
                } else if let Ok(rest) = m.root.strip_prefix(place) {
                    Some((m.at.clone(), under(seen, rest)))
                } else {
                    None
                };
                if let Some((at, same)) = found {
                    if at != *seen && !at.starts_with(real) && !out.iter().any(|(a, _)| *a == at) {
                        out.push((at, same));
                    }
                }
            }
        }
        out
    }
}

/// `rest` under `base`, and `base` itself when `rest` is empty: `Path::join("")` would add a
/// trailing slash, which a file's path cannot have.
fn under(base: &Path, rest: &Path) -> PathBuf {
    if rest.as_os_str().is_empty() {
        base.to_path_buf()
    } else {
        base.join(rest)
    }
}

impl Mounted {
    /// One line: `id parent major:minor root mount-point options ... - type source super`.
    fn parse(line: &str) -> Option<Mounted> {
        let f: Vec<&str> = line.split(' ').collect();
        Some(Mounted {
            dev: (*f.get(2)?).to_string(),
            root: unescape(f.get(3)?),
            at: unescape(f.get(4)?),
        })
    }
}

#[cfg(test)]
mod tests;
