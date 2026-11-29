# Read-only commands from a turn (issue 58)

Design only. A program name does not identify a read-only operation.
Do not relax the process runner for a program path, create a shell exception,
or make an agent's command into an owner's command. Preserve the existing
floor, output masking, private-place rule and explicit approval policies.

If this is implemented, expose individual typed reads through the existing
protocol. Each read needs its own closed parameter schema, fixed data scope,
and the same access checks as the direct caller. No shell, executable path,
arbitrary argv, output file, plugin, or method-name pass-through. A read of
private data is not public merely because it writes nothing.

Persist the opener's authenticated principal and place when a routine is
created; bind that evidence to each run and continuation. A renamed, deleted,
legacy or unreadable routine must not default to human origin. A schedule is
not fresh interactive consent. Negative cases: service, agent, job, deleted
routine, shared place, and an unknown verb or flag. Until these pass and a
specific read is approved, all existing command approvals stay as they are.
