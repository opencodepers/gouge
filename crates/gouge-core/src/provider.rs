//! Optional hosted blockout provider (Stability AI image API).
//!
//! Off by default. The offline prompt grammar and image inflation never use the network. This
//! path needs an API key in the `GOUGE_STABILITY_KEY` environment variable; the key is read from
//! the environment only and is never printed, logged or written into documents. `GOUGE_PROVIDER_URL`
//! overrides the endpoint (used by tests with a local mock server; the default is the Stability
//! AI stable-image core endpoint). Hosted calls were not verified against the live service
//! without a key; see docs/DECISIONS.md and docs/SPEC.md.

use crate::blockout::{decode_blockout_image, image_blockout, BlockoutImage, BlockoutInfo};
use crate::volume::Volume;
use std::io::Read;
use std::time::Duration;

/// Environment variable holding the provider API key.
pub const PROVIDER_KEY_ENV: &str = "GOUGE_STABILITY_KEY";
/// Environment variable overriding the provider endpoint URL.
pub const PROVIDER_URL_ENV: &str = "GOUGE_PROVIDER_URL";
/// Default Stability AI text-to-image endpoint.
pub const STABILITY_URL: &str = "https://api.stability.ai/v2beta/stable-image/generate/core";
/// Maximum response size accepted from the provider (bytes).
pub const MAX_RESPONSE_BYTES: u64 = 32 * 1024 * 1024;

/// Provider names accepted by the CLI, MCP and editor.
pub const PROVIDERS: [&str; 1] = ["stability"];

/// Request a PNG image from the hosted provider. Returns the raw image bytes.
pub fn hosted_image(prompt: &str, seed: u64) -> Result<Vec<u8>, String> {
    if prompt.trim().is_empty() {
        return Err("hosted provider: prompt must not be empty".to_owned());
    }
    let key = std::env::var(PROVIDER_KEY_ENV)
        .ok()
        .map(|k| k.trim().to_owned())
        .filter(|k| !k.is_empty())
        .ok_or_else(|| {
            format!(
                "hosted provider: no API key found. Set {PROVIDER_KEY_ENV} to use the hosted provider; the offline prompt and image blockout paths need no key."
            )
        })?;
    let url = std::env::var(PROVIDER_URL_ENV)
        .ok()
        .map(|u| u.trim().to_owned())
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| STABILITY_URL.to_owned());
    let boundary = "----gougeblockout2f6a9c1d";
    let safe_prompt = prompt.replace(['"', '\r', '\n'], " ").trim().to_owned();
    let seed = (seed % 4_294_967_295) as u32;
    let mut body: Vec<u8> = Vec::new();
    for (name, value) in [
        ("prompt", safe_prompt.as_str()),
        ("output_format", "png"),
        ("aspect_ratio", "1:1"),
        ("seed", &seed.to_string()),
    ] {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
        );
        body.extend_from_slice(value.as_bytes());
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(120))
        .timeout_write(Duration::from_secs(30))
        .build();
    let resp = agent
        .post(&url)
        .set("Authorization", &format!("Bearer {key}"))
        .set("Accept", "image/png")
        .set(
            "Content-Type",
            &format!("multipart/form-data; boundary={boundary}"),
        )
        .send_bytes(&body);
    match resp {
        Ok(r) => {
            let mut bytes = Vec::new();
            r.into_reader()
                .take(MAX_RESPONSE_BYTES + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| format!("hosted provider: cannot read response: {e}"))?;
            if bytes.len() as u64 > MAX_RESPONSE_BYTES {
                return Err("hosted provider: response is larger than the 32 MiB limit".to_owned());
            }
            if bytes.is_empty() {
                return Err("hosted provider: response was empty".to_owned());
            }
            Ok(bytes)
        }
        Err(ureq::Error::Status(code, _)) => Err(format!(
            "hosted provider returned HTTP {code}. Check the API key, quota or prompt."
        )),
        Err(ureq::Error::Transport(t)) => Err(format!(
            "hosted provider: network request failed: {t}. Check the network or set {PROVIDER_URL_ENV}; the offline path needs no network."
        )),
    }
}

/// Hosted prompt-to-image-to-blockout. The returned bytes are decoded as a PNG and inflated
/// with the same image blockout path as local files.
#[allow(clippy::too_many_arguments)]
pub fn provider_blockout(
    prompt: &str,
    seed: u64,
    res: f32,
    smooth: u32,
    depth_scale: f32,
    mirror_x: bool,
) -> Result<(Volume, BlockoutInfo, BlockoutImage), String> {
    let bytes = hosted_image(prompt, seed)?;
    let img = decode_blockout_image(&bytes, "provider.png")
        .map_err(|e| format!("hosted provider returned an unusable image: {e}"))?;
    let (vol, mut info) = image_blockout(&img, res, depth_scale, smooth, mirror_x)?;
    info.method = "provider".to_owned();
    info.preset = "stability".to_owned();
    info.prompt = Some(prompt.trim().to_owned());
    info.seed = seed;
    Ok((vol, info, img))
}
