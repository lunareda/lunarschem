# 29. Desktop HTTP Workers, OS Keychains, and Web `fetch` Bridges

In M6 Phases 1–3 we built the entire BYOA assistant stack without touching a real network socket or OS keychain:
- `L2 ferroschem-engine`: review-before-apply staging queue (`ai.proposal.*`) and deterministic structural diffs (`DocumentDiff`).
- `L3 ferroschem-assistant`: Sans-I/O `AssistantSession` state machine (`begin_user_turn` / `handle_http_response`), `SecretString` redaction, and OpenAI-compatible + Anthropic JSON adapters.
- `L4 ferroschem-ui-egui`: the `show_ai_features`-gated Assistant Panel and inline Proposal Diff review cards, which never call HTTP or keychain APIs directly — they only push `PlatformRequest::Assistant*` intents.

In **M6 Phase 4**, the two thin host apps — [`apps/ferroschem-desktop/src/hosts/assistant_host.rs`](../../apps/ferroschem-desktop/src/hosts/assistant_host.rs) and [`apps/ferroschem-web/src/assistant_web.rs`](../../apps/ferroschem-web/src/assistant_web.rs) — finally connect those intents to real platform I/O while keeping the UI frame loop 100% non-blocking.

---

## 1. Why Never Block the UI Thread on HTTP?

An `egui`/`eframe` app runs `App::update(ctx, frame)` on the main UI thread (60+ times per second during interaction). If `update()` waited synchronously for an LLM server to respond (often 2–20 seconds), the entire window would freeze and the OS would mark FerroSchem unresponsive.

Instead, both desktop and web use the exact same **two-phase wake pattern**:

```text
Frame N:
  FerroSchemUi::send_assistant_prompt()
    └─ pushes PlatformRequest::AssistantHttp { request_id, request }
  Host drains PlatformRequest:
    ├─ Desktop: spawns bounded worker thread running ureq::Agent
    └─ Web:     spawns wasm_bindgen_futures::spawn_local running window.fetch()

(seconds later, off the UI thread / in browser event loop):
  HTTP finishes -> pushes reply { request_id, result } into bounded queue
                -> calls ctx.request_repaint() to wake the UI thread

Frame N+1:
  Host::pump_responses(&mut ui)
    └─ calls ui.handle_assistant_http_response(request_id, result)
       (if the model invoked tools, this immediately enqueues round 2!)
```

Notice how stale or cancelled requests are handled for free: if the user clicks **Stop** or disables **Show AI features** while a request is in flight, `FerroSchemUi` clears `in_flight_request_id`, so when the late reply arrives, `handle_assistant_http_response` safely discards it.

---

## 2. Desktop Native HTTP (`ureq` v3) + RAII Concurrency Caps

In [`apps/ferroschem-desktop/src/hosts/assistant_host.rs`](../../apps/ferroschem-desktop/src/hosts/assistant_host.rs), `UreqTransport` implements `ferroschem_assistant::ChatTransport` with three defensive rules:

1. **Scheme validation:** `validate_http_url` allows only `http://` and `https://` URLs with a non-empty host, rejecting `file://` or malformed URLs before opening any socket.
2. **Preserve HTTP error bodies (`http_status_as_error(false)`):** By default many HTTP clients treat `401 Unauthorized` or `429 Too Many Requests` as transport errors and discard the JSON body. Setting `.http_status_as_error(false)` hands the raw `(status, body)` back to `ferroschem-assistant` so the user sees the provider's actual diagnostic message (without ever leaking the API key).
3. **Bounded response reads (`Read::take`):** A hostile or misconfigured server could stream gigabytes of data. Reading via `.take(max_response_bytes + 1)` guarantees a hard `4 MiB` cap with zero panics and zero OOM risk.

To keep worker threads bounded, `DesktopAssistantHost` pairs an `AtomicUsize` compare-and-swap check (`MAX_IN_FLIGHT_HTTP = 4`) with a tiny **RAII `Drop` guard**:

```rust
struct InFlightGuard(Arc<AtomicUsize>);

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}
```

Because Rust guarantees `Drop::drop` runs whenever `guard` leaves scope — even on early return — the in-flight counter can never leak.

---

## 3. Lazy OS Keychain Storage (`keyring` v3) & Test Isolation

API keys on desktop are stored via `KeyringSecretStore` implementing `ferroschem_assistant::SecretStore` under service `"org.ferroeda.ferroschem.assistant"`:
- **Platform feature gating in `Cargo.toml`:** `apple-native` on macOS Keychain, `windows-native` on Windows Credential Manager, and `linux-native` (`linux-keyutils`, zero C `libdbus` header dependency) on Linux.
- **Zero-cost laziness:** `KeyringSecretStore` is a zero-sized unit struct (`struct KeyringSecretStore;`). Constructing `DesktopApp` performs **zero** OS keychain calls — the keychain is touched only if the user enables **Show AI features** and opens the Assistant Panel.
- **Trait-object dependency injection (`Box<dyn SecretStore>`):** Production uses `DesktopAssistantHost::new_with_keychain(...)`, while automated tests call `DesktopAssistantHost::with_secret_store(Box::new(MemorySecretStore::new()), ...)` so `cargo test` never pollutes the developer's real OS keychain.

---

## 4. Browser `fetch` on `wasm32` & Ephemeral Web Secrets

In [`apps/ferroschem-web/src/assistant_web.rs`](../../apps/ferroschem-web/src/assistant_web.rs):
- **Ephemeral session secrets:** `WebAssistantHost` stores browser API keys strictly in `MemorySecretStore` (RAM only, wiped on tab close or reload — never written to `localStorage`, cookies, or schematic files).
- **Non-blocking `wasm32` `fetch`:** Under `#[cfg(target_arch = "wasm32")]`, `wasm_fetch::spawn_fetch_request` uses `wasm_bindgen_futures::spawn_local` + `web_sys::Window::fetch_with_request` (`POST`, `RequestMode::Cors`, custom `web_sys::Headers`), enforces the same `4 MiB` response ceiling, pushes the result onto `WebAssistantChannel`, and wakes `egui::Context::request_repaint()`.
- **Host-side testability:** By letting `WebAssistantHost::with_dispatcher(...)` inject a deterministic closure in native tests, we verify the entire web assistant pipeline — secret save/load, multi-round tool execution, staged proposal creation, and `window.ferroschem` commands (`set_ai_features`, `set_assistant_panel`, `configure_assistant`, `assistant_send`, `assistant_stop`, `assistant_clear`) — inside `cargo test -p ferroschem-web` alongside `cargo clippy --target wasm32-unknown-unknown`.

---

## 5. End-to-End Verification Against a Real Loopback HTTP Server

In `apps/ferroschem-desktop/src/hosts/assistant_host.rs`, `desktop_assistant_e2e_http_tool_loop_stages_approves_and_undoes_in_one_step` binds a real `127.0.0.1:0` `TcpListener` mock LLM server and exercises the full stack:

1. Verifies zero `PlatformRequest` traffic while `show_ai_features == false`.
2. Enables AI features, saves `sk-e2e-test-key`, verifies persistence across a fresh `FerroSchemUi` session, and submits a prompt.
3. `DesktopAssistantHost` spawns a real `ureq` worker thread against `http://127.0.0.1:<port>/v1/chat/completions`, verifies the `Authorization: Bearer ...` header, executes tool round 1 (`sch_wire_add` coalesced into `edit.batch` with `"source": "ai"`), sends round 2 (`"staged": true`), and completes with zero errors.
4. Confirms the schematic still has `0` wires until the user approves the staged `DocumentDiff` proposal, then approves (`1` wire) and runs a single `edit.undo` (`0` wires).
