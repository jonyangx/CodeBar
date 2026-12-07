use std::time::Duration;

use codebar::config::ServerConfig;
use codebar::server::mobile::MobileServer;
use reqwest::{Client, RequestBuilder, StatusCode};
use serde_json::{json, Value};
use tokio::net::TcpListener;

const HOOK_TOKEN: &str = "test-hook-token";
const UI_TOKEN: &str = "test-ui-token";
const HTML: &str = "<html><body>Mobile app test page</body></html>";

async fn bind(port: u16) -> std::io::Result<MobileServer> {
    MobileServer::bind(
        ServerConfig {
            port,
            ..ServerConfig::default()
        },
        HOOK_TOKEN,
        UI_TOKEN,
        HTML,
    )
    .await
}

fn ui_request(request: RequestBuilder) -> RequestBuilder {
    request.header("Cookie", format!("codebar_ui={UI_TOKEN}"))
}

fn hook_input(session: &str, event: &str) -> Value {
    json!({"session_id": session, "hook_event_name": event, "tool_name": "Bash"})
}

#[tokio::test]
async fn mobile_exposes_only_the_assigned_routes_on_each_listener() {
    let server = bind(0).await.unwrap();
    let lan = format!("http://127.0.0.1:{}", server.hook_port());
    let ui = format!("http://127.0.0.1:{}", server.ui_port());
    let client = Client::new();

    for path in ["/hook", "/hooks", "/api/hook", "/hook/claude", "/hook/pi", "/hook/agy"] {
        let event = hook_input(path, "PreToolUse");
        let accepted = client
            .post(format!("{lan}{path}"))
            .bearer_auth(HOOK_TOKEN)
            .json(&event)
            .send()
            .await
            .unwrap();
        assert_eq!(accepted.status(), StatusCode::OK, "{path}");
        let missing = ui_request(client.post(format!("{ui}{path}")))
            .header("Origin", &ui)
            .bearer_auth(HOOK_TOKEN)
            .json(&event)
            .send()
            .await
            .unwrap();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND, "{path}");
    }

    for path in [
        "/",
        "/health",
        "/api/sessions",
        "/api/sessions/s",
        "/api/events",
    ] {
        let response = ui_request(client.get(format!("{lan}{path}")))
            .bearer_auth(HOOK_TOKEN)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
    for path in ["/response", "/api/pending/interaction/respond"] {
        let response = ui_request(client.post(format!("{lan}{path}")))
            .bearer_auth(HOOK_TOKEN)
            .json(&json!({"decision": "allow"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
    let response = client.get(format!("{lan}/hook")).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);

    let index = ui_request(client.get(&ui)).send().await.unwrap();
    assert_eq!(index.status(), StatusCode::OK);
    assert_eq!(index.text().await.unwrap(), HTML);
    let sessions: Value = ui_request(client.get(format!("{ui}/api/sessions")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(sessions["sessions"].as_array().unwrap().len(), 6);
    server.stop().await.unwrap();
}

#[tokio::test]
async fn mobile_empty_tokens_disable_authentication() {
    let server = MobileServer::bind(
        ServerConfig::default(),
        "",
        "",
        HTML,
    )
    .await
    .unwrap();
    let lan = format!("http://127.0.0.1:{}", server.hook_port());
    let ui = format!("http://127.0.0.1:{}", server.ui_port());
    let client = Client::new();

    let accepted = client
        .post(format!("{lan}/hook/claude"))
        .json(&hook_input("open", "SessionStart"))
        .send()
        .await
        .unwrap();
    assert_eq!(accepted.status(), StatusCode::OK);

    let index = client.get(&ui).send().await.unwrap();
    assert_eq!(index.status(), StatusCode::OK);
    assert_eq!(index.text().await.unwrap(), HTML);
    let health = client.get(format!("{ui}/health")).send().await.unwrap();
    assert_eq!(health.status(), StatusCode::OK);
    let deleted: Value = client
        .delete(format!("{ui}/api/sessions/open"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(deleted["success"], true);
    server.stop().await.unwrap();
}

#[tokio::test]
async fn mobile_hook_auth_uses_the_bearer_header_only() {
    let server = bind(0).await.unwrap();
    let url = format!("http://127.0.0.1:{}/hook", server.hook_port());
    let client = Client::new();
    for request in [
        client.post(&url),
        ui_request(client.post(&url)),
        client.post(&url).bearer_auth(UI_TOKEN),
        client
            .post(&url)
            .bearer_auth(format!("{HOOK_TOKEN}-invalid")),
        client
            .post(&url)
            .bearer_auth(HOOK_TOKEN)
            .bearer_auth(HOOK_TOKEN),
    ] {
        let response = request
            .header("Origin", "https://example.test")
            .json(&hook_input("unauthorized", "PreToolUse"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert!(response
            .headers()
            .get("Access-Control-Allow-Origin")
            .is_none());
    }
    server.stop().await.unwrap();
}

#[tokio::test]
async fn mobile_ui_checks_exact_host_cookie_and_mutation_origin() {
    let server = bind(0).await.unwrap();
    let ui = format!("http://127.0.0.1:{}", server.ui_port());
    let client = Client::new();
    let health = format!("{ui}/health");
    for request in [
        client.get(&health),
        client.get(&health).bearer_auth(HOOK_TOKEN),
        client
            .get(&health)
            .header("Cookie", format!("codebar_ui={UI_TOKEN}-invalid")),
        ui_request(client.get(&health)).header("Host", format!("localhost:{}", server.ui_port())),
        ui_request(client.get(&health)).header("Cookie", format!("codebar_ui={UI_TOKEN}-invalid")),
    ] {
        let response = request.send().await.unwrap();
        assert!(response.status().is_client_error());
    }
    let health_status = ui_request(client.get(health))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(health_status, StatusCode::OK);

    let session = format!("{ui}/api/sessions/protected");
    let lan = format!("http://127.0.0.1:{}/hook", server.hook_port());
    client
        .post(lan)
        .bearer_auth(HOOK_TOKEN)
        .json(&hook_input("protected", "SessionStart"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();

    for request in [
        client.delete(&session),
        client
            .delete(&session)
            .header("Origin", "https://example.test"),
        client
            .delete(&session)
            .header("Origin", "http://127.0.0.1:1"),
        client.delete(&session).header("Origin", "null"),
        client
            .delete(&session)
            .header("Origin", &ui)
            .header("Origin", "https://example.test"),
    ] {
        let response = ui_request(request).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert!(response
            .headers()
            .get("Access-Control-Allow-Origin")
            .is_none());
    }
    let deleted: Value = ui_request(client.delete(&session))
        .header("Origin", &ui)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(deleted["success"], true);
    server.stop().await.unwrap();
}

#[tokio::test]
async fn mobile_places_bounded_deduplicated_claude_narratives_before_tools() {
    let server = bind(0).await.unwrap();
    let hook = format!("http://127.0.0.1:{}/hook", server.hook_port());
    let ui = format!("http://127.0.0.1:{}/api/sessions", server.ui_port());
    let client = Client::new();
    let transcript = std::env::temp_dir().join(format!("codebar-{}.jsonl", uuid::Uuid::new_v4()));
    tokio::fs::write(
        &transcript,
        concat!(r#"{"type":"assistant","uuid":"local","message":{"content":[{"type":"text","text":"phone filesystem contents"}]}}"#, "\n"),
    )
    .await
    .unwrap();
    let text = "中".repeat(8_001);
    let mut input = hook_input("session", "PreToolUse");
    input["transcript_path"] = json!(transcript);
    input["transcriptPath"] = json!(transcript);
    input["codebar_narratives"] = json!((0..21)
        .map(|id| json!({"id": id.to_string(), "text": if id == 0 { &text } else { "narrative" }}))
        .collect::<Vec<_>>());
    let send = async |input: &Value| {
        client
            .post(&hook)
            .bearer_auth(HOOK_TOKEN)
            .json(input)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
    };
    send(&input).await;
    tokio::fs::remove_file(&transcript).await.unwrap();
    send(&input).await;
    let mut pi = input.clone();
    pi["session_id"] = json!("pi");
    pi["client"] = json!("pi-agent");
    send(&pi).await;
    input["session_id"] = json!("other");
    send(&input).await;

    let fetch_events = async |id: &str| {
        let session: Value = ui_request(client.get(format!("{ui}/{id}")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        session["events"].as_array().unwrap().clone()
    };
    let events = fetch_events("session").await;
    assert_eq!(events.len(), 22);
    assert_eq!(
        events[0]["assistant_message"]
            .as_str()
            .unwrap()
            .chars()
            .count(),
        8_000
    );
    assert!(events[..20]
        .iter()
        .all(|event| event["hook_event_name"] == "AssistantNarrative"));
    for event in &events[20..] {
        assert_eq!(event["hook_event_name"], "PreToolUse");
        assert!(event["raw"].get("transcript_path").is_none());
        assert!(event["raw"].get("transcriptPath").is_none());
        assert!(event["raw"].get("codebar_narratives").is_none());
    }
    assert_eq!(fetch_events("other").await.len(), 21);
    assert_eq!(fetch_events("pi").await.len(), 1);
    server.stop().await.unwrap();
}

#[tokio::test]
async fn mobile_stop_releases_hooks_and_sse_before_rebinding() {
    let server = bind(0).await.unwrap();
    let port = server.hook_port();
    let ui_port = server.ui_port();
    let hook = format!("http://127.0.0.1:{port}/hook/claude");
    let ui = format!("http://127.0.0.1:{ui_port}");
    let client = Client::new();
    let mut sse = ui_request(client.get(format!("{ui}/api/events")))
        .send()
        .await
        .unwrap();
    assert_eq!(sse.status(), StatusCode::OK);
    let hook_client = client.clone();
    let blocking = tokio::spawn(async move {
        hook_client
            .post(hook)
            .bearer_auth(HOOK_TOKEN)
            .json(&hook_input("pending", "PermissionRequest"))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    });
    let registration = tokio::time::timeout(Duration::from_secs(2), sse.chunk())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(String::from_utf8_lossy(&registration).contains("waiting_confirmation"));

    let error = bind(port)
        .await
        .err()
        .expect("a second server cannot bind the LAN port");
    assert_eq!(error.kind(), std::io::ErrorKind::AddrInUse);
    tokio::time::timeout(Duration::from_secs(2), server.stop())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(blocking.await.unwrap()["continue"], true);
    let shutdown = sse.chunk().await.unwrap().unwrap();
    assert!(String::from_utf8_lossy(&shutdown).contains("event: shutdown"));
    assert!(sse.chunk().await.unwrap().is_none());

    let released_ui = TcpListener::bind(("127.0.0.1", ui_port)).await.unwrap();
    let restarted = bind(port).await.unwrap();
    assert_eq!(restarted.hook_port(), port);
    assert_ne!(restarted.ui_port(), ui_port);
    drop(released_ui);
    restarted.stop().await.unwrap();
}
