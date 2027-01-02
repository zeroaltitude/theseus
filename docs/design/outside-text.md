# Outside text goes by the tool (issue 174)

A tool result whose words came from outside Theseus carries a mark (`external` on its node). The mark holds nothing. The
looks and the settings tools read it (`[content_based_security] outside`: the owner is told, or asked), Jev's security
state names the first marked result, recall shows it as marked (`[memory] include_external = false` leaves it out), and a change in the owner's own words
keeps its card once marked text was read.

**What decides is the tool, never a word.** `theseus-core/src/external.rs` holds one table, `PLACED`: a line for every
tool or family of tools, and one of four answers to "whose words are these?"

| Source | Marked | For example |
|---|---|---|
| `Outside`: anyone's | always (`external::settled`) | `http.fetch`, `http.request`, `web.search`, `partner.ask`, `partner.tell` |
| `People`: other people's may be in it | the tool decides for each result: by who wrote it where it can tell (mail, a file, an event), else by what was read (an issue, a log line, a queue's message) | `gmail.read`, `drive.read`, `calendar.events`, `github.*`, `aws.logs.*`, `rex.read`, `file.read`, an MCP server's tools |
| `Owner`: his machine, files, programs and accounts, and the receipt of what was done there | no | `fs.*`, `proc.run`, `term.*`, `aws.*`, `gmail.send`, `drive.write` |
| `Theseus`: its own words and records | no, but a record that shows marked text carries the mark on | `context.history`, `look.*`, `task.*` |

- **Each action of a tool is a tool of its own** in Theseus, so a read and a send of one service have a line each. The
  longest line that fits a name decides.
- **An MCP server answers for itself:** marked, unless its `[mcp.servers]` entry says `external = false`. An extension
  of Theseus's own is marked when it may reach the network.
- **A tool nobody placed counts as `Outside`.** A test holds the table to every tool the build can offer, both ways, so
  that is a tool of a test or a mistake.
- **A command is not read.** `gh` in a shell line or typed into a terminal used to mark its result. It went by the
  word: `echo gh` was marked and a script that ran `gh` was not. What a program prints is the owner's machine's; Jev's
  injection question reads it as it reads every result. One fact alone marks a job: a host it reached beyond `[sandbox]
  egress`, which the proxy counts.
- **`github.read`** (`github_acts/read.rs`) is the marked way to an issue's or a pull request's words: one GraphQL query
  by the code of the review acts, offered with them, under the same wall, in any repository the token sees.

A new tool gets its line in `PLACED`; its own code gives the mark's `url` (the page, the query, `github:<repo>#<n>`).

*— written by Tabitha/Claude*
