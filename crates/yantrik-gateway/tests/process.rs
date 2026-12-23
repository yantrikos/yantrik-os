//! #1854 step 1. Run the real gateway listener, HTTP client and pump in a
//! child. A second child supplies a fake shell decision. The test process
//! drives both ends of the stream so the kill point needs no timing guess.
//! No service, installed shell, adapter or real provider is involved.
#![cfg(target_os = "linux")]

#[path = "process/fixture.rs"]
mod fixture;

use fixture::{token, Process, CANARY, WAIT};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::net::UnixStream;
use std::time::Instant;
use yantrik_gateway::http;

fn setup() -> (Process, Process, TcpListener) {
    let provider = TcpListener::bind("127.0.0.1:0").unwrap();
    provider.set_nonblocking(true).unwrap();
    let mut gateway = Process::gateway();
    let shell = gateway.shell(provider.local_addr().unwrap().port());
    gateway.introduce(&shell);
    (gateway, shell, provider)
}

fn request(gateway: &Process, path: &str, headers: &str, body: &str) -> BufReader<TcpStream> {
    let mut client = TcpStream::connect(("127.0.0.1", gateway.port)).unwrap();
    client.set_read_timeout(Some(WAIT)).unwrap();
    client.set_write_timeout(Some(WAIT)).unwrap();
    let method = if body.is_empty() { "GET" } else { "POST" };
    write!(client, "{method} /v1/{path} HTTP/1.1\r\n{headers}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    BufReader::new(client)
}

fn headers(index: u8) -> String {
    format!(
        "Host: localhost\r\nAuthorization: Bearer {}\r\n",
        token(index)
    )
}

fn chat(gateway: &Process, headers: &str, model: &str) -> BufReader<TcpStream> {
    let body =
        json!({"model":model,"stream":true,"messages":[{"role":"user","content":"Count to 400"}]});
    request(gateway, "chat/completions", headers, &body.to_string())
}

fn head(reader: &mut BufReader<TcpStream>, status: u16) {
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(line.starts_with(&format!("HTTP/1.1 {status} ")), "{line:?}");
    loop {
        line.clear();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        assert!(!line.contains(CANARY));
        if line == "\r\n" {
            break;
        }
    }
}

fn response(mut client: BufReader<TcpStream>, status: u16) -> Value {
    head(&mut client, status);
    let mut text = String::new();
    client.read_to_string(&mut text).unwrap();
    assert!(!text.contains(CANARY));
    serde_json::from_str(&text).unwrap()
}

fn no_send(provider: &TcpListener) {
    assert_eq!(
        provider.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn gateway_checks_the_grant_origin_host_and_private_context_before_sending() {
    let (gateway, _shell, provider) = setup();
    for (index, harness) in [(1, "pi"), (2, "hermes"), (3, "mind")] {
        let auth = format!("{}X-Harness: someone-else\r\n", headers(index));
        assert_eq!(
            response(request(&gateway, "whoami", &auth, ""), 200),
            json!({"harness":harness})
        );
        let models = response(request(&gateway, "models", &auth, ""), 200);
        assert_eq!(
            models["data"][0]["yantrik"]["picked"],
            format!("fixture/{harness}-pick")
        );
        let refused = response(chat(&gateway, &auth, "closed/model"), 403);
        assert_eq!(refused["error"]["code"], "private_context_not_shared");
    }
    for (auth, status, code) in [
        ("Host: localhost\r\n".into(), 401, "invalid_token"),
        (headers(99), 401, "invalid_token"),
        (
            format!("{}Origin: https://example.invalid\r\n", headers(1)),
            403,
            "origin_refused",
        ),
        (
            headers(2).replace("localhost", "example.invalid"),
            403,
            "host_refused",
        ),
    ] {
        assert_eq!(
            response(chat(&gateway, &auth, "picked"), status)["error"]["code"],
            code
        );
    }
    no_send(&provider);
}

#[test]
fn revoking_one_grant_closes_its_next_send_and_leaves_the_sibling_alone() {
    let (mut gateway, _shell, provider) = setup();
    let who = |g: &Process, index| response(request(g, "whoami", &headers(index), ""), 200);
    assert_eq!(who(&gateway, 1)["harness"], "pi");
    gateway.revoke_pi();
    let denied = response(chat(&gateway, &headers(1), "picked"), 401);
    assert_eq!(denied["error"]["code"], "invalid_token");
    assert_eq!(who(&gateway, 2)["harness"], "hermes");
    no_send(&provider);
}

#[test]
fn neither_a_same_uid_client_nor_a_replacement_at_the_old_address_is_the_pinned_peer() {
    let (mut gateway, shell, provider) = setup();
    let mut wrong = UnixStream::connect_addr(&gateway.shell_address()).unwrap();
    wrong.set_read_timeout(Some(WAIT)).unwrap();
    assert_eq!(wrong.read(&mut [0; 2]).unwrap(), 0);

    shell.kill();
    let replacement = gateway.shell(provider.local_addr().unwrap().port());
    assert_eq!(
        response(chat(&gateway, &headers(1), "picked"), 503)["error"]["code"],
        "no_shell"
    );
    no_send(&provider);
    gateway.introduce(&replacement);
    let refused = response(chat(&gateway, &headers(1), "closed/model"), 403);
    assert_eq!(refused["error"]["code"], "private_context_not_shared");
}

// Cut exactly inside 319 between SSE deltas. The receiver has seen
// "31", the provider has not yet written the "9" or the completion marker.
fn event() -> (String, String) {
    let numbers = (1..=400)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let (start, end) = numbers.split_at(numbers.find("319").unwrap() + 2);
    let delta = |text: &str| {
        let data = json!({"choices":[{"delta":{"content":text}}]});
        format!("data: {data}\n\n")
    };
    (delta(start), format!("{}data: [DONE]\n\n", delta(end)))
}

fn accept(provider: &TcpListener) -> TcpStream {
    let deadline = Instant::now() + WAIT;
    loop {
        match provider.accept() {
            Ok((socket, _)) => {
                socket.set_nonblocking(false).unwrap();
                socket.set_read_timeout(Some(WAIT)).unwrap();
                socket.set_write_timeout(Some(WAIT)).unwrap();
                return socket;
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(e) => panic!("waiting for a provider request: {e}"),
        }
    }
}

fn mid_reply(
    gateway: &Process,
    provider: &TcpListener,
    index: u8,
    harness: &str,
) -> (TcpStream, BufReader<TcpStream>) {
    let mut client = chat(gateway, &headers(index), "picked");
    let mut server = accept(provider);
    let sent = http::read_request(&mut server).unwrap();
    assert_eq!(sent.path, "/v1/chat/completions");
    assert_eq!(sent.bearer(), Some(CANARY));
    assert!(!sent.headers.iter().any(|(_, v)| v.contains(&token(index))));
    let body: Value = serde_json::from_slice(&sent.body).unwrap();
    assert_eq!(body["model"], format!("{harness}-pick"));
    assert_eq!(body["stream"], true);
    let (first, _) = event();
    http::write_head(&mut server, 200, "text/event-stream").unwrap();
    server.write_all(first.as_bytes()).unwrap();
    head(&mut client, 200);
    let mut got = vec![0; first.len()];
    client.read_exact(&mut got).unwrap();
    assert_eq!(got, first.as_bytes());
    (server, client)
}

#[test]
fn shell_restart_preserves_exactly_one_stream_but_cannot_authorize_a_new_send() {
    let (mut gateway, mut shell, provider) = setup();
    for (index, harness) in [(1, "pi"), (2, "hermes")] {
        let (mut server, mut client) = mid_reply(&gateway, &provider, index, harness);
        shell.kill();
        assert_eq!(
            response(chat(&gateway, &headers(index), "picked"), 503)["error"]["code"],
            "no_shell"
        );
        no_send(&provider);
        shell = gateway.shell(provider.local_addr().unwrap().port());
        gateway.introduce(&shell);
        let (_, rest) = event();
        server.write_all(rest.as_bytes()).unwrap();
        drop(server);
        let mut received = String::new();
        client.read_to_string(&mut received).unwrap();
        assert_eq!(received, rest);
        no_send(&provider);
    }
}

#[test]
fn gateway_death_with_or_without_shell_loss_cuts_both_sockets_mid_number() {
    for both in [false, true] {
        for (index, harness) in [(1, "pi"), (2, "hermes")] {
            let (gateway, shell, provider) = setup();
            let (mut server, mut client) = mid_reply(&gateway, &provider, index, harness);
            if both {
                shell.kill();
            }
            gateway.kill();
            // Neither an extra byte (including [DONE]) nor a read timeout is EOF.
            assert_eq!(client.read(&mut [0]).unwrap(), 0);
            assert_eq!(server.read(&mut [0]).unwrap(), 0);
            no_send(&provider);
        }
    }
}
