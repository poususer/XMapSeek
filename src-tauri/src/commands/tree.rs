use tauri::State;

use crate::dto::{Id, LocalTree, Outline};
use crate::error::AppError;
use crate::storage::queries;
use crate::storage::Storage;
use crate::AppState;

pub fn get_local_tree_impl(
    storage: &Storage,
    file_id: Id,
    topic_id: &str,
    sibling_limit: Option<u32>,
) -> Result<LocalTree, AppError> {
    storage.read(|conn| queries::get_local_tree(conn, file_id, topic_id, sibling_limit))
}

pub fn get_outline_impl(storage: &Storage, file_id: Id) -> Result<Outline, AppError> {
    storage.read(|conn| queries::get_outline(conn, file_id))
}

#[tauri::command]
pub fn get_local_tree(
    state: State<'_, AppState>,
    file_id: Id,
    topic_id: String,
    sibling_limit: Option<u32>,
) -> Result<LocalTree, AppError> {
    get_local_tree_impl(&state.storage, file_id, &topic_id, sibling_limit)
}

#[tauri::command]
pub fn get_outline(state: State<'_, AppState>, file_id: Id) -> Result<Outline, AppError> {
    get_outline_impl(&state.storage, file_id)
}
