# theseus-aws-guard

The AWS guardrails (AWS design §3.6): one list (`list.rs`), two enforcers. The gate's check of a call or a template
(`check.rs`, `template.rs`, `change_set.rs`, `eval.rs`), and the deny-only session guards and SCPs generated from the
same list (`policy.rs`).

- **One list, never two copies.** A rule added to one enforcer and not the other is the bug this crate exists to
  prevent; a rule is added to the list and both enforcers read it.
- **A guardrail is a security setting.** Loosening one (a rule removed, a deny narrowed, an allow widened) is the
  owner's, with his quoted yes in the issue (`docs/working-agreement.md` §7). Tightening one is ordinary work.
- **No account ids, ARNs of real resources or real CIDRs** in tests or fixtures: invented ones only.
- Design: `docs/design/aws-toolset.md`; the CloudFormation templates and stack policies are under `infra/aws/`.
