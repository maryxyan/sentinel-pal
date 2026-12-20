use anyhow::{bail, Context, Result};
use hmac::{Hmac, Mac};
use serde::Serialize;
use sha2::Sha256;

pub struct WebhookClient {
    client: reqwest::Client,
    allowed_hosts: Vec<String>,
}

impl WebhookClient {
    pub fn new(allowed_hosts: &[String]) -> Result<Self> {
        Ok(Self {
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()?,
            allowed_hosts: allowed_hosts.to_vec(),
        })
    }

    pub async fn send<T: Serialize>(&self, url: &str, secret: Option<&str>, payload: &T) -> Result<()> {
        let parsed = reqwest::Url::parse(url).context("invalid webhook URL")?;
        if parsed.scheme() != "https" {
            bail!("webhook URL must use HTTPS");
        }
        let host = parsed.host_str().context("webhook URL has no host")?;
        if !self.allowed_hosts.iter().any(|allowed| allowed == host) {
            bail!("webhook host is not allowlisted");
        }
        let body = serde_json::to_vec(payload)?;
        let mut request = self.client.post(parsed).header("content-type", "application/json").body(body.clone());
        if let Some(secret) = secret {
            let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes())?;
            mac.update(&body);
            let signature = mac.finalize().into_bytes();
            request = request.header(
                "X-Sentinel-Signature",
                format!("sha256={}", hex(signature.as_slice())),
            );
        }
        let response = request.send().await?;
        if !response.status().is_success() {
            bail!("webhook returned {}", response.status());
        }
        Ok(())
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
