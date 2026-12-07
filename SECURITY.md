# Security policy

## Supported versions

Porter v2 is in development and has a single supported line: the latest commit on `main`. Fixes are not backported.

## Reporting a vulnerability

Please **do not open a public issue** for a security problem.

Report it privately through GitHub: on the repository page open **Security → Report a vulnerability**. Include what an attacker can do, the steps to reproduce, and the Porter commit you tested.

You should get a first answer within 7 days. Once a fix is ready, the report is published as a GitHub security advisory and the reporter is credited unless they prefer otherwise.

## Threat model

Porter runs on a developer's own computer, as that user, and can start and stop processes. The main risk is therefore not a remote attacker on the network but **any web page open in the same browser**: every page can send requests to `127.0.0.1`. The daemon is built to refuse such requests.

What the daemon does (source: `crates/porter/src/daemon/api.rs`, `crates/porter/src/daemon/tick.rs`; the guards are the same as v0.1's, checked by `crates/porter/tests/api.rs`):

| Protection | Behaviour |
|---|---|
| Loopback only | The server listens on `127.0.0.1` and nowhere else |
| `Host` check | Only `127.0.0.1:<port>` and `localhost:<port>` are accepted; anything else gets 403. This blocks DNS-rebinding attacks |
| `Origin` check | A request with an `Origin` header other than the panel's own origin gets 403 |
| `Sec-Fetch-Site` check | API requests marked `cross-site` or `same-site` get 403, which also covers "no-cors" requests that carry no `Origin`. This protects only in browsers that send Fetch Metadata headers (current Chrome, Edge, Firefox and Safari); an older browser omits the header and the request is judged by the other checks alone |
| No CORS | Preflight (`OPTIONS`) requests get 403; methods other than `GET` and `POST` get 405 |
| Custom header on actions | Every `POST` must carry `X-Porter: 1`, which a cross-site form cannot send |
| No request bodies | Any `POST` with a body is rejected with 400; actions take only a service key from the query string |
| Registry edits | The panel's edits (`/api/edit/…`) change only titles, ports, deletions and activities, each operation with its own list of parameters; `cmd`, `cwd` and `env` are refused with 400 before anything is written, so a page cannot plant a command to run. Every edit goes through the same locked, validating writer as the CLI |
| Registry-only targets | Start, stop and log reading work only for `<project>/<service>` keys that exist in the current registry, so a crafted key cannot reach files outside the log folder |
| Stopping other processes | Allowed only for targets the daemon itself listed as stoppable in its latest snapshot, and only for the same process: its start time is checked again right before the signal, so a reused process id is never signalled. Process id 1, system processes, processes whose folder cannot be read, and the daemon with its own process group are never stoppable |
| No framing | `X-Frame-Options: DENY` and `frame-ancestors 'none'` prevent clickjacking; `nosniff` is set on every response |
| Static files | The panel is embedded in the binary; a path is only a key into that set, so no file outside it can be reached. An unknown `/api/*` path is a JSON 404 |

What the daemon does **not** do:

- There is no login. Any program running as the same user on the same computer can call the API. Porter does not try to protect you from software you already run.
- The registry file is trusted: whatever `cmd` it contains is executed when you press start. Treat edits to the registry like edits to a shell script, and keep secrets out of it.
- Service logs are stored as plain files in Porter's folder (`~/.porter/logs`).

## Scope

In scope: the CLI, the daemon and its HTTP API, the web panel, the registry schema and validation.

Out of scope: vulnerabilities in the dev services Porter starts for you, and attacks that require already running code as your user.
