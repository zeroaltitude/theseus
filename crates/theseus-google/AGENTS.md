# theseus-google

Google Workspace as the harness's own capability, on the terms of AWS. No Google SDK: plain JSON REST on the workspace's `reqwest`. Read by: core (`google/`).

Key modules: `scopes.rs`, `token.rs`, `oauth.rs`, `client.rs`, `methods.rs`, `classify.rs`, `fake.rs` and `fake/`.

- **A token, a client secret or a code is never on a command line, in a log, or in an error.** A test plants one and greps.
- **The access token is in memory only**, and the request for scopes is exactly the declared set.
- **Authority is the one thing no config loosens** (`classify.rs`: a send, a delete, a permission, an invitation): a new method takes its class there.
- **A call that may not repeat and may have gone out is `Unknown`, never sent again**: a mail would go twice.
