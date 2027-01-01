use std::time::Duration;

use lambda_http::{run, service_fn, tracing, Error};

mod http_handler;
mod security;
mod weather;

use http_handler::{function_handler, AppState};

#[tokio::main]
async fn main() -> Result<(), Error> {
    tracing::init_default_subscriber();

    // Read and parse DISCORD_PUBLIC_KEY once at cold start so we fail fast
    // on misconfiguration and avoid hex-decoding on every request.
    let public_key_hex = std::env::var("DISCORD_PUBLIC_KEY")
        .map_err(|_| "DISCORD_PUBLIC_KEY environment variable is not set")?;
    let verifying_key = security::parse_public_key(&public_key_hex)
        .map_err(|err| format!("DISCORD_PUBLIC_KEY is invalid: {err:?}"))?;

    // Shared HTTP client with a 2-second timeout to leave headroom inside
    // Discord's ~3-second interaction response deadline.
    let http_client = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()?;

    let app_state = AppState {
        verifying_key,
        http_client,
    };

    run(service_fn(|event| function_handler(event, &app_state))).await
}
