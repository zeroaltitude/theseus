//! What the setup reads of the machine, and the tools a build of Theseus needs (issue 160). Reads only.

use std::path::Path;
use std::process::{Command, Stdio};

/// Memory with swap below which a build is not offered, in GB. The largest one compile of the workspace takes most
/// of it (docs/self-improvement.md has the measure).
pub const MEMORY_GB: u64 = 12;
/// Free space below which a build is not offered, in GB: a clone, a build folder for a change, its builder's own, and
/// the install's.
pub const DISK_GB: u64 = 60;
/// What a first build took on the machine it was measured on, in minutes, and how many cores that had.
const MEASURED: (u64, u64) = (4, 32);

/// The machine, as the setup shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    pub cores: u64,
    /// Memory and swap, in GB.
    pub memory_gb: u64,
    pub free_gb: u64,
}

impl Machine {
    /// This machine, and the space where `at` is or would be.
    pub fn read(at: &Path) -> Self {
        let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
        Self {
            cores: std::thread::available_parallelism().map_or(1, |n| n.get() as u64),
            memory_gb: memory_of(&text),
            free_gb: free_of(at),
        }
    }

    pub fn small(&self) -> bool {
        self.memory_gb < MEMORY_GB || self.free_gb < DISK_GB
    }

    /// A first build's minutes, guessed from the cores alone.
    pub fn minutes(&self) -> u64 {
        (MEASURED.0 * MEASURED.1).div_ceil(self.cores.max(1))
    }
}

/// `MemTotal` and `SwapTotal` of `/proc/meminfo`, in GB, rounded: a machine of 16 GB says 15.6.
fn memory_of(text: &str) -> u64 {
    let kb = |name: &str| -> u64 {
        text.lines()
            .find_map(|l| {
                l.strip_prefix(name)?
                    .trim()
                    .strip_suffix("kB")?
                    .trim()
                    .parse()
                    .ok()
            })
            .unwrap_or(0)
    };
    (kb("MemTotal:") + kb("SwapTotal:") + 512 * 1024) / (1024 * 1024)
}

fn free_of(at: &Path) -> u64 {
    use theseus_core::disk::Probe as _;
    let there = at
        .ancestors()
        .find(|p| p.exists())
        .unwrap_or(Path::new("/"));
    theseus_core::disk::Statvfs
        .space(there)
        .map_or(0, |s| s.free / (1024 * 1024 * 1024))
}

/// One thing a build needs that the system's own packages bring.
pub struct Need {
    pub program: &'static str,
    args: &'static [&'static str],
    /// The least version, as major and minor.
    least: Option<(u32, u32)>,
    pub package: &'static str,
}

/// What the build and the gate run that Rust does not bring.
pub const NEEDS: &[Need] = &[
    Need {
        program: "git",
        args: &["--version"],
        least: Some((2, 34)),
        package: "git",
    },
    Need {
        program: "cc",
        args: &["--version"],
        least: None,
        package: "build-essential",
    },
    Need {
        program: "python3",
        args: &["--version"],
        least: Some((3, 9)),
        package: "python3",
    },
    Need {
        program: "flock",
        args: &["--version"],
        least: None,
        package: "util-linux",
    },
    Need {
        program: "node",
        args: &["--version"],
        least: Some((22, 0)),
        package: "nodejs",
    },
    Need {
        program: "npm",
        args: &["--version"],
        least: None,
        package: "npm",
    },
];

/// What a program said of its version: `(as it says it, major, minor)`; none when it is not there.
pub fn version_of(program: &str, args: &[&str]) -> Option<(String, u32, u32)> {
    let o = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    let line = text.lines().next().unwrap_or("").trim();
    let number = line
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .find(|w| w.contains('.') && w.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or("0.0");
    let mut it = number.split('.').map(|n| n.parse().unwrap_or(0));
    let (major, minor) = (it.next().unwrap_or(0), it.next().unwrap_or(0));
    Some((format!("{program} {number}"), major, minor))
}

/// What is there of [`NEEDS`]; and what is missing: the program, why it is, and the package that has it.
pub fn needs() -> (Vec<String>, Vec<(&'static str, String, &'static str)>) {
    let (mut there, mut missing) = (vec![], vec![]);
    for n in NEEDS {
        let why = match version_of(n.program, n.args) {
            Some((said, major, minor)) => match n.least.filter(|l| (major, minor) < *l) {
                Some((a, b)) => format!("{said} is there, and it needs {a}.{b} or newer"),
                None => {
                    there.push(if n.least.is_some() {
                        said
                    } else {
                        n.program.to_string()
                    });
                    continue;
                }
            },
            None => format!("{} is not there", n.program),
        };
        missing.push((n.program, why, n.package));
    }
    (there, missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_is_small_by_memory_or_by_disk() {
        let text = "MemTotal:       16230988 kB\nMemFree: 1 kB\nSwapTotal:       4194300 kB\n";
        assert_eq!(memory_of(text), 19);
        let m = |memory_gb, free_gb| Machine {
            cores: 8,
            memory_gb,
            free_gb,
        };
        assert!(!m(12, 60).small());
        assert!(m(11, 600).small() && m(64, 59).small());
        assert_eq!(m(12, 60).minutes(), 16);
    }

    #[test]
    fn a_program_that_is_not_there_has_no_version() {
        assert!(version_of("theseus-no-such-program", &["--version"]).is_none());
        let (said, major, _) = version_of("git", &["--version"]).unwrap();
        assert!(said.starts_with("git ") && major >= 2);
    }
}
