use tauri::State;

use crate::dto::{SearchRequest, SearchResponse};
use crate::error::AppError;
use crate::search::retriever::SearchCancellation;
use crate::search::service;
use crate::storage::Storage;
use crate::AppState;

pub fn search_impl(
    storage: &Storage,
    cancellation: &SearchCancellation,
    req: SearchRequest,
) -> Result<SearchResponse, AppError> {
    service::search(storage, &req, Some(cancellation))
}

#[tauri::command]
pub async fn search(
    state: State<'_, AppState>,
    req: SearchRequest,
) -> Result<SearchResponse, AppError> {
    let storage = state.storage.clone();
    let cancel_tracker = state.search_cancel.clone();
    tokio::task::spawn_blocking(move || search_impl(&storage, &cancel_tracker, req))
        .await
        .map_err(|_| AppError::internal("Search task panicked"))?
}
