mod fixtures;

use std::sync::{Arc, Mutex};

use fixtures::temp_workspace;
use xmapseek_lib::commands::system::{get_settings_impl, update_settings_impl};
use xmapseek_lib::dto::{
    AppNotificationEvent, FilesChangedEvent, IndexingProgressEvent, NotificationLevel, Settings,
};
use xmapseek_lib::error::ErrorCode;
use xmapseek_lib::library::watcher::EventSink;
use xmapseek_lib::storage::Storage;
use xmapseek_lib::{DesktopLifecycle, HotkeyCoordinator, MemoryHotkeyBackend, WindowAction};

#[derive(Default)]
struct NotifSink {
    notifications: Mutex<Vec<AppNotificationEvent>>,
}

impl EventSink for NotifSink {
    fn emit_indexing_progress(&self, _: IndexingProgressEvent) {}
    fn emit_files_changed(&self, _: FilesChangedEvent) {}
    fn emit_app_notification(&self, event: AppNotificationEvent) {
        self.notifications.lock().unwrap().push(event);
    }
}

#[test]
fn startup_hotkey_conflict_emits_notification_and_keeps_tray_usable() {
    let backend = Arc::new(MemoryHotkeyBackend::new());
    backend.set_conflict("Alt+Space", true);
    let coord = HotkeyCoordinator::new(backend);
    let sink = NotifSink::default();

    let err = coord.init_startup("Alt+Space", Some(&sink)).unwrap_err();
    assert_eq!(err.code, ErrorCode::HotkeyConflict);
    assert!(coord.active_shortcut().is_none());

    let notifs = sink.notifications.lock().unwrap();
    assert_eq!(notifs.len(), 1);
    assert_eq!(notifs[0].level, NotificationLevel::Warn);
    assert_eq!(notifs[0].code, "HOTKEY_CONFLICT");

    let mut lc = DesktopLifecycle::new(false, true);
    assert_eq!(lc.on_tray_toggle(), WindowAction::ShowAndFocus);
    assert_eq!(lc.on_escape_pressed(), WindowAction::Hide);
}

#[test]
fn update_settings_preserves_old_on_conflict_and_is_idempotent_under_concurrency() {
    let ws = temp_workspace("xms_hotkey_life");
    let storage = Storage::open(&ws.join("hk.db")).unwrap();

    let backend = Arc::new(MemoryHotkeyBackend::new());
    backend.set_conflict("Ctrl+Shift+K", true);

    let coord = Arc::new(HotkeyCoordinator::new(backend.clone()));
    coord.init_startup("Alt+Space", None).unwrap();
    assert_eq!(coord.active_shortcut().as_deref(), Some("Alt+Space"));

    // Empty or malformed shortcut -> INVALID_ARGUMENT
    let invalid = update_settings_impl(
        &storage,
        &coord,
        Settings {
            shortcut: "   ".into(),
            locate_enabled: false,
        },
    )
    .unwrap_err();
    assert_eq!(invalid.code, ErrorCode::InvalidArgument);
    assert_eq!(invalid.field.as_deref(), Some("shortcut"));

    // Conflicting shortcut -> HOTKEY_CONFLICT and old shortcut remains active + persisted
    let conflict = update_settings_impl(
        &storage,
        &coord,
        Settings {
            shortcut: "Ctrl+Shift+K".into(),
            locate_enabled: true,
        },
    )
    .unwrap_err();
    assert_eq!(conflict.code, ErrorCode::HotkeyConflict);
    assert_eq!(coord.active_shortcut().as_deref(), Some("Alt+Space"));
    assert_eq!(
        get_settings_impl(&storage).unwrap(),
        Settings {
            shortcut: "Alt+Space".into(),
            locate_enabled: false,
        }
    );

    // Concurrent identical updates to a valid shortcut are idempotent
    let next = Settings {
        shortcut: "Ctrl+Alt+Space".into(),
        locate_enabled: true,
    };
    let mut handles = Vec::new();
    for _ in 0..6 {
        let s = storage.clone();
        let c = Arc::clone(&coord);
        let req = next.clone();
        handles.push(std::thread::spawn(move || {
            update_settings_impl(&s, &c, req).unwrap()
        }));
    }
    for h in handles {
        assert_eq!(h.join().unwrap(), next);
    }

    assert_eq!(coord.active_shortcut().as_deref(), Some("Ctrl+Alt+Space"));
    assert_eq!(
        backend.registered_shortcuts(),
        vec!["Ctrl+Alt+Space".to_string()]
    );
    assert_eq!(get_settings_impl(&storage).unwrap(), next);

    let _ = std::fs::remove_dir_all(&ws);
}
