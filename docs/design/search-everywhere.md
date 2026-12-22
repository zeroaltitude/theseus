# Search has no exceptions (issue 151)

The owner, 2026-12-21 22:47 (message 1584809574282829947): "I want no exceptions to what is searchable please, including
~ and ~/.theseus". Before this a search of the home folder ran without asking, and the same search given the store, or one
of the floor's secrets, by its own path asked: the same text was searchable from above and held from beside it.

## 1. The rule

`fs.grep`, `fs.glob` and `fs.list` (`policy::SEARCHES`, by their own names; an MCP server's tool is `mcp:<server>/<tool>`
and cannot take one) never wait for approval because of where they look.

- They follow the tool's posture. A path on the floor is never silent: an `open` line is raised to `notify`, and the
  notice names the path, as a read of Theseus's own text does since issue 146. A search of a secret, or of a folder that
  holds one, says so in words of its own (`SECRET_SEARCH`).
- A tool's own `approve` line, or a tightening, still asks: that is about the tool, not the place.

**Unchanged, and still asking:** every write of the floor's text and its secrets; `fs.read` of a secret by its path; a
command run in a folder of the floor; an outside tool given a secret, or given Theseus's own text when it is not a read.
A self session is still refused Theseus's own state (issue 116) and never fails open for it. A conversation that carries
flagged outside content is held as it was. The language servers still never show what the floor holds.

## 2. What this can send to a model's provider

**A search's result goes to the model, so to its provider.** The exits replace every value on the vault's board wherever
it appears. They know nothing else. A secret that is not on the board is text to them and can appear in a search's result:

- the owner-proof secret and its temporary file;
- a sign-in an MCP server keeps in the store (`store/mcp-oauth`: its tokens, a client secret);
- the MCP server key, the work hosts' keys, the 1Password CLI's own sign-in, and what a crash file caught;
- a value the vault gave once and has since changed, where the history holds it as it was printed.

The owner was told this and chose it. A search that looks in such a place says so in its notice.

**A row never splits a value past the mask.** `fs.grep` puts a number before each line, so a value that spans lines was
not whole in its rows, and the exit mask, which reads the rows, could not find it. Now, while the vault has given any
value, a row's text is taken from the file's masked text (`grep_rows.rs`): the whole file up to 2 MiB, and of a larger
one a window around the row, read on on each side until the scrubber says that no value it knows can reach the row from
past it: it counts the text as it decodes, so a run of escapes that decode to nothing never counts as enough. A long
line's cut falls beside a value, never through it. A row that would need more than 8 MiB,
or that cannot be read again as the search found it, is withheld and says so.

## 3. Nothing is left out unsaid

A result's scope line says what was not looked at, or not whole, for all three tools:

- hidden and ignored files, with the switch: `all=true searches them`; and `.git`, which its own path reaches;
- a binary file, searched to its first NUL byte;
- a link, which a walk does not follow;
- a file or folder that could not be read, the first by name;
- lines longer than 4 MiB, searched in pieces.

## 4. A giant line, in bounded memory (issue 150)

One search of a large tree peaked at 524 MiB: eight searchers' buffers, each grown to the longest line in a file, and two
copies of the walk's list. The walk is now streamed, at most 4,096 files listed ahead for borrowed cores, and a buffer
holds 4 MiB. A file with a longer line is read again from its start through one buffer (`grep_long.rs`): lines that fit
are matched whole, and the long one in pieces that overlap by 64 KiB. A match is found wherever it lies, across a piece's
edge too, and shown cut, up to 2,000 characters around it.

What can be missed is a match longer than the overlap in such a line (`foo.*bar` with megabytes between them), and what can
be shown wrongly is one tied to the line's end by text further on (`foo[^b]*$`). The result says the line was searched in
pieces.
