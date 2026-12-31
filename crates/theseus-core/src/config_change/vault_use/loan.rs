//! What a run was lent, by its call's id (`vault.loan.<call>`): written in the frame of the row that
//! says a program is given a key, so it is there before the program is. With it a later start knows
//! that the output of a job it did not begin may hold a key, and which one
//! (`toolrun::loaned`).
//!
//! It holds the variable's name, the reference the daemon built, and two bytes of a digest of the
//! value salted with the call's id. The item is read again at a start (`used.rs`), and its value may
//! have been changed in the vault meanwhile: the two bytes say whether it is still the one the
//! program had. They are too few to find a value by.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use theseus_store::{kinds, NewRecord};

use super::used;
use crate::broker::{Broker, GivenValue};
use crate::store::Store;

const KEY: &str = "vault.loan.";

#[derive(Debug, Serialize, Deserialize)]
struct Loan {
    variable: String,
    reference: String,
    check: [u8; 2],
}

fn check(call: &str, value: &str) -> [u8; 2] {
    let d = Sha256::digest(format!("{call}\0{value}").as_bytes());
    [d[0], d[1]]
}

/// The record that the run of `call` was lent `given`: every value any run of that call was given
/// (a batch's steps are one call).
pub(super) fn record(call: &str, given: &[GivenValue]) -> anyhow::Result<NewRecord> {
    let loans = given
        .iter()
        .map(|g| {
            let value = g
                .value
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("the value for {} is no longer held", g.variable))?;
            Ok(Loan {
                variable: g.variable.clone(),
                reference: g.reference.clone(),
                check: check(call, value.expose()),
            })
        })
        .collect::<anyhow::Result<Vec<Loan>>>()?;
    NewRecord::json(kinds::META, Some(&format!("{KEY}{call}")), &loans)
}

/// The values the run of `call` was lent, each with its variable, as `(value, variable)`: `Ok(None)`
/// when it was lent none. An error is that it was lent one that this process does not hold.
pub(crate) fn of(
    broker: &Broker,
    store: &Store,
    call: &str,
) -> Result<Option<Vec<(String, String)>>, ()> {
    let given = broker.lent_to(call);
    if !given.is_empty() {
        let held = given.into_iter().map(|g| match g.value {
            Some(v) => Ok((v.expose().to_string(), g.variable)),
            None => Err(()),
        });
        return held.collect::<Result<_, ()>>().map(Some);
    }
    // One that an earlier process started.
    let loans: Vec<Loan> = match store.get_meta(&format!("{KEY}{call}")) {
        Ok(Some(l)) => l,
        Ok(None) => return Ok(None),
        Err(_) => return Err(()),
    };
    let items = used::remembered(store).map_err(drop)?;
    let again = loans.into_iter().map(|l| {
        let at = items.iter().position(|u| u.reference == l.reference);
        let value = broker.held(&format!("{}{}", used::HANDLE, at.ok_or(())?));
        let value = value.ok_or(())?;
        match check(call, value.expose()) == l.check {
            true => Ok((value.expose().to_string(), l.variable)),
            false => Err(()),
        }
    });
    again.collect::<Result<_, ()>>().map(Some)
}
