//! Navigation: definition, references, hover, document and workspace
//! symbols, implementations, the call hierarchy (prepare, incoming,
//! outgoing), and rename's check (`prepareRename`) and edit, which is
//! returned and never applied.
//!
//! Each request about a document opens it if it is not open and syncs every
//! open document with the disk first (`docs.rs`), then asks within the
//! default timeout. A request the server did not declare is refused before
//! it is sent ([`Error::NotOffered`]).
//!
//! A request answered "content modified" (-32801, which rust-analyzer says
//! while it takes in a change, as three code tools in one step on a server
//! just started meet) is asked again, as the protocol says to: up to
//! [`MODIFIED_RETRIES`] times, waiting 100, 200, 300 then 400 ms, all inside
//! the request's own time limit; a wait the time left would not cover is not
//! made, and the server's error is given (issue 140).

use std::future::Future;
use std::path::Path;
use std::time::Duration;

use serde_json::{json, Value};

use crate::client::{Client, Error};
use crate::jsonrpc::code;
use crate::types::{
    self, Call, CallHierarchyItem, DocumentSymbols, Hover, Location, Position, PrepareRename,
    SymbolInformation, WorkspaceEdit,
};

/// How many times a request the server answered "content modified" is asked
/// again, and the wait before the first of them (each waits one more).
const MODIFIED_RETRIES: u32 = 4;
const MODIFIED_BACKOFF: Duration = Duration::from_millis(100);

impl Client {
    fn offered(&self, provider: &str, what: &str) -> Result<(), Error> {
        if self.capabilities().offers(provider) {
            Ok(())
        } else {
            Err(Error::NotOffered(what.into()))
        }
    }

    /// One request, `ask` given the time left of the request timeout: asked
    /// again after a "content modified" answer, as the module says, every
    /// try and wait inside that one limit. A try that runs out of it is the
    /// request's timeout, after the whole limit.
    async fn asked_again<F, Fut>(&self, method: &str, mut ask: F) -> Result<Value, Error>
    where
        F: FnMut(Duration) -> Fut,
        Fut: Future<Output = Result<Value, Error>>,
    {
        let limit = self.shared().opts.request_timeout;
        let deadline = tokio::time::Instant::now() + limit;
        let left = || deadline.saturating_duration_since(tokio::time::Instant::now());
        let mut retried = 0;
        loop {
            match ask(left()).await {
                // The document changed under the request (rust-analyzer
                // answers so while it reloads): the protocol says to ask
                // again, after the server has taken the change in.
                Err(Error::Rpc { code: c, .. })
                    if c == code::CONTENT_MODIFIED
                        && retried < MODIFIED_RETRIES
                        && left() > MODIFIED_BACKOFF * (retried + 1) =>
                {
                    retried += 1;
                    tokio::time::sleep(MODIFIED_BACKOFF * retried).await;
                }
                Err(Error::Timeout { .. }) if retried > 0 => {
                    return Err(Error::Timeout {
                        method: method.into(),
                        after: limit,
                    })
                }
                answer => return answer,
            }
        }
    }

    async fn at(
        &self,
        method: &str,
        path: &Path,
        pos: Position,
        extra: Value,
    ) -> Result<Value, Error> {
        let extra = &extra;
        self.asked_again(method, move |left| async move {
            let uri = self.prepare(path).await?;
            let mut params = json!({ "textDocument": { "uri": uri }, "position": pos });
            if let (Value::Object(p), Value::Object(e)) = (&mut params, extra.clone()) {
                p.extend(e);
            }
            self.request_within(method, params, left).await
        })
        .await
    }

    /// Where the symbol at `pos` is defined.
    pub async fn definition(&self, path: &Path, pos: Position) -> Result<Vec<Location>, Error> {
        self.offered("definitionProvider", "definitions")?;
        let v = self
            .at("textDocument/definition", path, pos, Value::Null)
            .await?;
        types::locations(v).map_err(|e| Error::Protocol(format!("an unreadable definition: {e}")))
    }

    /// Every reference to the symbol at `pos`, with its declaration when
    /// `include_declaration`.
    pub async fn references(
        &self,
        path: &Path,
        pos: Position,
        include_declaration: bool,
    ) -> Result<Vec<Location>, Error> {
        self.offered("referencesProvider", "references")?;
        let extra = json!({ "context": { "includeDeclaration": include_declaration } });
        let v = self.at("textDocument/references", path, pos, extra).await?;
        types::locations(v).map_err(|e| Error::Protocol(format!("unreadable references: {e}")))
    }

    /// The hover at `pos`; `None` when the server has nothing there.
    pub async fn hover(&self, path: &Path, pos: Position) -> Result<Option<Hover>, Error> {
        self.offered("hoverProvider", "hover")?;
        let v = self
            .at("textDocument/hover", path, pos, Value::Null)
            .await?;
        if v.is_null() {
            return Ok(None);
        }
        serde_json::from_value(v)
            .map(Some)
            .map_err(|e| Error::Protocol(format!("an unreadable hover: {e}")))
    }

    /// The document's symbols, in the shape the server gives.
    pub async fn document_symbols(&self, path: &Path) -> Result<DocumentSymbols, Error> {
        self.offered("documentSymbolProvider", "document symbols")?;
        let method = "textDocument/documentSymbol";
        let v = self
            .asked_again(method, move |left| async move {
                let uri = self.prepare(path).await?;
                let params = json!({ "textDocument": { "uri": uri } });
                self.request_within(method, params, left).await
            })
            .await?;
        DocumentSymbols::from_value(v)
            .map_err(|e| Error::Protocol(format!("unreadable document symbols: {e}")))
    }

    /// The workspace's symbols matching `query`. A malformed entry is
    /// skipped.
    pub async fn workspace_symbols(&self, query: &str) -> Result<Vec<SymbolInformation>, Error> {
        self.offered("workspaceSymbolProvider", "workspace symbols")?;
        let method = "workspace/symbol";
        let v = self
            .asked_again(method, move |left| async move {
                self.sync_disk().await?;
                let params = json!({ "query": query });
                self.request_within(method, params, left).await
            })
            .await?;
        let Value::Array(items) = v else {
            return Ok(Vec::new());
        };
        Ok(items
            .into_iter()
            .filter_map(|i| serde_json::from_value(i).ok())
            .collect())
    }

    /// The edit that renames the symbol at `pos` to `new_name`, as the
    /// server proposes it. Never applied here.
    pub async fn rename(
        &self,
        path: &Path,
        pos: Position,
        new_name: &str,
    ) -> Result<Option<WorkspaceEdit>, Error> {
        self.offered("renameProvider", "rename")?;
        let v = self
            .at(
                "textDocument/rename",
                path,
                pos,
                json!({ "newName": new_name }),
            )
            .await?;
        if v.is_null() {
            return Ok(None);
        }
        serde_json::from_value(v)
            .map(Some)
            .map_err(|e| Error::Protocol(format!("an unreadable rename edit: {e}")))
    }

    /// Whether the symbol at `pos` may be renamed, and its range, as the
    /// server says (`textDocument/prepareRename`). `Ok(None)`: the server
    /// does not offer the check (its `renameProvider` names no
    /// `prepareProvider`), so the rename itself is asked. A refusal is the
    /// server's error, or [`PrepareRename::Refused`] for its `null`.
    pub async fn prepare_rename(
        &self,
        path: &Path,
        pos: Position,
    ) -> Result<Option<PrepareRename>, Error> {
        let prepares = self
            .capabilities()
            .raw
            .pointer("/renameProvider/prepareProvider")
            .and_then(Value::as_bool)
            == Some(true);
        if !prepares {
            return Ok(None);
        }
        let v = self
            .at("textDocument/prepareRename", path, pos, Value::Null)
            .await?;
        Ok(Some(PrepareRename::from_value(&v)))
    }

    /// Where the symbol at `pos` is implemented (`textDocument/implementation`).
    pub async fn implementation(&self, path: &Path, pos: Position) -> Result<Vec<Location>, Error> {
        self.offered("implementationProvider", "implementations")?;
        let v = self
            .at("textDocument/implementation", path, pos, Value::Null)
            .await?;
        types::locations(v).map_err(|e| Error::Protocol(format!("unreadable implementations: {e}")))
    }

    /// The call hierarchy's items at `pos` (`textDocument/prepareCallHierarchy`).
    pub async fn prepare_call_hierarchy(
        &self,
        path: &Path,
        pos: Position,
    ) -> Result<Vec<CallHierarchyItem>, Error> {
        self.offered("callHierarchyProvider", "the call hierarchy")?;
        let v = self
            .at("textDocument/prepareCallHierarchy", path, pos, Value::Null)
            .await?;
        if v.is_null() {
            return Ok(Vec::new());
        }
        serde_json::from_value(v)
            .map_err(|e| Error::Protocol(format!("unreadable call hierarchy items: {e}")))
    }

    /// The calls into `item` (`incoming`) or out of it: each other item, and
    /// the ranges of the calls (in the caller's file for incoming, in
    /// `item`'s for outgoing).
    pub async fn calls(
        &self,
        item: &CallHierarchyItem,
        incoming: bool,
    ) -> Result<Vec<Call>, Error> {
        self.offered("callHierarchyProvider", "the call hierarchy")?;
        let (method, key) = match incoming {
            true => ("callHierarchy/incomingCalls", "from"),
            false => ("callHierarchy/outgoingCalls", "to"),
        };
        let v = self
            .asked_again(method, move |left| async move {
                self.request_within(method, json!({ "item": item }), left)
                    .await
            })
            .await?;
        let Value::Array(items) = v else {
            return Ok(Vec::new());
        };
        items
            .into_iter()
            .map(|mut c| {
                let other =
                    serde_json::from_value(c.get_mut(key).map(Value::take).unwrap_or_default())?;
                let ranges = serde_json::from_value(
                    c.get_mut("fromRanges").map(Value::take).unwrap_or_default(),
                )?;
                Ok(Call {
                    item: other,
                    ranges,
                })
            })
            .collect::<Result<_, serde_json::Error>>()
            .map_err(|e| Error::Protocol(format!("unreadable calls: {e}")))
    }
}
