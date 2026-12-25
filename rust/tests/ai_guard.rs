// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.

use std::collections::HashMap;
use std::time::Duration;

use casendex::ai::{self, BackendConfig};
use casendex::{Clock, Rcm};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[tokio::test]
async fn disabled_backend_does_not_connect() {
    let config = BackendConfig::from_env(&HashMap::new()).unwrap();
    assert!(!config.enabled);
    let started = std::time::Instant::now();
    let err = ai::complete(
        &config,
        &[json!({"role":"user","content":"219-09-9999"})],
        &[],
    )
    .await;
    assert!(err.unwrap_err().contains("disabled"));
    assert!(started.elapsed() < Duration::from_millis(200));
}

#[tokio::test]
async fn mock_backend_redacts_and_chat_is_advisory() {
    let dir = std::env::temp_dir().join(format!("rcmai-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let rcm = Rcm::open(
        dir.join("rcm.sqlite3"),
        Clock::fixed("2026-01-15T12:00:00+00:00"),
    )
    .await
    .unwrap();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let seen2 = seen.clone();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 64 * 1024];
        let n = sock.read(&mut buf).await.unwrap_or(0);
        *seen2.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).into();
        let body = br#"{"choices":[{"message":{"role":"assistant","content":"noted"}}]}"#;
        let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
        let _ = sock.write_all(resp.as_bytes()).await;
        let _ = sock.write_all(body).await;
    });
    let mut on = HashMap::new();
    on.insert("REPO_AI_ENABLED".into(), "1".into());
    on.insert(
        "REPO_AI_BASE_URL".into(),
        format!("http://127.0.0.1:{port}/v1"),
    );
    on.insert("REPO_AI_MODEL".into(), "mock".into());
    let config = BackendConfig::from_env(&on).unwrap();
    let reply = ai::complete(
        &config,
        &[json!({"role":"user","content":"why variance ssn 219-09-9999"})],
        &[],
    )
    .await
    .unwrap();
    assert_eq!(reply["content"], "noted");
    let captured = seen.lock().unwrap().clone();
    assert!(captured.contains("[SSN]"), "{captured}");
    assert!(!captured.contains("219-09-9999"));
    let _ = rcm;
    let _ = std::fs::remove_dir_all(dir);
}
