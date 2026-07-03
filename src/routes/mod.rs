pub mod agent;
pub mod auth;
pub mod files;
pub mod health;
pub mod search;
pub mod static_files;

use axum::Router;
use axum_extra::extract::cookie::CookieJar;

use crate::error::{AppError, AppResult};
use crate::routes::auth::SessionCtx;
use crate::space::Space;
use crate::state::AppState;

/// Run blocking work (file I/O, age decrypt, git, scrypt) on the blocking pool
/// so async workers aren't pinned. A panic or cancellation surfaces as
/// `Internal`.
pub(crate) async fn run_blocking<F, T>(f: F) -> AppResult<T>
where
    F: FnOnce() -> AppResult<T> + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| AppError::Internal(format!("blocking join: {e}")))?
}

/// The shared skeleton of every session-gated JSON handler: authenticate the
/// request, then run the space operation on the blocking pool.
pub(crate) async fn with_space<T, F>(state: &AppState, jar: &CookieJar, f: F) -> AppResult<T>
where
    F: FnOnce(&age::secrecy::SecretString, &Space) -> AppResult<T> + Send + 'static,
    T: Send + 'static,
{
    let SessionCtx { passphrase, space } = auth::require_session(state, jar)?;
    run_blocking(move || f(&passphrase, &space)).await
}

pub fn build_router(state: AppState) -> Router {
    let api = Router::new()
        .merge(agent::router())
        .merge(auth::router())
        .merge(files::router())
        .merge(search::router())
        .with_state(state);

    Router::new()
        .merge(health::router())
        .nest("/api", api)
        .fallback(static_files::handler)
}
