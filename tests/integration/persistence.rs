//! Persistence-across-restart tests: the property the deploy docs promise —
//! "user data is never lost on redeploy". A redeploy is, from the app's point
//! of view, a process restart over the same data dir (the named volume / host
//! bind mount is reused). These drive the real HTTP surface, tear the server
//! down with `Harness::reopen`, and assert the data is still there afterwards.

use axum::http::StatusCode;

use super::common::{
    body_json, expect_status, future_exp, get, get_authed, mint_sso_token, post_authed, post_json,
    put_authed, urlencode, with_cookie, with_sso_cookie, Harness, SESSION_COOKIE,
};

#[tokio::test]
async fn a_note_written_before_a_restart_is_intact_after() {
    let h = Harness::fresh();
    let u = h.register("ada@example.lan", "passphrase-9");

    // Write a note through the real create + write handlers (encrypted blob on
    // disk, committed to the per-user git repo).
    let created = post_authed(
        &h,
        &u,
        "/api/files/create",
        &serde_json::json!({ "folder": "Journal", "title": "Persisted" }),
    )
    .await;
    assert_eq!(created.status(), StatusCode::OK);
    let path = body_json(created).await["path"]
        .as_str()
        .expect("create returns a path")
        .to_string();

    let body_text = "# Persisted\n\nthis must survive a redeploy";
    let wrote = put_authed(
        &h,
        &u,
        "/api/files/write",
        &serde_json::json!({ "path": path, "content": body_text }),
    )
    .await;
    assert_eq!(wrote.status(), StatusCode::OK);

    // Redeploy: drop the running state (incl. the in-memory session + space
    // cache) and boot fresh over the same data dir.
    let h = h.reopen();

    // The registry persisted: the same passphrase unlocks the same space.
    let u = h.reunlock("ada@example.lan", "passphrase-9").await;

    // And the note is byte-for-byte intact — decrypted from the blob the
    // previous process wrote.
    let read = get_authed(
        &h,
        &u,
        &format!("/api/files/read?path={}", urlencode(&path)),
    )
    .await;
    assert_eq!(read.status(), StatusCode::OK);
    assert_eq!(
        body_json(read).await["content"],
        body_text,
        "note content must survive the restart unchanged"
    );
}

#[tokio::test]
async fn the_user_registry_persists_and_blocks_re_registration_after_restart() {
    let h = Harness::fresh();
    let _ = h.register("ada@example.lan", "passphrase-9");

    // Before the restart a user exists.
    let before = body_json(h.send(get("/api/auth/status")).await).await;
    assert_eq!(before["any_users"], true);

    let h = h.reopen();

    // The freshly booted process loaded `.users.toml` from disk: still one user.
    let after = body_json(h.send(get("/api/auth/status")).await).await;
    assert_eq!(
        after["any_users"], true,
        "the registry must reload from disk on restart"
    );

    // Proof the mapping (not just the count) survived: re-registering the same
    // email is rejected as a duplicate rather than silently minting a new,
    // empty space that would shadow the persisted one.
    let dup = h
        .send(super::common::post_json(
            "/api/auth/init",
            &serde_json::json!({
                "email": "ada@example.lan",
                "passphrase": "passphrase-9",
            }),
        ))
        .await;
    assert_eq!(
        dup.status(),
        StatusCode::BAD_REQUEST,
        "an already-registered email must stay registered across a restart"
    );
}

/// The `name=value` value of the session cookie a response sets.
fn session_cookie_value(res: &axum::http::Response<axum::body::Body>) -> String {
    res.headers()
        .get(axum::http::header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .and_then(|pair| pair.split_once('='))
        .map(|(_, value)| value.to_string())
        .expect("a session Set-Cookie")
}

#[tokio::test]
async fn an_unlock_survives_a_restart_until_locked() {
    let h = Harness::fresh();
    let u = h.register("ada@example.lan", "passphrase-9");

    // A deploy recreates the process; the browser keeps its cookie.
    let h = h.reopen();
    let status = body_json(h.send(with_cookie(get("/api/auth/status"), &u)).await).await;
    assert_eq!(
        status["unlocked"], true,
        "no passkey or passphrase after a deploy"
    );
    let tree = h.send(with_cookie(get("/api/files/tree"), &u)).await;
    assert_eq!(
        tree.status(),
        StatusCode::OK,
        "the restored session decrypts the space"
    );

    // Lock is the explicit end: it holds across the next restart too.
    let locked = post_authed(&h, &u, "/api/auth/lock", &serde_json::json!({})).await;
    assert_eq!(locked.status(), StatusCode::NO_CONTENT);
    let h = h.reopen();
    let status = body_json(h.send(with_cookie(get("/api/auth/status"), &u)).await).await;
    assert_eq!(status["unlocked"], false);
    let tree = h.send(with_cookie(get("/api/files/tree"), &u)).await;
    assert_eq!(tree.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_drive_passkey_unlock_survives_a_restart() {
    const SECRET: &str = "persistence-sso-secret";
    const SUB: &str = "22222222-2222-4222-8222-222222222222";
    let h = Harness::with_sso(SECRET);
    let token = mint_sso_token(SECRET, SUB, "ada@drive.example", future_exp());
    let res = h
        .send(with_sso_cookie(
            post_json(
                "/api/auth/sso/provision",
                &serde_json::json!({
                    "passphrase": "provisioned-random-passphrase",
                    "credential_id_b64": "Y3JlZGVudGlhbA",
                    "prf_salt_b64": "c2FsdHk",
                    "wrapped_passphrase_b64": "d3JhcHBlZA",
                }),
            ),
            &token,
        ))
        .await;
    let cookie = session_cookie_value(&expect_status(res, StatusCode::CREATED));

    let h = h.reopen();
    let mut req = get("/api/auth/status");
    req.headers_mut().insert(
        axum::http::header::COOKIE,
        format!("{SESSION_COOKIE}={cookie}").parse().unwrap(),
    );
    let status = body_json(h.send(req).await).await;
    assert_eq!(status["unlocked"], true);
}
