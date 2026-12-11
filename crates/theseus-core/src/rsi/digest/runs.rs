//! The week's runs of the loop's own, from their `self.run` rows (issue 99): how many builds, tests
//! and gates ran, how many of the self sessions' own commands, and what each was seen to reach
//! outside its tree (the daemon's config, its socket, the loop's clone, main's frozen gate, a keel
//! file, signing, the network), so that whether runs that hold the owner's authority are a problem has its evidence.

use std::collections::BTreeMap;

use crate::ledger::LedgerRow;

/// The most kinds of reach the digest names one by one.
const NAMED: usize = 8;
/// The most runs the digest names as told.
const TOLD: usize = 5;

/// The week's runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Runs {
    /// Builds, tests and gates (`self.run` rows whose kind is not `command`).
    pub builds: u64,
    /// The self sessions' own commands.
    pub commands: u64,
    /// The runs that reached anything outside their tree.
    pub reached: u64,
    /// Each reach, in words, and how many runs reached it.
    pub what: BTreeMap<String, u64>,
    /// The runs whose reaches are of a class the owner is told of: their kind and branch, and those
    /// reaches. A message goes out once an hour, so several runs here may share one message (issue 100).
    pub told: Vec<String>,
}

impl Runs {
    /// Count `rows` (any order) that fall in `[since, until]`.
    pub fn of_rows(rows: &[LedgerRow], since: u64, until: u64) -> Self {
        let mut r = Self::default();
        for row in rows
            .iter()
            .filter(|x| x.at_unix_ms >= since && x.at_unix_ms <= until && x.kind == "self.run")
        {
            let d = &row.data;
            match d["kind"].as_str() {
                Some("command") => r.commands += 1,
                _ => r.builds += 1,
            }
            let reached: Vec<&str> = d["reached"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
                .unwrap_or_default();
            if !reached.is_empty() {
                r.reached += 1;
            }
            // Each kind once a run, however many things of that kind it reached (review r1's B5).
            let kinds: std::collections::BTreeSet<String> =
                reached.into_iter().map(general).collect();
            for w in kinds {
                *r.what.entry(w).or_default() += 1;
            }
            let told: Vec<&str> = d["told"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
                .unwrap_or_default();
            if !told.is_empty() {
                let on = d["branch"].as_str().unwrap_or("no branch");
                let kind = d["kind"].as_str().unwrap_or("run");
                r.told.push(format!("{kind} of {on}: {}", told.join("; ")));
            }
        }
        r
    }

    /// The digest's lines, or nothing for a week with no run.
    pub fn lines(&self) -> String {
        if self.builds + self.commands == 0 {
            return String::new();
        }
        let mut out = format!(
            "\nThe loop's own runs this week (watched, issue 99): {} builds, tests and gates, \
             {} of its sessions' commands; {} reached something outside their tree.\n",
            self.builds, self.commands, self.reached
        );
        let mut what: Vec<(&String, &u64)> = self.what.iter().collect();
        what.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        for (w, n) in what.iter().take(NAMED) {
            out.push_str(&format!("- {w}: {n} run(s).\n"));
        }
        if what.len() > NAMED {
            out.push_str(&format!(
                "- and {} other kinds of reach (`theseus ledger -k self.run`).\n",
                what.len() - NAMED
            ));
        }
        if !self.told.is_empty() {
            out.push_str(&format!(
                "Runs that reached what the owner is told of (one message an hour covers repeats): {}.\n",
                self.told.len()
            ));
            for t in self.told.iter().take(TOLD) {
                out.push_str(&format!("- {t}\n"));
            }
        }
        out
    }
}

/// A reach's kind, for counting: an address or a file named in it is dropped, so a week's many
/// connections count as one kind (`network: a connection off the machine`).
fn general(w: &str) -> String {
    if let Some(rest) = w.strip_prefix("network: ") {
        if !rest.ends_with(" ran") {
            return "network: a connection off the machine".into();
        }
    }
    if w.starts_with("keel file ") {
        return "a keel file changed in the run's tree".into();
    }
    if w.starts_with("the loop's clone: ") {
        return "the loop's clone changed".into();
    }
    if w.starts_with("main's frozen gate ") {
        return "main's frozen gate changed".into();
    }
    if w.starts_with("the daemon's config") {
        return "the daemon's config changed".into();
    }
    if w.starts_with("git's configuration: ") {
        return "git's configuration changed".into();
    }
    w.to_string()
}
