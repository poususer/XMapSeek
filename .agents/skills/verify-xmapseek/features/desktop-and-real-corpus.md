# Desktop and real corpus

Desktop and real-corpus verification proves the Rust engine, SQLite FTS5 indexing, `xms.ipc 1.0.0` contract, read-only parsing of real `.xmind` files in `C:\xmind_doc`, release `.exe` packaging, and repository secret hygiene.

## Sub-features

- `rust-quality` enforces `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings`.
- `rust-gates` runs all unit, integration, and acceptance gates (`G1`, `G3`–`G10`, `acceptance_v1`).
- `real-corpus-g2` parses and flattens all `.xmind` files in `C:\xmind_doc` (`>= 59` files) read-only with before/after SHA-256 verification.
- `desktop-release` builds `src-tauri/target/release/xmapseek.exe` embedding the current `dist/` assets.
- `secret-scan` runs `gitleaks git` to ensure zero leaked credentials in repository history and working tree.

## How to get to it (user POV)

- Run the Rust quality, gate test, real-corpus, release build, and `gitleaks` commands from the workspace root.
- Optionally launch `src-tauri/target/release/xmapseek.exe` in an interactive Windows desktop session to test OS tray icon, `Alt+Space` global shortcut, and real `XMind.exe` foreground `Ctrl+F` locate.

## Driving it with cargo & gitleaks

Preconditions:

- `npm run build` has updated `dist/` before building `xmapseek.exe`.
- `C:\xmind_doc` exists locally (or `XMS_REAL_CORPUS` points to it) for G2.

- **Format & lint.** Run `cargo fmt --manifest-path src-tauri/Cargo.toml -- --check` and `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`. Both exit `0`.
- **Rust integration & acceptance gates.** Run `cargo test --manifest-path src-tauri/Cargo.toml`. All test binaries (`acceptance_v1`, `gate_g1_parser`, `gate_g3_library`..`gate_g10_resilience`, `ipc_contract`, etc.) pass with 0 failures.
- **Read-only real corpus (G2).** Run `cargo test --manifest-path src-tauri/Cargo.toml --test gate_g2_real_corpus -- --ignored --nocapture`. Output reports `G2 real corpus smoke passed: files=<N>, sheets=<S>, topics=<T>, SHA-256 unchanged` with `files >= 59`.
- **Desktop release executable.** Run `cargo build --manifest-path src-tauri/Cargo.toml --release --features tauri/custom-protocol`. Confirm `src-tauri/target/release/xmapseek.exe` exists and is newer than `dist/index.html` and `src-tauri/src/`.
- **Secret scan.** Run `gitleaks git --no-banner --redact`. Exit `0` with `no leaks found`.

## Gotchas

- Always pass `--features tauri/custom-protocol` when building `xmapseek.exe` directly with `cargo build --release`, otherwise the binary expects a dev server instead of embedding `../dist`.
- `gate_g2_real_corpus` must never log or persist file paths, file names, or topic titles from `C:\xmind_doc` into git-tracked files.
- OS-level global shortcut (`Alt+Space`), system tray menu, and real `XMind.exe` window locate cannot be driven in headless browser mode; report them explicitly as manual desktop verification items when running headless CI.
