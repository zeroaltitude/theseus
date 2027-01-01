# theseus-files

Files people give the model, read for it: PDFs, Office, OpenDocument, EPUB, RTF, notebooks, archives, recordings, pictures of pages. Read by theseus-core
(`attach.rs`, `file_read.rs`, `web/fetch.rs`), theseus-tools and theseusd (the converter's role).

Key modules: `kind.rs` (what a file is, by its first bytes), `pdf.rs`, `doc.rs`, `archive.rs`, `media.rs`, `render.rs`, `convert.rs` (the one way to run a conversion).

- **A hostile file costs the child, never the daemon.** In a daemon every conversion runs in `convert.rs`'s capped child: time, memory, no file, an empty
  environment. A new format goes through it, and bounds what it unpacks.
- **What a file is comes from its bytes**, never from the type a sender said.
- **No store, no model**: the core keeps the bytes and renders them for each model.
- **An absent tool (ffmpeg, tesseract, pdftocairo) is said, never a failure.** A page with no text says so.
- **The caller blocks**: call it from the CPU pool, a blocking task, or `theseus_store::blocking`. Outside a daemon there are no caps.
- Tests build their files (`pdf::sample`, `doc::sample_zip`), never a committed binary. The child with its caps is tested from theseusd.
- `use_child` is a `OnceLock`: a test that needs the child runs in a process of its own. The child is `theseusd`, whose mappings count against its memory.
