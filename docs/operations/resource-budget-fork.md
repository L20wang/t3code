# Resource budget fork

This branch is an independent development build. Use a separate data directory. Do not point it at a running desktop installation.

## Run locally

From a checkout with the [development prerequisites](00_development.md), run `vp i`. Build the web client with `vp build` in `apps/web` and the server with `vp pack` in `apps/server`. From the repository root run

```powershell
node apps/server/dist/bin.mjs --base-dir "$PWD/.t3/resource-budget" --host 127.0.0.1 --port 39173
```

The default build retires idle database workers, evicts saved usage data from memory after five quiet minutes, and unloads eligible idle native Codex children independently. Halfway through the normal two-minute idle period, a resumable exclusive session can be released if at least two eligible sessions became idle more recently. The usual background work checks still apply. Shared runtimes and driver overrides keep their own schedule.

With OTLP metrics already enabled, inspect `t3_process_layer_count`, `t3_process_layer_resident_bytes` and `t3_process_layer_cpu_percent`. Each process is counted once per measurement. The provider group series covers the same processes from a different perspective. Do not add the two series. One CPU core is 100 percent. The MCP role identifies executables with an MCP name and their descendants. Generic Node or Python hosts without a named MCP ancestor remain provider children. The counts do not include command arguments or thread IDs.

After a quota failure or a non-retryable error, the server checks an idle exclusive workflow session after ten seconds. Early release requires a matching persisted failed run, no retry, no continuing child turns, no pending requests or background work, and no viewer. An interactive thread keeps its ordinary deadline.

## Windows Antigravity profiles

These environment variables are opt-in. Set them for a dedicated provider instance or for the isolated server process before launch. Clear them and start a fresh session to undo. The selector affects the CLI's copied global configuration only. It leaves custom profile files, plugins, and tools supplied by the T3 server alone. It is an optimization, not an access control.

| Variable                 | Effect                                                                                                                                                 |
| ------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `T3_AGY_PROFILE_MCP`     | Comma-separated exact server names to keep. Unset keeps all. Include any bridges your instance needs.                                                  |
| `T3_AGY_COMPUTE_THREADS` | Default thread count for OpenMP, OpenBLAS, MKL, NumExpr and Rayon. Existing values win. Other workloads and overall process concurrency are unchanged. |
| `T3_AGY_MCP_LAUNCHER`    | Absolute path to the optional lazy-mcp executable.                                                                                                     |
| `T3_AGY_MCP_CATALOGS`    | JSON object mapping exact server names to absolute paths of local tool catalogs. Only configured stdio servers are wrapped.                            |

### Deferred stdio startup

Build with `cargo build --release --locked --manifest-path native/lazy-mcp/Cargo.toml`. Test with `cargo test --locked --manifest-path native/lazy-mcp/Cargo.toml` and Node on PATH.

Use only for trusted, tools-only stdio servers with a static, complete single-page catalog. Supply the JSON result of a matching `tools/list` request, with a top-level `tools` array. Refresh it when changing the server or its environment. Use native executable commands with explicit arguments. Do not wrap shell built-ins or interactive commands. For example, configure a provider with a matching server named `example` after saving its catalog locally.

```powershell
$env:T3_AGY_MCP_LAUNCHER = (Resolve-Path native/lazy-mcp/target/release/lazy-mcp.exe).Path
$env:T3_AGY_MCP_CATALOGS = @{example = (Resolve-Path .t3/example-tools.json).Path} | ConvertTo-Json -Compress
```

The launcher answers initialization and listing locally. The first known call starts the backend and performs the original handshake. The backend must accept that protocol version within 30 seconds. Traffic then goes directly to the backend for the rest of this stdio session. The catalog is not a permissions filter. There is no cross-session process sharing. Keep stateful sessions separate and do not enable this for servers requiring resources, prompts, pre-call notifications, or dynamic discovery.

## Rune experiment

Run `cargo run --locked --manifest-path native/timeline-replay/Cargo.toml` on a machine with Rust and the [Rune prerequisites](https://github.com/anomalyco/rune). Add `-- --snap timeline.png --size 960x680 --scale 1` for a headless render. The default fixture has 2,000 rows. Set `TIMELINE_REPLAY_JSONL` to a local UTF-8 file with one `{"role":"user","text":"Hello"}` object per line to use other data. This virtualized read-only viewer shows a short single-line preview. It does not connect to the server or open the desktop database.
