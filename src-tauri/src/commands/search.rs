use std::sync::Arc;

use tauri::State;

use crate::dto::{SearchRequest, SearchResponse};
use crate::error::AppError;
use crate::search::retriever::SearchCancellation;
use crate::search::service;
use crate::semantic::manager::SemanticManager;
use crate::storage::Storage;
use crate::AppState;

pub fn search_impl(
    storage: &Storage,
    cancellation: &SearchCancellation,
    req: SearchRequest,
) -> Result<SearchResponse, AppError> {
    service::search(storage, &req, Some(cancellation))
}

pub fn search_with_semantic_impl(
    storage: &Storage,
    cancellation: &SearchCancellation,
    semantic: &SemanticManager,
    req: SearchRequest,
) -> Result<SearchResponse, AppError> {
    service::search_with_semantic(storage, &req, Some(cancellation), Some(semantic))
}

#[tauri::command]
pub async fn search(
    state: State<'_, AppState>,
    req: SearchRequest,
) -> Result<SearchResponse, AppError> {
    let storage = state.storage.clone();
    let cancel_tracker = state.search_cancel.clone();
    let semantic = Arc::clone(&state.semantic);
    tokio::task::spawn_blocking(move || {
        search_with_semantic_impl(&storage, &cancel_tracker, &semantic, req)
    })
    .await
    .map_err(|_| AppError::internal("Search task panicked"))?
}
