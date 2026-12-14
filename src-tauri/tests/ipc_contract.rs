use serde::Deserialize;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

use xmapseek_lib::dto::{
    AppInfo, AppNotificationEvent, Capsule, CopyBranchResult, Directory, Exclusion,
    FilesChangedEvent, IndexingProgressEvent, IndexingStatus, LocalTree, LocateResult,
    ModelDownloadProgressEvent, Outline, SearchRequest, SearchResponse,
    SemanticConnectionTestResult, SemanticProgressEvent, SemanticStatus, Settings,
    IPC_COMMAND_NAMES, IPC_EVENT_NAMES, IPC_VERSION,
};
use xmapseek_lib::error::{AppError, ErrorCode};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ErrorCodeEntry {
    code: String,
    retryable: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContractManifest {
    ipc_version: String,
    commands: Vec<String>,
    events: Vec<String>,
    error_codes: Vec<ErrorCodeEntry>,
}

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("ipc")
        .join(name)
}

fn assert_roundtrip<T>(value: &Value)
where
    T: serde::de::DeserializeOwned + serde::Serialize,
{
    let parsed: T = serde_json::from_value(value.clone()).expect("deserialize golden DTO");
    let reserialized = serde_json::to_value(parsed).expect("serialize golden DTO");
    assert_eq!(&reserialized, value, "DTO JSON round-trip mismatch");
}

#[test]
fn contract_manifest_matches_rust_constants() {
    let raw = fs::read_to_string(fixture_path("contract_manifest.json")).unwrap();
    let manifest: ContractManifest = serde_json::from_str(&raw).unwrap();

    assert_eq!(manifest.ipc_version, IPC_VERSION);
    assert_eq!(manifest.commands.len(), 25);
    assert_eq!(
        manifest
            .commands
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        IPC_COMMAND_NAMES
    );
    assert_eq!(manifest.events.len(), 5);
    assert_eq!(
        manifest
            .events
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        IPC_EVENT_NAMES
    );
    assert_eq!(manifest.error_codes.len(), 24);
    assert_eq!(ErrorCode::ALL.len(), 24);

    for (entry, code) in manifest.error_codes.iter().zip(ErrorCode::ALL.iter()) {
        assert_eq!(entry.code, code.as_str());
        assert_eq!(entry.retryable, code.is_retryable());
        let serialized = serde_json::to_value(code).unwrap();
        assert_eq!(serialized, Value::String(entry.code.clone()));
    }
}

#[test]
fn golden_dto_samples_roundtrip_cleanly() {
    let raw = fs::read_to_string(fixture_path("dto_samples.json")).unwrap();
    let root: Value = serde_json::from_str(&raw).unwrap();

    assert_roundtrip::<AppInfo>(&root["appInfo"]);
    assert_roundtrip::<Settings>(&root["settings"]);
    assert_roundtrip::<Directory>(&root["directory"]);
    assert_roundtrip::<Capsule>(&root["capsule"]);
    assert_roundtrip::<Exclusion>(&root["exclusion"]);
    assert_roundtrip::<SearchRequest>(&root["searchRequest"]);
    assert_roundtrip::<SearchResponse>(&root["searchResponse"]);
    assert_roundtrip::<LocalTree>(&root["localTree"]);
    assert_roundtrip::<Outline>(&root["outline"]);
    assert_roundtrip::<IndexingStatus>(&root["indexingStatus"]);
    assert_roundtrip::<CopyBranchResult>(&root["copyBranchResult"]);
    assert_roundtrip::<LocateResult>(&root["locateResult"]);
    assert_roundtrip::<SemanticStatus>(&root["semanticStatus"]);
    assert_roundtrip::<SemanticConnectionTestResult>(&root["semanticConnectionTestResult"]);
    assert_roundtrip::<AppError>(&root["appError"]);

    let events = &root["events"];
    assert_roundtrip::<IndexingProgressEvent>(&events["indexingProgress"]);
    assert_roundtrip::<FilesChangedEvent>(&events["filesChanged"]);
    assert_roundtrip::<SemanticProgressEvent>(&events["semanticProgress"]);
    assert_roundtrip::<ModelDownloadProgressEvent>(&events["modelDownloadProgress"]);
    assert_roundtrip::<AppNotificationEvent>(&events["appNotification"]);
}
