use std::sync::Arc;

use tauri::State;

use crate::desktop::clipboard::{
    copy_branch_markdown_with_writer, ClipboardWriter, SystemClipboard,
};
use crate::desktop::locate::{
    default_locate_platform, resolve_and_validate_file_path, resolve_and_validate_open_target,
    FileOpener, FileRevealer, LocateConfig, LocateCoordinator, LocatePlatform, SystemFileOpener,
    SystemFileRevealer,
};
use crate::dto::{CopyBranchResult, Id, LocalTree, LocateResult, Outline};
use crate::error::AppError;
use crate::library::watcher::EventSink;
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

pub fn copy_branch_markdown_impl(
    storage: &Storage,
    clipboard: &dyn ClipboardWriter,
    file_id: Id,
    topic_id: &str,
) -> Result<CopyBranchResult, AppError> {
    let result = storage
        .read(|conn| copy_branch_markdown_with_writer(conn, clipboard, file_id, topic_id))?;
    tracing::info!(
        stage = "copy_branch_markdown",
        node_count = result.node_count,
        bytes = result.bytes,
        "copied branch markdown"
    );
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
pub fn open_file_and_locate_impl(
    storage: &Storage,
    coordinator: &LocateCoordinator,
    opener: &dyn FileOpener,
    platform: &dyn LocatePlatform,
    sink: Option<&dyn EventSink>,
    file_id: Id,
    topic_id: &str,
    locate: bool,
    config: &LocateConfig,
) -> Result<LocateResult, AppError> {
    let target = storage.read(|conn| resolve_and_validate_open_target(conn, file_id, topic_id))?;
    let res = coordinator.open_and_locate(opener, platform, sink, &target, locate, config)?;
    tracing::info!(
        stage = "open_file_and_locate",
        opened = res.opened,
        locate = ?res.locate,
        clipboard = ?res.clipboard,
        "completed open_file_and_locate"
    );
    Ok(res)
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

#[tauri::command]
pub async fn copy_branch_markdown(
    state: State<'_, AppState>,
    file_id: Id,
    topic_id: String,
) -> Result<CopyBranchResult, AppError> {
    let storage = state.storage.clone();
    tokio::task::spawn_blocking(move || {
        let clipboard = SystemClipboard;
        copy_branch_markdown_impl(&storage, &clipboard, file_id, &topic_id)
    })
    .await
    .map_err(|_| AppError::internal("Copy branch markdown task panicked"))?
}

#[tauri::command]
pub async fn open_file_and_locate(
    state: State<'_, AppState>,
    file_id: Id,
    topic_id: String,
    locate: bool,
) -> Result<LocateResult, AppError> {
    let storage = state.storage.clone();
    let coordinator = Arc::clone(&state.locate_coordinator);
    let sink = Arc::clone(&state.event_sink);
    tokio::task::spawn_blocking(move || {
        let opener = SystemFileOpener;
        let platform = default_locate_platform();
        let config = LocateConfig::default();
        open_file_and_locate_impl(
            &storage,
            &coordinator,
            &opener,
            platform.as_ref(),
            Some(sink.as_ref()),
            file_id,
            &topic_id,
            locate,
            &config,
        )
    })
    .await
    .map_err(|_| AppError::internal("Open and locate task panicked"))?
}

pub fn reveal_in_file_manager_impl(
    storage: &Storage,
    revealer: &dyn FileRevealer,
    file_id: Id,
) -> Result<(), AppError> {
    let target = storage.read(|conn| resolve_and_validate_file_path(conn, file_id))?;
    revealer.reveal_path(&target.canonical_path)?;
    tracing::info!(
        stage = "reveal_in_file_manager",
        file_id = file_id,
        "revealed file in file manager"
    );
    Ok(())
}

#[tauri::command]
pub async fn reveal_in_file_manager(
    state: State<'_, AppState>,
    file_id: Id,
) -> Result<(), AppError> {
    let storage = state.storage.clone();
    tokio::task::spawn_blocking(move || {
        let revealer = SystemFileRevealer;
        reveal_in_file_manager_impl(&storage, &revealer, file_id)
    })
    .await
    .map_err(|_| AppError::internal("Reveal in file manager task panicked"))?
}
