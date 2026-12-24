//! Whether the provider takes a key (issue 168): asked once, where a person gives it, and where a setup says that it is there.
//! The list of models is read, which costs nothing.

use std::time::Duration;

use crate::secrets::Secret;

/// What the provider said of a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Takes {
    Yes,
    /// It does not know the key, or the key may do nothing.
    No,
    /// It was not reached, or answered something else: why, with no word of its answer.
    NotKnown(String),
}

/// Ask the Messages API at `base` whether it takes `key`.
pub async fn takes(base: &str, key: &Secret) -> Takes {
    let Ok(mut value) = reqwest::header::HeaderValue::from_str(key.expose()) else {
        return Takes::No;
    };
    value.set_sensitive(true);
    let http = reqwest::Client::builder()
        .user_agent(format!("theseus/{}", crate::VERSION))
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build();
    let sent = match http {
        Ok(h) => {
            h.get(format!("{}/v1/models?limit=1", base.trim_end_matches('/')))
                .header("x-api-key", value)
                .header("anthropic-version", "2023-06-01")
                .send()
                .await
        }
        Err(e) => Err(e),
    };
    match sent.map(|r| r.status()) {
        Ok(s) if s.is_success() => Takes::Yes,
        Ok(s) if matches!(s.as_u16(), 401 | 403) => Takes::No,
        Ok(s) => Takes::NotKnown(format!("it answered {}", s.as_u16())),
        Err(e) if e.is_timeout() => Takes::NotKnown("it did not answer within 20 seconds".into()),
        Err(_) => Takes::NotKnown("it could not be reached".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read as _, Write as _};

    /// A provider that answers one request with `status`, and hands back what it was sent.
    fn answers(status: &'static str) -> (String, std::thread::JoinHandle<String>) {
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
                "HTTP/1.1 {status}\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}"
            )
            .unwrap();
            String::from_utf8(got).unwrap()
        });
        (base, served)
    }

    #[tokio::test]
    async fn a_key_is_taken_refused_or_not_known() {
        let key = Secret::new("made-up-key".into());
        for (status, want) in [
            ("200 OK", Takes::Yes),
            ("401 Unauthorized", Takes::No),
            ("529 Busy", Takes::NotKnown("it answered 529".into())),
        ] {
            let (base, served) = answers(status);
            assert_eq!(takes(&base, &key).await, want, "{status}");
            let sent = served.join().unwrap();
            assert!(
                sent.starts_with("GET /v1/models?limit=1 ")
                    && sent.contains("x-api-key: made-up-key"),
                "the key goes in its header, and never in the address: {sent}"
            );
        }
        // Nobody listens there any more.
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        drop(l);
        assert_eq!(
            takes(&base, &key).await,
            Takes::NotKnown("it could not be reached".into())
        );
        assert_eq!(
            takes(&base, &Secret::new("two\nlines".into())).await,
            Takes::No
        );
    }
}
