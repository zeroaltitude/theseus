//! Whether a maker takes a key (issues 168, 177): each of the four that Theseus needs is asked one small thing with it, where a
//! person gives it and where a setup says that it is there. The answer is read off the status, and for a
//! bot off its switches too.

use std::time::Duration;

use reqwest::{header::HeaderValue, Client, RequestBuilder};
use serde_json::json;
use theseus_judge::client::{Question, Request};
use theseus_protocol::setup::{Maker, Need};

use crate::routing::model::SONNET;
use crate::secrets::Secret;
use crate::Config;

/// What the maker said of a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Takes {
    Yes,
    /// It does not know the key, or the key may do nothing.
    No,
    /// It knows the key, and does no work for it: an account with nothing to pay with, most often.
    Unpaid,
    /// It knows the key, and a switch on its page is off that Theseus needs: which.
    Closed(&'static str),
    /// It was not reached, or answered something else: why, with no word of its answer.
    NotKnown(String),
}

/// Where the makers that the settings name no address for are asked: a stand-in's, in a test.
#[derive(Debug, Clone, Default)]
pub struct At {
    pub search: Option<String>,
    pub discord: Option<String>,
}

fn anthropic(cfg: &Config) -> &str {
    cfg.all_providers()["anthropic"]
        .api_base
        .trim_end_matches('/')
}

/// The address that the settings give for `need`, where that is not its maker's own: a key is not sent there unsaid.
pub fn elsewhere<'c>(need: &Need, cfg: &'c Config) -> Option<&'c str> {
    let own = Config::example();
    match need.maker {
        Maker::Anthropic => Some(anthropic(cfg)).filter(|b| *b != anthropic(&own)),
        Maker::TypeSafe => Some(cfg.judge.api_base.as_str()).filter(|b| *b != own.judge.api_base),
        _ => None,
    }
}

/// One request that `need`'s maker answers only for a key that works.
fn request(http: &Client, need: &Need, cfg: &Config, at: &At, key: &str) -> Option<RequestBuilder> {
    let header = |lead: &str| {
        let mut v = HeaderValue::from_str(&format!("{lead}{key}")).ok()?;
        v.set_sensitive(true);
        Some(v)
    };
    let or = |given: &Option<String>, own: &str| given.clone().unwrap_or_else(|| own.into());
    Some(match need.maker {
        // Answered, and not only listed: an account without credit shows here, and not at the first question.
        Maker::Anthropic => http
            .post(format!("{}/v1/messages", anthropic(cfg)))
            .header("x-api-key", header("")?)
            .header("anthropic-version", "2023-06-01")
            .json(&json!({"model": SONNET, "max_tokens": 1, "messages": [{"role": "user", "content": "Hi"}]})),
        Maker::Brave => http
            .get(or(&at.search, crate::web::BRAVE_ENDPOINT))
            .query(&[("q", "theseus"), ("count", "1")])
            .header("accept", "application/json")
            .header("x-subscription-token", header("")?),
        Maker::TypeSafe => {
            let question = Question::Noul {
                instructions: "Is this a greeting?".into(),
                when_true: None,
                when_false: None,
            };
            let asks = Request::new(
                &json!({"message": "Hello"}),
                theseus_judge::price::JEV_MODEL,
                vec![("greeting".into(), question)],
            );
            let base = cfg.judge.api_base.trim_end_matches('/');
            http.post(format!("{base}{}", theseus_judge::client::PATH))
                .header("authorization", header("Bearer ")?)
                .header("content-type", "application/json")
                .body(asks.body())
        }
        Maker::Discord => {
            let stand_in = cfg.discord.rest_proxy.as_ref().map(|p| format!("http://{p}"));
            let base = at.discord.clone().or(stand_in);
            http.get(format!("{}/api/v10/applications/@me", or(&base, "https://discord.com")))
                .header("authorization", header("Bot ")?)
        }
    })
}

/// Ask `need`'s maker whether it takes `key`.
pub async fn takes(need: &Need, cfg: &Config, at: &At, key: &Secret) -> Takes {
    let http = Client::builder()
        .user_agent(format!("theseus/{}", crate::VERSION))
        .timeout(Duration::from_secs(20))
        // Where a network drops what is sent to it, nothing says that nobody is there.
        .connect_timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .build();
    let http = match http {
        Ok(h) => h,
        Err(e) => return Takes::NotKnown(e.to_string()),
    };
    let Some(request) = request(&http, need, cfg, at, key.expose()) else {
        return Takes::No;
    };
    let answer = match request.send().await {
        Ok(r) if need.maker == Maker::Discord && r.status().is_success() => {
            return switches(r).await
        }
        r => r.map(|r| r.status().as_u16()),
    };
    match (answer, need.maker) {
        (Ok(200..=299), _) => Takes::Yes,
        // Brave's word for a key it does not know is 422, and Anthropic's for an account without credit 400. Of anybody else those
        // two are about the question, and say nothing of the key.
        (Ok(401 | 403), _) | (Ok(422), Maker::Brave) => Takes::No,
        (Ok(402), _) => Takes::Unpaid,
        (Ok(400), Maker::Anthropic) if elsewhere(need, cfg).is_none() => Takes::Unpaid,
        (Ok(s), _) => Takes::NotKnown(format!("it answered {s}")),
        (Err(e), _) if e.is_timeout() => Takes::NotKnown("it did not answer in time".into()),
        (Err(_), _) => Takes::NotKnown("it could not be reached".into()),
    }
}

/// Theseus asks Discord's gateway for the text of messages, and a bot whose page has that switched off is not let in.
async fn switches(application: reqwest::Response) -> Takes {
    /// `GATEWAY_MESSAGE_CONTENT`, and the same for a bot that is in few servers.
    const MESSAGE_CONTENT: u64 = 1 << 18 | 1 << 19;
    let app: Option<serde_json::Value> = application.json().await.ok();
    match app.and_then(|a| a["flags"].as_u64()) {
        Some(on) if on & MESSAGE_CONTENT == 0 => Takes::Closed("Message Content Intent"),
        Some(_) => Takes::Yes,
        None => Takes::NotKnown("its answer was not understood".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read as _, Write as _};
    use theseus_protocol::setup::{ADDITIONS, NEEDS};

    /// A provider that answers one request with `status` and `body`, and hands back what it was sent.
    fn answers(
        status: &'static str,
        body: &'static str,
    ) -> (String, std::thread::JoinHandle<String>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/", l.local_addr().unwrap());
        let served = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let (mut got, mut b) = (Vec::new(), [0u8; 4096]);
            while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = s.read(&mut b).unwrap();
                got.extend_from_slice(&b[..n]);
            }
            write!(
                s,
                "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            String::from_utf8(got).unwrap()
        });
        (base, served)
    }

    /// The template, with every maker at `base`.
    fn all_at(base: &str) -> (Config, At) {
        let base = base.trim_end_matches('/').to_string();
        let text = format!(
            "[model]\napi_base = \"{base}\"\n\n[judge]\napi_base = \"{base}\"\n\n[secrets]\nanthropic_api_key = \"op://v/i/f\"\n"
        );
        let (cfg, _) = Config::parse(&text).unwrap();
        let at = At {
            search: Some(format!("{base}/search")),
            discord: Some(base),
        };
        (cfg, at)
    }

    async fn asked(need: &Need, base: &str, key: &Secret) -> Takes {
        let (cfg, at) = all_at(base);
        takes(need, &cfg, &at, key).await
    }

    /// Each maker is asked in its own way, with the key in its header and never in the address.
    #[tokio::test]
    async fn a_key_is_taken_refused_or_not_known() {
        let key = Secret::new("made-up-key".into());
        for (need, line, header) in [
            (&NEEDS[0], "POST /v1/messages ", "x-api-key: made-up-key"),
            (
                &ADDITIONS[0],
                "GET /search?q=",
                "x-subscription-token: made-up-key",
            ),
            (
                &NEEDS[1],
                "POST /v1/systemone ",
                "authorization: Bearer made-up-key",
            ),
            (
                &ADDITIONS[1],
                "GET /api/v10/applications/@me ",
                "authorization: Bot made-up-key",
            ),
        ] {
            for (status, want) in [
                ("200 OK", Takes::Yes),
                ("401 Unauthorized", Takes::No),
                ("402 Payment Required", Takes::Unpaid),
                ("529 Busy", Takes::NotKnown("it answered 529".into())),
            ] {
                let (base, served) = answers(status, "{\"flags\": 524288}");
                assert_eq!(
                    asked(need, &base, &key).await,
                    want,
                    "{} {status}",
                    need.name
                );
                let sent = served.join().unwrap();
                assert!(
                    sent.starts_with(line) && sent.contains(header),
                    "the key goes in its header, and never in the address: {sent}"
                );
            }
        }
        // The same status is not the same word from every maker, and a bot's switch is read off what Discord says of it.
        let off = Takes::Closed("Message Content Intent");
        let not = |s: &str| Takes::NotKnown(s.into());
        for (need, status, body, want) in [
            // Not at Anthropic's own address, where it is an account without credit.
            (&NEEDS[0], "400 Bad Request", "{}", not("it answered 400")),
            (&NEEDS[0], "402 Payment Required", "{}", Takes::Unpaid),
            (&ADDITIONS[0], "422 Unprocessable Entity", "{}", Takes::No),
            (&NEEDS[1], "400 Bad Request", "{}", not("it answered 400")),
            (&ADDITIONS[1], "200 OK", "{\"flags\": 0}", off),
            (&ADDITIONS[1], "200 OK", "{\"flags\": 262144}", Takes::Yes),
            (
                &ADDITIONS[1],
                "200 OK",
                "{}",
                not("its answer was not understood"),
            ),
        ] {
            let (base, served) = answers(status, body);
            assert_eq!(
                asked(need, &base, &key).await,
                want,
                "{} {status} {body}",
                need.name
            );
            served.join().unwrap();
        }
        // Nobody listens there any more.
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        drop(l);
        assert_eq!(
            asked(&NEEDS[0], &base, &key).await,
            Takes::NotKnown("it could not be reached".into())
        );
        assert_eq!(
            asked(&NEEDS[0], &base, &Secret::new("two\nlines".into())).await,
            Takes::No
        );
    }
}
