---
paths:
  - "crates/els/**"
---

# ELS (Erg Language Server)

## Thread Structure

ELS runs about 17 threads once initialized:

| Thread | Location | Purpose |
|--------|----------|---------|
| `Server::run` | server.rs | Main message loop |
| `load_modules` | completion.rs | External module loading (auto-terminates) |
| `start_auto_diagnostics` | diagnostics.rs | Periodic diagnostics |
| `start_workspace_diagnostics` | diagnostics.rs | Initial workspace check (auto-terminates) |
| `start_client_health_checker_sender` | diagnostics.rs | Health check requests |
| `start_client_health_checker_receiver` | diagnostics.rs | Health check responses |
| watchdog | diagnostics.rs | Kills a server stuck in a message or a request |
| `els_dispatcher` | server.rs, multiplexer.rs | Owns every request channel's receiver; turns requests into jobs |
| `els_worker_{0..MAX_WORKERS}` | thread_pool.rs | Run the request handlers; each owns a `Server` clone |

There used to be one thread per LSP request type (three dozen). The request channels
are still one per type (`SendChannels`), but a single dispatcher drains them and queues
jobs on the pool, whose queue orders jobs by `RequestKind::priority`.

## Key Components

- **`Server<Checker, Parser>`**: Main LSP server struct, cloned once per pool worker
- **`SendChannels` / `ReceiveChannels`**: MPSC channels per request type, plus `wake`, rung after every send so the dispatcher looks
- **`WorkerMessage<P>`**: Either `Request(id, params)` or `Kill` for graceful shutdown
- **`ReceiverMultiplexer`** (multiplexer.rs): the dispatcher's view of all receivers; `recv_jobs` blocks on `wake`
- **`ThreadPool<T>` / `Job<T>`** (thread_pool.rs): `MAX_WORKERS` threads over a priority queue; `close()` lets them finish the queue and exit; a panicking job does not kill its worker
- **`Scheduler`**: Cancellation (`$/cancelRequest`) and the watchdog's view of running requests; `Server::execute_request` is the per-request protocol (register, acquire, cancel checks, answer)
- **`WaitableFlag`** (server.rs): `client_initialized` / `workspace_checked` / `builtin_modules_loaded`, waited on with a `Condvar` instead of polled
- **`Shared<T>`**: Thread-safe wrapper using `Arc<RwLock<T>>`

## Column units

Three units meet in ELS and only the text can tell them apart:

| Unit | Where |
|------|-------|
| `char` | the lexer's `Token::col_begin`/`col_end`, every `Location` and HIR node |
| UTF-16 code unit | every LSP `Position`/`Range` (what the client sends and gets) |
| byte | `FileCache::code` slicing |

They agree on ASCII and differ after a character outside the BMP (`𝒳`, emoji)
for char/UTF-16, or after any non-ASCII character for bytes. The rule: a
`Position`/`Range` in handler code is always LSP. Convert at the two boundaries
only: `Server::loc_to_range` / `loc_to_pos` / `abs_loc_to_range` /
`abs_loc_to_lsp_loc` turn a `Location` into what goes to the client, and
`FileCache::get_token*` / `HIRVisitor::get_min_expr` (and the other public
lookups) take an LSP position and convert it once (`FileCache::to_erg_pos`).
`util::char_range_of` and friends keep char columns and are only for those
lookups. Never build a `Position` from `col_begin()` in a handler; never index
`code` by a `character`. Only `.er` sources are converted: the declarations
of a `.py`/`.pyi` module carry the columns of the declaration text generated
from it, so their positions are passed through as they are. Regression tests:
`test_astral_char_*` in `crates/els/tests/test.rs`.

## Thread Termination

There are no kill channels or join handles. `Server::restart` closes the request
channels (`self.channels.close()` sends `Kill` on each and rings `wake`) and replaces
them; the dispatcher sees the `Kill`s, submits what was queued ahead of them, closes
the pool and exits, and the workers exit once the queue is empty. The two
client-health-checker threads and the auto-diagnostics thread watch a generation counter
(`flags.generation`, bumped by `restart`) and stop when it moves; `restart` starts new ones.
`crates/els/tests/test.rs::test_restart` covers a restart end to end.

`restart` replaces `Server::shared` and the completion cache, and does not clear them: a
thread in the middle of a check (`load_modules` takes seconds) would find the module graph
and the promises gone. It finishes with the old ones.

## Checks and requests at the same time

- A check takes the module out of `shared` (`get_checker`) until it is done, and the
  auto-diagnostics thread checks a file soon after any change. The version before is kept in
  `Server::previous`: look modules up with `Server::get_module` / `get_mod_ctx` /
  `get_visitor`, not with `shared.get_module`, or the request has an empty answer then.
- `x.` is a syntax error, so a check drops the chunk. `get_receiver_and_ctxs` looks for the
  receiver in `previous` too.
- Whoever calls `check_file` holds `check_lock`, taken before the code is read.
- Lock `shared.graph` once per function. A second read lock is a deadlock if another thread
  is waiting to write.

## Testing ELS

```rust
// Create fake client for testing
let mut client = Server::bind_fake_client();
client.request_initialize()?;
client.notify_initialized()?;
client.notify_open("tests/file.er")?;
let hover = client.request_hover(uri, line, col)?;
```

Use `#[exec_new_thread]` attribute for tests requiring large stack size.

Open files with `fixture(FILE_X)`, a copy that belongs to the test: `cargo test` runs all
tests in one process, and `VFS` (the contents of the files) is global.
