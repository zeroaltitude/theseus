//! One scripted call through a whole core, for the tests that ask whether the undo layer holds it. Unless a test says otherwise the
//! fake Jev answers `irreversible_reshapeable` at 0.96, so a call that runs was let run by code.

use super::*;

pub(super) fn nothing(_: &mut Config) {}

/// A core whose one call is `name` with `input`, from a session of `principal`. `verdict` is what Jev answers.
pub(super) fn drive_says(
    verdict: &str,
    principal: &str,
    name: &'static str,
    input: impl FnOnce(&Path) -> Value,
    tweak: impl FnOnce(&mut Config),
) -> (Rig, String) {
    let script = |t: &Path| {
        vec![
            Scripted::tools("Going.", &[("c1", name, input(t))]),
            Scripted::text("Done."),
        ]
    };
    let r = rig_launched(verdict, 0.96, false, tweak, script, None);
    let mut rec = SessionRecord::new(SessionKind::Conversation, None);
    let authority = theseus_kernel::Authority {
        principal: principal.into(),
        ..Default::default()
    };
    let exec = (r.core.kernel).open_execution(&rec.session_id, rec.kind, authority, None, None);
    rec.execution_id = Some(exec.unwrap().id);
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    (r, rec.session_id)
}

/// [`drive_says`] with the answer that holds.
pub(super) fn drive(
    principal: &str,
    name: &'static str,
    input: impl FnOnce(&Path) -> Value,
    tweak: impl FnOnce(&mut Config),
) -> (Rig, String) {
    drive_says(RESHAPEABLE, principal, name, input, tweak)
}

impl Rig {
    /// Whether the one call was held, as the gate's own record says it: a `Declined` result and a `tool.held` row, which must agree.
    /// Jev was asked once, held or not.
    pub(super) fn was_held(&self, sid: &str) -> bool {
        let results = self.results(sid);
        let rows = self.rows("tool.held").len();
        let declined = results.iter().any(|(s, _, _)| s == "Declined");
        assert_eq!(declined, rows == 1, "{results:?} and {rows} tool.held rows");
        assert_eq!(self.jev.seen().len(), 1, "the layer asks as it did");
        declined
    }
}
