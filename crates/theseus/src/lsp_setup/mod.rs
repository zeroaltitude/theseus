//! `theseus lsp setup` (issue 161).

/// The broker's program name.
const BROKER: &str = "theseus-lspd";

/// Whether this program was started under the broker's name.
pub fn as_broker() -> bool {
    std::env::args_os()
        .next()
        .is_some_and(|a| std::path::Path::new(&a).file_name() == Some(BROKER.as_ref()))
}
