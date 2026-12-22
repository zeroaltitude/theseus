//! A panel's roles as every surface shows them (issue 148, `theseus-core`'s `task_panel.rs`): each role's task
//! carries the title [`title`] makes, `⧉ <panel> · <role> · round <n>`, and [`role_of`] reads it back, so the terminal
//! UI, the web UI and Discord show a panel's roles together (one tab each) from the work board they already hold.

use super::{WorkKind, WorkView};

/// The mark a panel role's title starts with.
pub const MARK: &str = "⧉";

/// A role's task title: `⧉ <panel> · <role> · round <n>`.
pub fn title(panel: &str, role: &str, round: u32) -> String {
    format!("{MARK} {} · {role} · round {round}", panel.trim())
}

/// What a panel role's title says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Role {
    pub panel: String,
    pub role: String,
    pub round: u32,
}

/// The panel, role and round a task's title names; none for any other title.
pub fn role_of(title: &str) -> Option<Role> {
    let rest = title.trim().strip_prefix(MARK)?.trim_start();
    let (head, round) = rest.rsplit_once(" · round ")?;
    let round: u32 = round.trim().parse().ok()?;
    let (panel, role) = head.rsplit_once(" · ")?;
    (!panel.is_empty() && !role.is_empty()).then(|| Role {
        panel: panel.into(),
        role: role.into(),
        round,
    })
}

/// The tabs of the panel `of` is a role of: the newest task of each of its roles, under the same parent, in the order
/// each role first appears (by start); none when `of` is no panel role.
pub fn tabs<'a>(views: impl Iterator<Item = &'a WorkView>, of: &WorkView) -> Vec<&'a WorkView> {
    let Some(me) = role_of(&of.title) else {
        return Vec::new();
    };
    let mut all: Vec<(&WorkView, Role)> = views
        .filter(|v| v.kind == WorkKind::Task && v.parent == of.parent && v.root == of.root)
        .filter_map(|v| role_of(&v.title).map(|r| (v, r)))
        .filter(|(_, r)| r.panel == me.panel)
        .collect();
    all.sort_by_key(|(v, r)| (v.started_at_ms, r.round));
    let mut out: Vec<(&WorkView, Role)> = Vec::new();
    for (v, r) in all {
        match out.iter_mut().find(|(_, o)| o.role == r.role) {
            Some(slot) if slot.1.round <= r.round => *slot = (v, r),
            Some(_) => {}
            None => out.push((v, r)),
        }
    }
    out.into_iter().map(|(v, _)| v).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_role_title_reads_back_and_others_do_not() {
        let t = title("Cache design", "writer", 2);
        assert_eq!(t, "⧉ Cache design · writer · round 2");
        assert_eq!(
            role_of(&t),
            Some(Role {
                panel: "Cache design".into(),
                role: "writer".into(),
                round: 2
            })
        );
        assert_eq!(
            role_of("⧉ a · b · c · reviewer · round 1").unwrap().panel,
            "a · b · c"
        );
        assert_eq!(role_of("Cache design: writer (round 2)"), None);
        assert_eq!(role_of("⧉ no round · writer"), None);
    }
}
