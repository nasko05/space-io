use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use axum_extra::extract::cookie::CookieJar;
use serde::{Deserialize, Serialize};

use crate::error::AppResult;
use crate::routes::with_space;
use crate::space::search;
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new().route("/search", get(get_search))
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
}

#[derive(Serialize)]
struct SearchHitDto {
    path: String,
    title: Option<String>,
    snippet: String,
}

impl From<search::SearchHit> for SearchHitDto {
    /// The ranking `score` is deliberately dropped: it orders the hits
    /// server-side and is not part of the wire contract.
    fn from(hit: search::SearchHit) -> Self {
        Self {
            path: hit.path,
            title: hit.title,
            snippet: hit.snippet,
        }
    }
}

#[derive(Serialize)]
struct SearchResponse {
    hits: Vec<SearchHitDto>,
}

async fn get_search(
    State(state): State<AppState>,
    jar: CookieJar,
    Query(q): Query<SearchQuery>,
) -> AppResult<Json<SearchResponse>> {
    let hits = with_space(&state, &jar, move |pass, space| {
        search::search(space, pass, &q.q)
    })
    .await?
    .into_iter()
    .map(SearchHitDto::from)
    .collect();
    Ok(Json(SearchResponse { hits }))
}
