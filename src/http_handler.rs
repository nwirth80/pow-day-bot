use ed25519_dalek::VerifyingKey;
use lambda_http::{tracing, Body, Error, Request, Response};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::security;
use crate::weather;

const INTERACTION_PING: u8 = 1;
const INTERACTION_APPLICATION_COMMAND: u8 = 2;
const RESPONSE_CHANNEL_MESSAGE: u8 = 4;
const EPHEMERAL_FLAG: u64 = 64;

pub(crate) struct AppState {
    pub verifying_key: VerifyingKey,
    pub http_client: reqwest::Client,
}

#[derive(Deserialize)]
struct Interaction {
    #[serde(rename = "type")]
    interaction_type: u8,
    data: Option<InteractionData>,
}

#[derive(Deserialize)]
struct InteractionData {
    name: String,
    #[serde(default)]
    options: Vec<CommandOption>,
}

#[derive(Deserialize)]
struct CommandOption {
    name: String,
    value: Value,
}

pub(crate) async fn function_handler(
    event: Request,
    state: &AppState,
) -> Result<Response<Body>, Error> {
    let now = match security::current_unix_secs() {
        Ok(secs) => secs,
        Err(_) => return text_response(500, "internal server error"),
    };

    handle_request(event, state, now).await
}

async fn handle_request(
    event: Request,
    state: &AppState,
    now_unix_secs: u64,
) -> Result<Response<Body>, Error> {
    // 1. Always verify Discord signature headers + raw body BEFORE parsing JSON.
    let signature = match event
        .headers()
        .get("x-signature-ed25519")
        .and_then(|v| v.to_str().ok())
    {
        Some(value) => value,
        None => return text_response(401, "invalid request signature"),
    };

    let timestamp = match event
        .headers()
        .get("x-signature-timestamp")
        .and_then(|v| v.to_str().ok())
    {
        Some(value) => value,
        None => return text_response(401, "invalid request signature"),
    };

    let raw_body = event.body().as_ref();
    if let Err(err) = security::verify_discord_request_with_key(
        &state.verifying_key,
        signature,
        timestamp,
        raw_body,
        now_unix_secs,
    ) {
        // Log the specific reason internally, but return a generic 401 to callers.
        tracing::warn!(?err, "Discord signature verification failed");
        return text_response(401, "invalid request signature");
    }

    // 2. Parse the verified interaction payload.
    let interaction: Interaction = match serde_json::from_slice(raw_body) {
        Ok(parsed) => parsed,
        Err(_) => return text_response(400, "invalid interaction payload"),
    };

    match interaction.interaction_type {
        INTERACTION_PING => json_response(200, &json!({ "type": INTERACTION_PING })),
        INTERACTION_APPLICATION_COMMAND => {
            handle_command(&state.http_client, interaction.data).await
        }
        _ => text_response(400, "unsupported interaction type"),
    }
}

async fn handle_command(
    http_client: &reqwest::Client,
    data: Option<InteractionData>,
) -> Result<Response<Body>, Error> {
    let data = match data {
        Some(d) => d,
        None => return text_response(400, "missing command data"),
    };

    match data.name.as_str() {
        "snow" | "pow" => {
            let mountain_query = data
                .options
                .iter()
                .find(|opt| opt.name == "mountain")
                .and_then(|opt| opt.value.as_str());

            let forecast_result = match mountain_query {
                Some(query) => match weather::find_mountain(query) {
                    Some(mountain) => weather::fetch_mountain_snowfall(http_client, mountain).await,
                    None => {
                        let msg = format!(
                            "Unknown mountain `{query}`. Try one of: {}.",
                            weather::supported_mountain_names()
                        );
                        return discord_message(msg, true);
                    }
                },
                None => weather::fetch_all_snowfall(http_client).await,
            };

            match forecast_result {
                Ok(message) => discord_message(message, false),
                Err(err) => {
                    tracing::warn!(?err, "Failed to fetch Open-Meteo forecast");
                    discord_message(
                        "Couldn't fetch the snow forecast right now. Please try again shortly."
                            .to_string(),
                        true,
                    )
                }
            }
        }
        "powday" => {
            let window_opt = data
                .options
                .iter()
                .find(|opt| opt.name == "window")
                .and_then(|opt| opt.value.as_str());

            let window = match window_opt {
                Some(raw) => match weather::PowWindow::from_option(raw) {
                    Some(w) => w,
                    None => {
                        return discord_message(
                            format!("Unknown window `{raw}`. Try one of: tomorrow, 3d, 5d, 7d."),
                            true,
                        );
                    }
                },
                None => weather::PowWindow::FiveDays,
            };

            match weather::fetch_pow_days(http_client, window).await {
                Ok(message) => discord_message(message, false),
                Err(err) => {
                    tracing::warn!(?err, "Failed to fetch Open-Meteo powday forecast");
                    discord_message(
                        "Couldn't fetch the pow day forecast right now. Please try again shortly."
                            .to_string(),
                        true,
                    )
                }
            }
        }
        _ => discord_message("Unknown command.".to_string(), true),
    }
}

fn discord_message(content: String, ephemeral: bool) -> Result<Response<Body>, Error> {
    let mut data = json!({ "content": content });
    if ephemeral {
        data["flags"] = json!(EPHEMERAL_FLAG);
    }

    let payload = json!({
        "type": RESPONSE_CHANNEL_MESSAGE,
        "data": data,
    });
    json_response(200, &payload)
}

fn json_response(status: u16, payload: &Value) -> Result<Response<Body>, Error> {
    let body = serde_json::to_string(payload).map_err(Box::new)?;
    let resp = Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(Body::from(body))
        .map_err(Box::new)?;
    Ok(resp)
}

fn text_response(status: u16, message: &str) -> Result<Response<Body>, Error> {
    let resp = Response::builder()
        .status(status)
        .header("content-type", "text/plain")
        .body(Body::from(message.to_string()))
        .map_err(Box::new)?;
    Ok(resp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use lambda_http::http::Request as HttpRequest;

    const TEST_TS: &str = "1766950000";
    const TEST_NOW: u64 = 1766950010;

    fn test_signing_key() -> SigningKey {
        SigningKey::from_bytes(&[7u8; 32])
    }

    fn test_state() -> AppState {
        AppState {
            verifying_key: test_signing_key().verifying_key(),
            http_client: reqwest::Client::new(),
        }
    }

    fn build_signed_request(body: &[u8]) -> Request {
        let mut message = TEST_TS.as_bytes().to_vec();
        message.extend_from_slice(body);
        let sig_hex = hex::encode(test_signing_key().sign(&message).to_bytes());

        HttpRequest::builder()
            .method("POST")
            .header("x-signature-ed25519", sig_hex)
            .header("x-signature-timestamp", TEST_TS)
            .body(Body::from(body.to_vec()))
            .unwrap()
    }

    #[tokio::test]
    async fn rejects_missing_signature_headers() {
        let state = test_state();
        let req = HttpRequest::builder()
            .method("POST")
            .body(Body::from(r#"{"type":1}"#))
            .unwrap();

        let resp = handle_request(req, &state, TEST_NOW).await.unwrap();
        assert_eq!(resp.status(), 401);
    }

    #[tokio::test]
    async fn rejects_invalid_signature_with_401() {
        let state = test_state();
        let req = HttpRequest::builder()
            .method("POST")
            .header("x-signature-ed25519", hex::encode([0u8; 64]))
            .header("x-signature-timestamp", TEST_TS)
            .body(Body::from(r#"{"type":1}"#))
            .unwrap();

        let resp = handle_request(req, &state, TEST_NOW).await.unwrap();
        assert_eq!(resp.status(), 401);
    }

    #[tokio::test]
    async fn responds_to_valid_ping_with_type_1() {
        let state = test_state();
        let req = build_signed_request(br#"{"type":1}"#);

        let resp = handle_request(req, &state, TEST_NOW).await.unwrap();
        assert_eq!(resp.status(), 200);

        let json: Value = serde_json::from_slice(resp.body().as_ref()).unwrap();
        assert_eq!(json, json!({ "type": 1 }));
    }

    #[tokio::test]
    async fn rejects_signed_invalid_json_with_400() {
        let state = test_state();
        let req = build_signed_request(b"not-json");

        let resp = handle_request(req, &state, TEST_NOW).await.unwrap();
        assert_eq!(resp.status(), 400);
    }

    #[tokio::test]
    async fn unknown_mountain_returns_ephemeral_help() {
        let state = test_state();
        let body =
            br#"{"type":2,"data":{"name":"snow","options":[{"name":"mountain","value":"mars"}]}}"#;
        let req = build_signed_request(body);

        let resp = handle_request(req, &state, TEST_NOW).await.unwrap();
        assert_eq!(resp.status(), 200);

        let json: Value = serde_json::from_slice(resp.body().as_ref()).unwrap();
        assert_eq!(json["type"], 4);
        assert_eq!(json["data"]["flags"], 64);
        assert!(json["data"]["content"].as_str().unwrap().contains("Okemo"));
    }

    #[tokio::test]
    async fn unknown_command_returns_ephemeral_error() {
        let state = test_state();
        let body = br#"{"type":2,"data":{"name":"dance"}}"#;
        let req = build_signed_request(body);

        let resp = handle_request(req, &state, TEST_NOW).await.unwrap();
        assert_eq!(resp.status(), 200);

        let json: Value = serde_json::from_slice(resp.body().as_ref()).unwrap();
        assert_eq!(json["type"], 4);
        assert_eq!(json["data"]["flags"], 64);
        assert_eq!(json["data"]["content"], "Unknown command.");
    }

    #[tokio::test]
    async fn powday_unknown_window_returns_ephemeral_help() {
        let state = test_state();
        let body =
            br#"{"type":2,"data":{"name":"powday","options":[{"name":"window","value":"90d"}]}}"#;
        let req = build_signed_request(body);

        let resp = handle_request(req, &state, TEST_NOW).await.unwrap();
        assert_eq!(resp.status(), 200);

        let json: Value = serde_json::from_slice(resp.body().as_ref()).unwrap();
        assert_eq!(json["type"], 4);
        assert_eq!(json["data"]["flags"], 64);
        assert!(json["data"]["content"]
            .as_str()
            .unwrap()
            .contains("tomorrow, 3d, 5d, 7d"));
    }
}
