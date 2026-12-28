use super::{ApiError, internal};
use crate::identity::{accounts, auth};
use axum::{
    Extension, Json,
    extract::Path,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use tokio::task;
use uuid::Uuid;

fn failure(error: accounts::Failure) -> ApiError {
    match error {
        accounts::Failure::Conflict => (
            StatusCode::CONFLICT,
            "Account changed, or the last administrator would be removed.",
        ),
        accounts::Failure::Missing => (StatusCode::NOT_FOUND, "Account unavailable."),
        accounts::Failure::Invalid => (StatusCode::BAD_REQUEST, "Invalid username or password."),
        accounts::Failure::Error(error) => internal(error),
    }
}

pub(super) async fn list() -> Result<Json<Vec<accounts::User>>, ApiError> {
    task::spawn_blocking(accounts::list)
        .await
        .map_err(internal)?
        .map(Json)
        .map_err(internal)
}

pub(super) async fn owners() -> Result<Json<serde_json::Value>, ApiError> {
    task::spawn_blocking(|| -> anyhow::Result<_> {
        let row = crate::storage::connect()?.query_one(
            "SELECT coalesce(jsonb_agg(o ORDER BY o.name,o.id),'[]') FROM vmotter.resource_owners o",
            &[],
        )?;
        Ok(Json(row.get(0)))
    })
    .await
    .map_err(internal)?
    .map_err(internal)
}

pub(super) async fn create(
    principal: Option<Extension<auth::Principal>>,
    Json(input): Json<accounts::Create>,
) -> Result<impl IntoResponse, ApiError> {
    task::spawn_blocking(move || accounts::create(input, principal.map(|Extension(actor)| actor.0)))
        .await
        .map_err(internal)?
        .map(|user| (StatusCode::CREATED, Json(user)))
        .map_err(failure)
}

pub(super) async fn update(
    principal: Option<Extension<auth::Principal>>,
    Path(id): Path<Uuid>,
    Json(input): Json<accounts::Update>,
) -> Result<Json<accounts::User>, ApiError> {
    task::spawn_blocking(move || {
        accounts::update(id, input, principal.map(|Extension(actor)| actor.0))
    })
    .await
    .map_err(internal)?
    .map(Json)
    .map_err(failure)
}

pub(super) async fn current(
    headers: HeaderMap,
) -> Result<Json<Option<accounts::Account>>, ApiError> {
    let Some(cookie) =
        auth::session_cookie(&headers).filter(|cookie| accounts::managed_cookie(*cookie))
    else {
        return Ok(Json(None));
    };
    task::spawn_blocking(move || accounts::current(&auth::session_hash(cookie)))
        .await
        .map_err(internal)?
        .map(Json)
        .map_err(internal)
}
