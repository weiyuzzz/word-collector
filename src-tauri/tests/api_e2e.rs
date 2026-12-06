//! 端到端验证（mock 服务端）：离线采集 → 联网补发、token 撤销后 401、
//! 登录/撤销往返。Word Island 真实服务端尚未落地前，以此验证客户端
//! 对约定接口的调用；真实服务端就绪后，同一流程应对着真服务再跑一遍。

#[path = "mock_server.rs"]
mod mock_server;

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use mock_server::MockServer;
use word_collector::store::{self, WordStatus};
use word_collector::sync::{flush_outbox, ApiClient, ApiError};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "word-collector-api-e2e-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn json(value: serde_json::Value) -> String {
    serde_json::to_string(&value).unwrap()
}

/// 模拟离线采集 3 个词（perform_capture 的落盘部分：记待同步 + 进队列），
/// 然后对着挂掉的地址补发失败、队列无丢失，再对着 mock 服务端补发成功，
/// 服务端按序收到 3 个词（含重复词两次）。
#[test]
fn offline_capture_then_flush_in_order() {
    let dir = temp_dir("offline-flush");
    let words_path = store::words_path(&dir);
    let outbox_path = store::outbox_path(&dir);

    // 离线采 3 个词。
    for w in ["apple", "banana", "apple"] {
        store::record_word(&words_path, w, WordStatus::Pending).unwrap();
        store::enqueue(&outbox_path, w).unwrap();
    }
    assert_eq!(store::load_outbox(&outbox_path).len(), 3);

    // 1) 服务端不可达：补发失败，3 个词一个不少。
    let dead = ApiClient::new("http://127.0.0.1:1").unwrap();
    let err = flush_outbox(&dead, "tok-abc", "Linux", &words_path, &outbox_path).unwrap_err();
    assert!(matches!(err, ApiError::Network(_)), "unexpected: {err:?}");
    assert_eq!(store::load_outbox(&outbox_path).len(), 3);
    assert!(store::load_words(&words_path)
        .iter()
        .all(|e| e.status == WordStatus::Pending));

    // 2) 联网后补发：mock 服务端按序收词并全部确认。
    let received = Arc::new(Mutex::new(Vec::<String>::new()));
    let received_clone = Arc::clone(&received);
    let server = MockServer::start(move |method, path, body| {
        assert_eq!(method, "POST");
        assert_eq!(path, "/api/inbox/words");
        let v: serde_json::Value = serde_json::from_str(body).unwrap();
        let words: Vec<String> = serde_json::from_value(v["words"].clone()).unwrap();
        received_clone.lock().unwrap().extend(words.clone());
        (200, json(serde_json::json!({ "accepted": words })))
    });
    let client = ApiClient::new(&server.url()).unwrap();
    let report = flush_outbox(&client, "tok-abc", "Linux", &words_path, &outbox_path).unwrap();
    assert_eq!(report.sent, 3);
    assert_eq!(report.remaining, 0);
    // 服务端按序收到 3 个词，重复词出现两次（采集不去重）。
    assert_eq!(*received.lock().unwrap(), ["apple", "banana", "apple"]);
    assert!(store::load_outbox(&outbox_path).is_empty());
    assert!(store::load_words(&words_path)
        .iter()
        .all(|e| e.status == WordStatus::Synced));
    assert_eq!(server.requests().len(), 1);
    assert_eq!(server.requests()[0].auth, "Bearer tok-abc");

    let _ = fs::remove_dir_all(&dir);
}

/// token 被撤销后同步失败并返回 401，队列保留、单词仍待同步（等重新登录后补发）。
#[test]
fn revoked_token_flush_fails_unauthorized_and_keeps_queue() {
    let dir = temp_dir("revoked");
    let words_path = store::words_path(&dir);
    let outbox_path = store::outbox_path(&dir);
    store::record_word(&words_path, "apple", WordStatus::Pending).unwrap();
    store::enqueue(&outbox_path, "apple").unwrap();

    let server = MockServer::start(|_, path, _| {
        assert_eq!(path, "/api/inbox/words");
        (401, json(serde_json::json!({ "message": "token 已撤销" })))
    });
    let client = ApiClient::new(&server.url()).unwrap();
    let err = flush_outbox(&client, "tok-dead", "Linux", &words_path, &outbox_path).unwrap_err();
    assert!(matches!(err, ApiError::Unauthorized), "unexpected: {err:?}");
    assert_eq!(store::load_outbox(&outbox_path).len(), 1);
    assert_eq!(store::load_words(&words_path)[0].status, WordStatus::Pending);

    let _ = fs::remove_dir_all(&dir);
}

/// 登录换 token → 撤销 token 的往返：请求方法/路径/体符合约定。
#[test]
fn login_then_revoke_round_trip() {
    let server = MockServer::start(|method, path, body| match (method, path) {
        ("POST", "/api/auth/app-token") => {
            let v: serde_json::Value = serde_json::from_str(body).unwrap();
            assert_eq!(v["username"], "perez");
            assert_eq!(v["deviceName"], "Linux");
            assert!(v["deviceOs"].is_string());
            (
                200,
                json(serde_json::json!({
                    "token": "tok-abc",
                    "expiresAt": "2026-03-06T00:00:00.000Z"
                })),
            )
        }
        ("DELETE", "/api/auth/app-token") => (200, "{}".to_string()),
        _ => (404, "{}".to_string()),
    });
    let client = ApiClient::new(&server.url()).unwrap();
    let resp = client.login("perez", "secret", "Linux").unwrap();
    assert_eq!(resp.token, "tok-abc");
    client.revoke(&resp.token).unwrap();

    let reqs = server.requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].method, "POST");
    assert_eq!(reqs[0].path, "/api/auth/app-token");
    assert_eq!(reqs[1].method, "DELETE");
    assert_eq!(reqs[1].auth, "Bearer tok-abc");
}
