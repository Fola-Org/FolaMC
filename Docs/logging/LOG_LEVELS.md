# Logging — Tags & Levels

FolaMC uses a structured log format so users can dial verbosity up or down without rebuilding.

## Format

```
[HH:MM:SS] [LEVEL  ] [module] : message
```

Examples:

```
[14:41:22] [INFO   ] [dayz_horizon_m3] : Starting FolaMC launcher v0.1.0
[14:41:22] [INFO   ] [dayz_horizon_m3] : Data folder ready: /home/daisy/.local/share/folamc
[14:41:22] [INFO   ] [microsoft] : Device code received: user_code=GQGYLQTR
[14:41:23] [DETAIL ] [microsoft] : Microsoft token detail: access_token_len=1234 refresh_token_present=true expires_in=3600s
[14:41:23] [BACKEND] [auth] : POST /consumers/oauth2/v2.0/token status=200 OK
```

## Level tags

| Tag | Meaning | Shown by default? |
| :--- | :--- | :--- |
| `[INFO   ]` | Important user-facing steps (startup, auth stages, engine choice, session saved). | Yes |
| `[WARN   ]` | Non-fatal issue (data folder init failed, …). | Yes |
| `[ERROR  ]` | Fatal or recoverable failure. | Yes |
| `[DETAIL ]` | Verbose info (token lengths, UHS, UUIDs). | Only with `FOLAMC_LOG=verbose` or `debug` |
| `[BACKEND]` | Low-level plumbing (HTTP endpoints, status codes). | Only with `FOLAMC_LOG=trace` or `all` |

## Controlling verbosity

Set the `FOLAMC_LOG` environment variable before launching (the launcher's
old name `DAYZ_MC_LOG` still works for one more release and logs a deprecation
line; `FOLAMC_LOG` wins when both are set):

| Value | Effect |
| :--- | :--- |
| *(unset)* | Default — `[INFO]`, `[WARN]`, `[ERROR]` |
| `verbose` / `debug` / `DETAIL` | Also shows `[DETAIL]` lines |
| `trace` / `all` / `BACKEND` | Shows everything, including `[BACKEND]` |
| Any tracing directive | Passed through verbatim (e.g. `dayz_horizon_m3::auth=trace`) |

`RUST_LOG` takes priority over `FOLAMC_LOG` if both are set.

### Example invocations

```bash
# Default — quiet, user-facing only
cargo run -p dayz-horizon-m3

# Verbose — include [DETAIL]
FOLAMC_LOG=verbose cargo run -p dayz-horizon-m3

# Trace — include [BACKEND] HTTP steps
FOLAMC_LOG=trace cargo run -p dayz-horizon-m3

# Fine-grained — only auth module at debug
FOLAMC_LOG="info,dayz_horizon_m3::auth=debug" cargo run -p dayz-horizon-m3
```

## Code conventions

- Use `tracing::info!` for events a user should see in the default log.
- Use `tracing::debug!` for extra detail that's useful when debugging but noisy in normal runs.
- Use `tracing::trace!` for low-level plumbing (HTTP calls, full request bodies — never log secrets here).
- Never log raw access tokens, refresh tokens, or session cookies at any level.
