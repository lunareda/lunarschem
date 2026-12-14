# Chapter 92: Finding AI Tools on This Computer

The Assistant panel has always worked with any chat endpoint the user types in: a URL, a model name
and, for online services, an API key. Many people already run a model on their own computer through
a *local model runner*, a program that loads a model and serves it over HTTP on `127.0.0.1`. This
chapter explains how FerroSchem finds those runners with one press of **Detect**, and the Rust
behind keeping the look-up safe, testable and free of I/O in the shared crates.

## 1. What a model runner looks like from outside

A runner is an HTTP server on a fixed port of the loopback address. Nearly all of them speak the
same chat completions format FerroSchem already uses for `ProviderKind::OpenAiCompatible`, and they
list their models at a path such as `/v1/models`:

```json
{ "object": "list", "data": [ { "id": "small-coder:7b" }, { "id": "big:70b-cloud" } ] }
```

So finding a runner is a question with a cheap answer: send one `GET` to its models path. A list of
models means it is running and ready; a refused connection means nothing listens there. A few
runners use a `{ "models": [ { "name": ... } ] }` shape instead, and `parse_model_list` accepts
both.

Two details matter for the user:

- **Some runners can send a model to their maker's servers.** Those models carry a name suffix
  (written in the tool list as `online_model_suffixes`). The panel marks them "(online)", so the
  user knows their design would leave the computer.
- **Ports are shared.** Two runners use port 8000. A runner whose program is not installed but
  whose port gives an odd answer is someone else's server, and is shown as not found.

## 2. One data file holds every name

Every runner, port and install path lives in `crates/assistant/data/local-tools.toml`, compiled in
with `include_str!`:

```rust
const CATALOG_TOML: &str = include_str!("../../data/local-tools.toml");

pub fn builtin() -> Result<LocalCatalog, AssistantError> {
    LocalCatalog::parse(CATALOG_TOML)
}
```

Keeping the list in data, not code, has three gains. Adding a tool later touches one file. Product
names stay out of the source. And the parser can check the whole list once: `#[serde(deny_unknown_fields)]`
catches a mistyped key, and `parse` refuses a port of 0, a duplicate id, or a path that does not
start with `/` or that contains `//` or `@` (either could turn `http://127.0.0.1:1234` + path into a
request to another host).

## 3. A plan, answers, and a result

The look-up is split so that `ferroschem-assistant` stays free of I/O and builds for `wasm32`:

```text
LocalCatalog ──runner_probes(os)──► Vec<RunnerProbe>      (URLs on 127.0.0.1)
             ──program_lookups(os)► Vec<ProgramLookup>    (names on PATH, fixed paths)
                       host does the GETs and file checks
answers + found paths ──assemble(os, …)──► LocalDetection (what the panel shows)
```

`assemble` is a pure function, so the interesting rules are plain unit tests with made-up tools
(`crates/assistant/tests/local.rs`): a 200 with models is `Ready`, a 200 with an empty list is
`NoModels`, a 401 or 403 is `NeedsKey`, an installed runner that does not answer is `NotRunning`
and shows its `start_hint`. Each status is an enum variant, so the panel's `match` must handle every
case; adding a status later is a compile error until every screen knows what to say.

The operating system is a plain `&str` (`std::env::consts::OS` on the desktop). A runner can list
`platforms = ["macos"]`. The browser cannot tell which system it runs on, so it passes `ANY_OS`,
which matches every runner.

## 4. The desktop host: scoped threads and a short leash

`apps/ferroschem-desktop/src/hosts/local_tools_host.rs` runs on its own background thread, started
by `DesktopAssistantHost::detect_local`, and sends the result back through an `mpsc` channel like
the chat requests (chapter 29). All probes go out at once with `std::thread::scope`:

```rust
thread::scope(|scope| {
    let handles: Vec<_> = probes.iter()
        .map(|probe| (probe.runner_id.clone(), scope.spawn(move || probe_one(&agent, &probe.url))))
        .collect();
    handles.into_iter()
        .map(|(id, h)| (id, h.join().unwrap_or(ProbeAnswer::NoAnswer)))
        .collect()
})
```

A scoped thread may borrow `probes` because the scope promises to join every thread before it
returns; no `Arc` or cloning of the list is needed. The `ureq` agent has a 400 ms connect timeout, a
1.5 s overall limit, no redirects, and the body is read through `take(1 MiB)`. A runner on the same
computer answers in milliseconds, so anything slower is not one.

Finding programs only checks that files exist. Bare names are looked up on `PATH` (with `.exe` and
`.cmd` on Windows); install paths expand `~/` and `{ENV_VAR}`, and `expand_path` returns `None` if
any part is missing, so a half-expanded path such as `/Programs/x` is never checked. FerroSchem
never runs, starts or installs anything it finds.

The host test starts a fake runner on a free loopback port with `TcpListener::bind("127.0.0.1:0")`,
answers one request with a model list, and checks that a second, silent port reads as not found.

## 5. The browser host: only on a press

From a web page, a request to `127.0.0.1` can make the browser ask the user for permission to reach
their local network, and the runner must allow the page's origin (CORS). So the web build looks only
when the user presses Detect. `WebAssistantHost::detect_local` sends one `fetch` per runner with
`RequestRedirect::Error` and, where the browser has it, `AbortSignal.timeout`; it checks for that
function with `js_sys::Reflect::has` first, because calling a missing JavaScript function from Rust
would stop the app. A web page cannot look for program files, so the browser only finds runners.

## 6. Using a runner without leaking a key

Pressing **Use** beside a model calls `FerroSchemUi::use_local_runner`, which applies
`RunnerState::config_for`:

```rust
AssistantConfig {
    provider: ProviderKind::OpenAiCompatible,
    endpoint_url: endpoint.to_owned(),
    model: model.to_owned(),
    api_key_slot: LOCAL_RUNNER_KEY_SLOT.to_owned(),
    ..base.clone()
}
```

The struct update syntax `..base.clone()` keeps the user's other settings (system prompt, token and
tool-round limits). The key slot is the important line: local runners get their own keychain slot,
which FerroSchem never fills, so a key saved for an online service is never sent to whatever
answers on a local port. Edits the model proposes still go through review before apply (chapter
26), exactly as with any other endpoint.

## Key ideas

- Keep product names and ports in a data file and validate it once at parse time.
- Split a look-up into a pure plan, host I/O, and a pure `assemble`; test the rules without a network.
- `std::thread::scope` lets short-lived threads borrow local data safely.
- Treat anything on a local port as untrusted: short timeouts, capped bodies, no redirects, bounded
  and filtered model ids.
- Give local endpoints their own key slot so online keys never travel there.
