//! Photos reads the person's own folders, and nothing it holds may leave the machine: the crate
//! names no network crate, and none of the OS's own crates that reach out (the mind, the chat,
//! the web search, the gateway, the egress proxy).

#[test]
fn the_manifest_names_no_network_crate() {
    let manifest = include_str!("../Cargo.toml");
    let mut in_deps = false;
    let mut names = Vec::new();
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_deps = line.contains("dependencies");
            continue;
        }
        if in_deps && !line.starts_with('#') {
            if let Some((name, _)) = line.split_once('=') {
                names.push(name.trim().to_string());
            }
        }
    }
    assert!(!names.is_empty(), "the dependency tables were read");
    const NETWORK: &[&str] = &[
        "reqwest", "hyper", "ureq", "curl", "isahc", "surf", "attohttpc", "minreq", "tokio", "async-std", "mio", "socket2", "tungstenite", "tokio-tungstenite",
        "websocket", "native-tls", "rustls", "openssl", "h2", "quinn", "zbus", "axum", "warp", "actix-web", "tonic", "lettre", "imap", "hf-hub",
        "yantrik-egress", "yantrik-web-search", "yantrik-gateway", "yantrik-chat", "yantrik-companion", "yantrik-brain", "yantrik-ml", "yantrik-app",
        "yantrik-ipc-transport", "yantrik-service-sdk",
    ];
    let bad: Vec<_> = names.iter().filter(|n| NETWORK.contains(&n.as_str())).collect();
    assert!(bad.is_empty(), "network crates in yantrik-photos: {bad:?}");
}
