# Removing an MCP server with calls in flight (issue 58)

Design only. Keep the removal approval. A detached server configuration can
be restored; a call already accepted by the remote service cannot be taken
back. Restoring its name does not restore its credentials or authorize a
replacement endpoint.

Recommended first implementation: under the same admission lock as tool
dispatch, stop accepting new calls for the exact server generation. If an
accepted call, sign-in, or settlement is outstanding, refuse the removal
rather than aborting it. Release the temporary admission hold on refusal.
A lost remote answer is outstanding until reconciled; do not retry the call
to learn if it happened. Never report a busy server as removed.

If idle, record a tombstone for that generation and the inverse configuration
reference atomically. Undo only if the name is still vacant at that tombstone
and restoring it passes today's destination, authentication and trust checks.
Test the last admission racing removal, a call settling after disconnect,
a crash between change and receipt, and a different server reusing the name.
No automatic cancellation or reauthorization is proposed.
