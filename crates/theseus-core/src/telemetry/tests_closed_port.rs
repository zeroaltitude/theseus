//! The "nothing listens here" endpoint the exporter's tests post to: it stays
//! theirs for as long as they run, so no receiver beside them can be given it
//! and be sent their batches.

use std::io::ErrorKind;

use super::tests::closed_port;

#[tokio::test]
async fn a_closed_port_refuses_and_cannot_be_taken_by_another_test() {
    let endpoint = closed_port().await;
    let addr = endpoint.strip_prefix("http://").expect("an http URL");
    let taken = tokio::net::TcpListener::bind(addr).await;
    assert_eq!(
        taken.err().map(|e| e.kind()),
        Some(ErrorKind::AddrInUse),
        "another receiver could be given {addr}"
    );
    let refused = tokio::net::TcpStream::connect(addr).await;
    assert_eq!(
        refused.err().map(|e| e.kind()),
        Some(ErrorKind::ConnectionRefused),
        "nothing answers on {addr}"
    );
}
