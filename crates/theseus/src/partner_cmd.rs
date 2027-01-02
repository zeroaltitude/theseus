//! `theseus partner` (374): another Theseus server, paired with this one from the terminal alone. Two owners say yes, the one that was
//! asked first, and both see one code.

use std::io::{IsTerminal as _, Write as _};

use anyhow::{bail, Result};
use clap::Subcommand;
use serde_json::json;
use theseus_client::render::time::fmt_date;
use theseus_client::Conn;
use theseus_protocol::method;
use theseus_protocol::partners::{
    PartnerAnswerResult, PartnerAskResult, PartnerAsked, PartnerInfo, PartnerListResult,
    PartnerSaid,
};

use crate::cmd::output;

#[derive(Subcommand, Debug, Default)]
pub enum PartnerCmd {
    /// The partners, whether each is connected, and when it last was. Plain `theseus partner` is this.
    #[default]
    List,
    /// Ask the server at ADDRESS (`host:port`) to be paired. Its owner is asked first, then you; both of you see one code.
    Connect { address: String },
    /// Wait for a server that asks to be paired with this one, and say yes or no. `[server] listen` says where it can ask.
    Wait,
    /// Ask a partner something, and wait for its answer.
    Ask { name: String, text: Vec<String> },
    /// Where a partner is tried from now on (`host:port`); without an address it is not tried any more. The pairing stays.
    Address {
        name: String,
        address: Option<String>,
    },
    /// End a pairing. The two have to be paired anew to be partners again.
    End { name: String },
}

pub async fn run(c: &mut Conn, json: bool, cmd: PartnerCmd) -> Result<()> {
    match cmd {
        PartnerCmd::List => {
            let v = c.request(method::PARTNER_LIST, json!({})).await?;
            output(json, v, |l: PartnerListResult| {
                print!("{}", listed(&l));
                Ok(())
            })
        }
        PartnerCmd::Connect { address } => connect(c, &address).await,
        PartnerCmd::Wait => wait(c).await,
        PartnerCmd::Ask { name, text } => {
            let p = json!({"partner": name, "text": text.join(" ")});
            let v = c.request(method::PARTNER_ASK, p).await?;
            output(json, v, |r: PartnerAskResult| {
                println!("{}", plain(&r.reply));
                Ok(())
            })
        }
        PartnerCmd::Address { name, address } => {
            let p = json!({"partner": name, "address": address});
            let v = c.request(method::PARTNER_ADDRESS, p).await?;
            output(json, v, |r: PartnerInfo| {
                match r.address {
                    Some(at) => println!("{} is tried at {at} from now on.", r.name),
                    None => println!(
                        "{} is not tried any more. It can still come by itself.",
                        r.name
                    ),
                }
                Ok(())
            })
        }
        PartnerCmd::End { name } => {
            if !yes(&format!("End the pairing with {name}? [y/N]"))? {
                return Ok(());
            }
            let v = c
                .request(method::PARTNER_END, json!({"partner": name}))
                .await?;
            output(json, v, |r: PartnerInfo| {
                println!("{} is no partner any more.", r.name);
                Ok(())
            })
        }
    }
}

/// A partner's words as a terminal may have them: no escapes and no signs that move the cursor.
fn plain(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect()
}

fn yes(question: &str) -> Result<bool> {
    if !std::io::stdin().is_terminal() {
        bail!("this asks you something: run it in your own terminal");
    }
    print!("{question} ");
    std::io::stdout().flush()?;
    let mut said = String::new();
    std::io::stdin().read_line(&mut said)?;
    Ok(matches!(said.trim().to_lowercase().as_str(), "y" | "yes"))
}

/// The other server, as both owners should look at it before they say anything.
fn shown(a: &PartnerAsked) -> String {
    format!("    code  {}\n    key   {}\n", a.code, a.fingerprint)
}

/// What a yes allows: said before the question, at both ends.
fn meaning(a: &PartnerAsked) -> String {
    format!(
        "If you say yes, {} may ask your Theseus things. It answers on your money, at\n\
         most ${:.0} a day, and may read the web for it, from this machine and under its\n\
         address. It is told nothing of you, your talks or your files. What it says is\n\
         kept in your Theseus's memory, as another's words. Your Theseus may ask it things\n\
         too, and you see each question as it goes. You can end it at any time:\n\
         `theseus partner end`.",
        a.name, a.day_usd
    )
}

/// The question of the one who asked, whose word is the last.
fn certain(a: &PartnerAsked) -> String {
    format!(
        "{}\n{}\n\nAre you certain you want to connect with {}? [y/N]",
        shown(a),
        meaning(a),
        a.name
    )
}

/// The question of the one who was asked.
fn accepts(a: &PartnerAsked) -> String {
    format!(
        "\n{} wants to connect.\n\n{}\n{}\n\nIs that the code on the other screen, and do you accept this key? [y/N]",
        a.name,
        shown(a),
        meaning(a)
    )
}

fn paired(r: PartnerAnswerResult) {
    match r.partner {
        Some(p) => println!(
            "Connected with {0}.\nAsk it something: theseus partner ask {0:?} \"...\"",
            p.name
        ),
        None => println!("Sent away. Nothing was kept."),
    }
}

async fn connect(c: &mut Conn, address: &str) -> Result<()> {
    println!("Asking the server at {address} ...");
    let v = c
        .request(method::PARTNER_CONNECT, json!({"address": address}))
        .await?;
    let a: PartnerAsked = serde_json::from_value(v)?;
    println!(
        "It calls itself {}. Its owner is asked now, and sees the same code as you:\n\n{}\nWaiting for its owner's yes, for ten minutes at most ...",
        a.name,
        shown(&a)
    );
    let v = c
        .request(method::PARTNER_WAIT, json!({"ask": a.ask}))
        .await?;
    let a: PartnerAsked = serde_json::from_value(v)?;
    println!("Its owner said yes.\n");
    let sure = yes(&certain(&a))?;
    answer(c, &a, sure).await
}

async fn wait(c: &mut Conn) -> Result<()> {
    println!("Waiting for a server that asks. Ctrl-C ends the wait.");
    let v = c.request(method::PARTNER_WAIT, json!({})).await?;
    let a: PartnerAsked = serde_json::from_value(v)?;
    let sure = yes(&accepts(&a))?;
    if sure {
        println!("Yes. Now its owner is asked ...");
    }
    answer(c, &a, sure).await
}

async fn answer(c: &mut Conn, a: &PartnerAsked, sure: bool) -> Result<()> {
    let p = json!({"ask": a.ask, "yes": sure});
    let v = c.request(method::PARTNER_ANSWER, p).await?;
    paired(serde_json::from_value(v)?);
    Ok(())
}

fn listed(l: &PartnerListResult) -> String {
    let mut out = String::new();
    for p in &l.partners {
        let at = |ms: u64| fmt_date(ms);
        let how = match (p.connected_at_ms, &p.failed, &p.address) {
            (Some(ms), ..) => format!("connected since {}", at(ms)),
            (_, Some(why), _) => format!(
                "not connected · last try {}: {why}",
                at(p.failed_at_ms.unwrap_or(0))
            ),
            (_, _, None) => "not connected · no address to try".into(),
            _ => "not connected · being tried".into(),
        };
        let last = match (p.connected_at_ms, p.last_reached_ms) {
            (None, Some(ms)) => format!(" · last reached {}", at(ms)),
            _ => String::new(),
        };
        out += &format!(
            "{}\n    {how}{last}\n    key {}\n    address {} · ${:.2} of ${:.2} today\n",
            p.name,
            p.fingerprint,
            p.address.as_deref().unwrap_or("none"),
            p.today_usd,
            p.day_usd
        );
        for m in &p.last {
            let did = match m.what {
                PartnerSaid::Asked => "it was asked",
                PartnerSaid::Told => "Theseus left its owner a message",
                PartnerSaid::Left => "it left you a message",
            };
            let words = m.text.replace('\n', "\n    ");
            out += &format!("    {did}, {}:\n    {words}\n", at(m.at_ms));
        }
    }
    if l.partners.is_empty() {
        out += "No partners yet. `theseus partner connect ADDRESS` asks another server.\n";
    }
    match &l.asked {
        Some(a) if a.came => {
            out += &format!(
                "{} asks to be paired: `theseus partner wait` shows it.\n",
                a.name
            )
        }
        Some(a) => out += &format!("{} is asked to be paired.\n", a.name),
        None => {}
    }
    match (&l.lacks, &l.listens) {
        (Some(why), _) => out += &format!("⚠ {why}\n"),
        (None, Some(at)) => out += &format!("Others can ask this server at {at}.\n"),
        _ => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_says_what_was_seen_and_never_a_role() {
        let p = PartnerInfo {
            name: "Halcyon".into(),
            fingerprint: "3f2a 11bb".into(),
            day_usd: 5.0,
            ..Default::default()
        };
        let of = |p: &PartnerInfo| {
            listed(&PartnerListResult {
                partners: vec![p.clone()],
                ..Default::default()
            })
        };
        assert!(of(&p).contains("no address to try"));
        let tried = PartnerInfo {
            address: Some("halcyon.example:7443".into()),
            failed: Some("nothing answers there".into()),
            failed_at_ms: Some(theseus_protocol::now_unix_ms()),
            last_reached_ms: Some(theseus_protocol::now_unix_ms()),
            ..p
        };
        let said = of(&tried);
        assert!(
            said.contains("last try")
                && said.contains("nothing answers there")
                && said.contains("last reached"),
            "{said}"
        );
        let up = PartnerInfo {
            connected_at_ms: Some(theseus_protocol::now_unix_ms()),
            ..tried
        };
        assert!(of(&up).contains("connected since") && !of(&up).contains("last try"));
    }

    #[test]
    fn what_a_yes_allows_is_said_before_it() {
        let a = PartnerAsked {
            name: "Halcyon".into(),
            code: "123 456".into(),
            day_usd: 5.0,
            ..Default::default()
        };
        for q in [certain(&a), accepts(&a)] {
            for said in [
                "123 456",
                "Halcyon may ask",
                "your money",
                "$5 a",
                "from this machine",
                "nothing of you",
                "memory",
                "you see each question",
                "partner end",
            ] {
                assert!(q.contains(said), "{said:?} is not in {q}");
            }
            assert!(q.ends_with("[y/N]"));
        }
    }

    #[test]
    fn a_partners_words_move_no_cursor() {
        assert_eq!(plain("a\u{1b}[2Jb\nc\u{7}"), "a[2Jb\nc");
    }
}
