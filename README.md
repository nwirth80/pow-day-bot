# Pow Day Bot

Serverless Discord ski-snow bot written in **Rust** on **AWS Lambda (`provided.al2023`, ARM64)** using Discord's **HTTP Interactions Endpoint** (no persistent Gateway or WebSocket connection). Built with a focus on clean software engineering and application security hygiene.

## Features

- **`/snow [mountain]`** — 3-day snowfall forecast (in inches) for the 8 **Epic Northeast** resorts: **Okemo**, **Stowe**, **Mount Snow**, **Crotched**, **Sunapee**, **Attitash**, **Wildcat**, and **Hunter**. Omit `mountain` for a single batched summary of all 8 resorts.
- **`/powday [window]`** — Ranks mountains with strictly **`> 1.0 in`** of forecasted snow by their best single pow day (`day + prior day` snowfall) across `tomorrow`, `3d`, `5d` (default), or `7d`. Shows a fallback summary with the highest resort when no mountain exceeds `1.0 in`.

## Architecture

```mermaid
flowchart LR
    U[Discord User] --> D[Discord Platform]
    D -->|"Signed HTTP POST (Ed25519 + Timestamp)"| L["AWS Lambda Function URL (ARM64 Rust)"]
    L --> S["src/security.rs (Verify signature & ±300s window)"]
    S -->|Invalid| R401[HTTP 401 Generic Reject]
    S -->|Valid| H["src/http_handler.rs (Parse JSON & route)"]
    H -->|"Single batched GET (2s timeout)"| O[Open-Meteo /v1/forecast]
    O --> H
    H --> D
```

## Project Structure

- `src/main.rs` — Cold-start initialization: parses `DISCORD_PUBLIC_KEY` once (fail-fast) and creates a shared `reqwest::Client` with a 2-second timeout (headroom inside Discord's ~3s deadline).
- `src/security.rs` — Pure, deterministic Ed25519 strict signature verification (`ed25519-dalek::VerifyingKey::verify_strict`) and ±300s replay-window validation.
- `src/http_handler.rs` — Verifies headers and raw unmodified body bytes **before** deserializing JSON; handles `PING` (`type: 1`) and slash commands (`type: 2`).
- `src/weather.rs` — Open-Meteo client, batched multi-mountain fetching, `cm → in` conversion (`/ 2.54`), null handling, and pow-day ranking/formatting.
- `scripts/register_commands.ps1` — Interactive PowerShell script (zero hardcoded secrets) to register `/snow` and `/powday` via Discord's bulk-overwrite API (`PUT`).
- `.github/workflows/ci.yml` — Least-privilege GitHub Actions CI running `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, and `cargo audit`.

## Local Setup & Deployment

1. **Copy environment template** (`.env` is gitignored):
   ```powershell
   Copy-Item .env.example .env
   ```
   Fill in `DISCORD_PUBLIC_KEY` (and `DISCORD_APPLICATION_ID` for your own reference). Do **not** store your Discord Bot Token or AWS keys in `.env`.

2. **Build & deploy to AWS Lambda (ARM64):**
   ```powershell
   cargo lambda build --release --arm64
   # If using AWS CLI v2 `aws login`, export temporary session credentials first:
   aws configure export-credentials --format powershell | Out-String | Invoke-Expression
   cargo lambda deploy --region us-east-2 --enable-function-url --env-file .env
   ```

3. **Configure Discord Developer Portal:**
   - Paste the deployed Function URL into **General Information → Interactions Endpoint URL** and save (Discord verifies it with a signed `PING`).
   - Under **OAuth2 → URL Generator**, select `applications.commands` (no `bot` scope or channel permissions needed).
   - Under **Bot**, disable **Public Bot** if you want the app restricted to servers you manage.

4. **Register slash commands** (prompts interactively; token is cleared in `finally`):
   ```powershell
   .\scripts\register_commands.ps1          # Guild (instant, test server)
   .\scripts\register_commands.ps1 -Global  # Global (all servers, up to ~1h)
   ```

## Testing

```powershell
cargo test
```

*(On Windows without MSVC Build Tools / `link.exe`, use `cargo check --tests` locally; full `cargo test` runs on Linux in CI.)*

Unit tests cover:
- **Security (7 tests):** valid signature, exact ±300s boundary, tampered body/timestamp, wrong key, expired/future timestamps, invalid timestamp format, invalid hex, invalid key/signature lengths.
- **Weather (7 tests):** `cm → in` conversion, case-insensitive lookup, single/multi-mountain formatting with `null` handling, window parsing, rolling pow-day ranking/tie-breaking/threshold filtering, zero-match fallback.
- **HTTP handler (7 tests):** missing headers, invalid signature (`401`), valid `PING` (`{"type":1}`), signed invalid JSON (`400`), unknown mountain/command/window ephemeral responses.

---

## Threat Model

### Assets
- **Endpoint availability & AWS free-tier budget** (preventing runaway Lambda/CloudWatch/Open-Meteo usage).
- **Response integrity** (only authentic Discord interactions trigger replies or outbound requests).
- **Credentials & config** (`DISCORD_PUBLIC_KEY` in Lambda env; `DISCORD_BOT_TOKEN` kept off AWS/Git entirely; short-lived AWS CLI session creds).

### Trust Boundaries
1. **Internet → Lambda Function URL:** Completely untrusted; anyone who discovers the URL can send HTTP POSTs.
2. **Lambda → Open-Meteo API:** External HTTPS dependency with latency and availability risk inside Discord's ~3s deadline.
3. **Developer machine / CI → AWS & Discord APIs:** Credentialed administrative actions.

### Threats & Mitigations

| Threat | Mitigation in Place | Residual Risk / Follow-Up |
|---|---|---|
| **Spoofed / forged interaction requests** | Strict Ed25519 verification (`verify_strict`) over `timestamp \|\| raw_unmodified_body` in `src/security.rs`, executed **before** JSON parsing in `src/http_handler.rs`. | Public key rotation requires updating `DISCORD_PUBLIC_KEY` env var. |
| **Replay attacks** | `X-Signature-Timestamp` must parse as `u64` and fall within `±300s` (`abs_diff`) of Lambda's system clock. | A captured request could theoretically be replayed inside the 5-minute window (read-only bot, no state mutations). |
| **Information disclosure on errors** | Failed signature checks return a generic HTTP `401` (`"invalid request signature"`); detailed `VerifyError` / `WeatherError` variants are logged internally via `tracing::warn!`. | Ensure Function URL and logs stay out of public repos/screenshots. |
| **Upstream timeout / DoS against Discord's 3s limit** | Shared `reqwest::Client` enforces a **2-second timeout**; `/snow` and `/powday` batch all mountains into **1 HTTP call**. | Returns a clean ephemeral message if Open-Meteo is down. |
| **Secret leakage in Git or Lambda** | `.env` is gitignored; `DISCORD_BOT_TOKEN` is never deployed to Lambda and is prompted interactively (cleared in `finally`) by `scripts/register_commands.ps1`. CI runs with `permissions: contents: read`. | Consider rotating Bot Token if ever accidentally pasted into a shell log. |
| **Vulnerable dependencies** | `rustsec/audit-check` (`cargo audit`) runs in GitHub Actions CI on pushes and PRs. | Monitor and update `Cargo.lock` when advisories appear. |
| **Unauthenticated flooding of public Function URL** | Rejects invalid requests in milliseconds before parsing JSON or calling Open-Meteo; logs only compact error variants. | Invalid floods still count as Lambda invocations — mitigate with the AWS controls below. |

