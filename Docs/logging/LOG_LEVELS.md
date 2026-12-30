# Logging — Tags & Levels

FolaMC uses a structured log format so users can dial verbosity up or down without rebuilding.

## Where the log goes

Every line is written twice: to the terminal the launcher was started
from, and to the log file in the data folder:

```
<data folder>/logs/launcher.log
```

`<data folder>` is `FOLAMC_HOME` when it is set, else the platform's data
folder under `folamc` (`~/.local/share/folamc` on Linux). The file is
appended to on every start, never truncated. It is opened once the data
folder is final, so a start that migrates a legacy `dayz-mc` folder does
not get in the migration's way; the launcher's first lines are kept in
memory until then and still open the file. When the file cannot be made,
the launcher says so once on the terminal and keeps running.

## Format

```
[YYYY-MM-DD HH:MM:SS] [LEVEL  ] [module] : message
```

The time is local time, the same the launcher writes into `launcher.info`
and the Update page's "last check".

Examples:

```
[2026-12-31 14:41:22] [INFO   ] [dayz_horizon_m3] : Starting FolaMC launcher v0.1.0
[2026-12-31 14:41:22] [INFO   ] [dayz_horizon_m3] : Data folder ready: /home/daisy/.local/share/folamc
[2026-12-31 14:41:22] [INFO   ] [microsoft] : Device code received: user_code=GQGYLQTR
[2026-12-31 14:41:23] [DETAIL ] [microsoft] : Microsoft token detail: access_token_len=1234 refresh_token_present=true expires_in=3600s
[2026-12-31 14:41:23] [BACKEND] [auth] : POST /consumers/oauth2/v2.0/token status=200 OK
[2026-12-31 14:42:05] [INFO   ] [launch] : Game launched — Vanilla 1.21.4 (vanilla 1.21.4, vanilla-1-21-4) — pid 48213
[2026-12-31 14:47:51] [INFO   ] [launch] : Game exited — Vanilla 1.21.4 (pid 48213): code 0
```

## Level policy

| Level | Meaning | Examples |
| :--- | :--- | :--- |
| **INFO** | A state change the owner would want to know happened. | launcher started, game launched / exited, Horizon launched, server created / saved / deleted, Java installed, update check result, update or engine download finished, skin uploaded / deleted |
| **DEBUG** (`[DETAIL]`) | Detail that helps a debugging session and would be noise otherwise. | settings saved (which file), the launch command line (session token left out), the preparer's output, a sign-in button pressed |
| **WARN** (`[WARN]`) | A problem the launcher recovered from, or that only costs the owner something minor. | a provider refresh that fell back to cached data, an icon that did not download, an XBL sign-in refused with its reason, files the launch went ahead without |
| **ERROR** (`[ERROR]`) | An operation the owner asked for failed. | game launch failed, server not created, Java install failed, skin upload failed, update download failed |
| **TRACE** (`[BACKEND]`) | Low-level plumbing (HTTP endpoints, status codes). | one request's status code |

Rules of thumb:

- INFO is for *what happened*; it never repeats what a DEBUG line already
  says and never logs per frame.
- A failed operation is an ERROR even when the interface shows a friendly
  message for it; a WARNING is for something the launcher handled itself.
- The same event is logged once, at one level — not as a WARN and again as
  an ERROR.

## Level tags

| Tag | Meaning | Shown by default? |
| :--- | :--- | :--- |
| `[INFO   ]` | State changes (see the policy above). | Yes |
| `[WARN   ]` | Recovered problems. | Yes |
| `[ERROR  ]` | Failed operations. | Yes |
| `[DETAIL ]` | Debugging detail. | Only with `FOLAMC_LOG=verbose` or `debug`, or Settings ▸ Advanced ▸ Verbose launcher logging |
| `[BACKEND]` | Low-level plumbing. | Only with `FOLAMC_LOG=trace` or `all` |

## Controlling verbosity

The filter names the launcher's three crates — the binary
(`dayz_horizon_m3`) and its two libraries (`launcher_core`,
`folamc_screens`) — so a level set for "the launcher" covers every line it
writes, whichever crate the line lives in. Everything else (gpui, wgpu,
winit, …) stays at WARN unless a tag says otherwise.

Set the `FOLAMC_LOG` environment variable before launching (the launcher's
old name `DAYZ_MC_LOG` still works for one more release and logs a deprecation
line; `FOLAMC_LOG` wins when both are set):

| Value | Effect |
| :--- | :--- |
| *(unset)* | Default — `warn,dayz_horizon_m3=info,launcher_core=info,folamc_screens=info`: the launcher's `[INFO]`, `[WARN]`, `[ERROR]` |
| `verbose` / `debug` / `DETAIL` | The three crates at debug — also shows `[DETAIL]` lines |
| `trace` / `all` / `BACKEND` | The three crates at trace — shows everything, including `[BACKEND]` |
| `everything` | `trace` — every crate at trace (gpui, wgpu, winit, …) |
| `gpui` | `warn,gpui=debug,gpui_kit=debug` (for animation debugging) |
| Any tracing directive | Passed through verbatim (e.g. `launcher_core::auth=trace`) |

Settings ▸ Advanced ▸ Verbose launcher logging has the same effect as
`FOLAMC_LOG=verbose`; the environment tags take priority over it.

`RUST_LOG` takes priority over `FOLAMC_LOG` if both are set.

### Example invocations

```bash
# Default — what happened, warnings, failures
cargo run -p dayz-horizon-m3

# Verbose — include [DETAIL]
FOLAMC_LOG=verbose cargo run -p dayz-horizon-m3

# Trace — include [BACKEND] HTTP steps
FOLAMC_LOG=trace cargo run -p dayz-horizon-m3

# Fine-grained — only auth module at trace
FOLAMC_LOG="info,launcher_core::auth=trace" cargo run -p dayz-horizon-m3
```

## Code conventions

- Use `tracing::info!` for a state change the owner would want to know about.
- Use `tracing::debug!` for detail that is useful when debugging and noise otherwise.
- Use `tracing::warn!` when something went wrong and the launcher handled it.
- Use `tracing::error!` when an operation the owner asked for failed.
- Use `tracing::trace!` for low-level plumbing (HTTP calls — never request bodies).
- Never log raw access tokens, refresh tokens, or session cookies at any level.
  The Java command line carries the session token: print it through
  `launcher_core::java::launch::redacted_command_line`, never from the
  plan's arguments directly.
- Nothing per frame: a render or tick loop logs nothing at INFO or above.
