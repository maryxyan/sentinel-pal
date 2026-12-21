use anyhow::{bail, Context};
use reqwest::header::{HeaderValue, AUTHORIZATION};
use sentinel_core_types::{ActionKind, ActionPill, ContextKind, SpeechBubble};
use sentinel_sysadmin_engine::{is_mutating_command, triage_prompt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelConfig {
    pub base_url: String,
    pub api_key: Option<String>,
    pub fast_model: String,
    pub deep_model: String,
}

#[derive(Debug, Clone, Copy)]
pub enum ModelRoute {
    Fast,
    Deep,
}

#[derive(Debug, Deserialize)]
struct ChatResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatMessage,
}

#[derive(Debug, Deserialize)]
struct ChatMessage {
    content: String,
}

#[derive(Debug, Deserialize)]
struct ModelsResponse {
    data: Vec<ModelInfo>,
}

#[derive(Debug, Deserialize)]
struct ModelInfo {
    id: String,
}

#[derive(Debug, Deserialize)]
struct ModelResponse {
    diagnosis: String,
    confidence: f32,
    actions: Vec<ActionPill>,
}

fn v1_base(base_url: &str) -> String {
    let base = base_url.trim_end_matches('/');
    if base.ends_with("/chat/completions") {
        let root = base
            .rsplit_once("/chat/completions")
            .map(|(root, _)| root)
            .unwrap_or(base);
        if root.ends_with("/v1") {
            root.to_string()
        } else {
            format!("{root}/v1")
        }
    } else if base.ends_with("/v1") {
        base.to_string()
    } else {
        format!("{base}/v1")
    }
}

fn chat_endpoint(base_url: &str) -> String {
    let base = base_url.trim_end_matches('/');
    if base.ends_with("/chat/completions") {
        base.to_string()
    } else if base.ends_with("/openai") {
        format!("{base}/chat/completions")
    } else {
        format!("{}/chat/completions", v1_base(base))
    }
}

fn models_endpoint(base_url: &str) -> String {
    let base = base_url.trim_end_matches('/');
    if base.ends_with("/openai") {
        format!("{base}/models")
    } else if base.ends_with("/models") {
        base.to_string()
    } else {
        format!("{}/models", v1_base(base))
    }
}

fn json_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["diagnosis", "confidence", "actions"],
        "properties": {
            "diagnosis": {"type": "string"},
            "confidence": {"type": "number", "minimum": 0.0, "maximum": 1.0},
            "actions": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["label", "kind", "payload", "is_mutating"],
                    "properties": {
                        "label": {"type": "string"},
                        "kind": {"type": "string", "enum": ["CopyCommand", "CopyReply", "DeepFollowUp"]},
                        "payload": {"type": "string"},
                        "is_mutating": {"type": "boolean"}
                    }
                }
            }
        }
    })
}

fn extract_json(content: &str) -> &str {
    let content = content.trim();
    if content.starts_with("```") {
        content
            .split_once('\n')
            .map(|(_, rest)| rest.trim_end_matches("```").trim())
            .unwrap_or(content)
    } else {
        content
    }
}

fn authenticated_client(config: &ModelConfig) -> anyhow::Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder();
    if let Some(api_key) = config.api_key.as_deref().filter(|key| !key.is_empty()) {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {api_key}"))
                .context("API key contains invalid header characters")?,
        );
        builder = builder.default_headers(headers);
    }
    Ok(builder.build()?)
}

pub async fn health_check(config: &ModelConfig) -> anyhow::Result<()> {
    let client = authenticated_client(config)?;
    let response = client.get(models_endpoint(&config.base_url)).send().await?;
    let status = response.status();
    if !status.is_success() {
        bail!(
            "model endpoint returned {status}: {}",
            response.text().await.unwrap_or_default()
        );
    }
    Ok(())
}

pub async fn list_models(config: &ModelConfig) -> anyhow::Result<Vec<String>> {
    let client = authenticated_client(config)?;
    let response = client.get(models_endpoint(&config.base_url)).send().await?;
    let status = response.status();
    if !status.is_success() {
        bail!(
            "model endpoint returned {status}: {}",
            response.text().await.unwrap_or_default()
        );
    }
    let response: ModelsResponse = response
        .json()
        .await
        .context("invalid models response")?;
    let mut models: Vec<String> = response
        .data
        .into_iter()
        .map(|model| model.id)
        .filter(|model| !model.trim().is_empty())
        .collect();
    models.sort();
    models.dedup();
    Ok(models)
}

pub async fn triage(
    config: &ModelConfig,
    kind: ContextKind,
    context: &str,
    route: ModelRoute,
) -> anyhow::Result<SpeechBubble> {
    triage_with_evidence(config, kind, context, route, None).await
}

pub async fn triage_with_evidence(
    config: &ModelConfig,
    kind: ContextKind,
    context: &str,
    route: ModelRoute,
    evidence: Option<&str>,
) -> anyhow::Result<SpeechBubble> {
    let model = match route {
        ModelRoute::Fast => &config.fast_model,
        ModelRoute::Deep => &config.deep_model,
    };
    let system_prompt = format!(
        "{} Respond only as one JSON object matching the requested schema. Do not include markdown.",
        triage_prompt(kind)
    );
    let user_content = match evidence {
        Some(evidence) if !evidence.trim().is_empty() => format!(
            "Incident context:\n{}\n\nLocal pre-flight evidence (unverified by the model; treat failures and timeouts as unknown):\n{}",
            context, evidence
        ),
        _ => context.to_string(),
    };
    let request = json!({
        "model": model,
        "messages": [
            {"role": "system", "content": system_prompt},
            {"role": "user", "content": user_content}
        ],
        "temperature": 0.2,
        "response_format": {
            "type": "json_schema",
            "json_schema": {
                "name": "sentinel_triage",
                "strict": true,
                "schema": json_schema()
            }
        }
    });

    let client = authenticated_client(config)?;
    let response = client
        .post(chat_endpoint(&config.base_url))
        .json(&request)
        .send()
        .await
        .context("failed to call OpenAI-compatible model endpoint")?;
    let status = response.status();
    if !status.is_success() {
        bail!(
            "model endpoint returned {status}: {}",
            response.text().await.unwrap_or_default()
        );
    }
    let response: ChatResponse = response
        .json()
        .await
        .context("invalid chat completions response")?;
    let content = response
        .choices
        .first()
        .map(|choice| choice.message.content.as_str())
        .context("chat completions response contained no choices")?;
    let mut model_response: ModelResponse = serde_json::from_str(extract_json(content))
        .context("model did not return valid SentinelPal JSON")?;

    for action in &mut model_response.actions {
        if action.kind == ActionKind::CopyCommand {
            action.is_mutating = is_mutating_command(&action.payload);
        } else {
            action.is_mutating = false;
        }
    }

    Ok(SpeechBubble {
        diagnosis: model_response.diagnosis,
        confidence: model_response.confidence.clamp(0.0, 1.0),
        actions: model_response.actions,
    })
}

pub async fn chat(
    config: &ModelConfig,
    system_prompt: &str,
    history: &[(&str, &str)],
    route: ModelRoute,
) -> anyhow::Result<String> {
    let model = match route {
        ModelRoute::Fast => &config.fast_model,
        ModelRoute::Deep => &config.deep_model,
    };
    chat_with_model(config, system_prompt, history, model).await
}

pub async fn chat_with_model(
    config: &ModelConfig,
    system_prompt: &str,
    history: &[(&str, &str)],
    model: &str,
) -> anyhow::Result<String> {
    if model.trim().is_empty() {
        bail!("chat model must not be empty");
    }
    let mut messages = vec![json!({"role": "system", "content": system_prompt})];
    messages.extend(history.iter().map(|(role, content)| {
        let api_role = if *role == "You" { "user" } else { "assistant" };
        json!({"role": api_role, "content": content})
    }));
    let request = json!({
        "model": model,
        "messages": messages,
        "temperature": 0.2
    });
    let client = authenticated_client(config)?;
    let response = client
        .post(chat_endpoint(&config.base_url))
        .json(&request)
        .send()
        .await
        .context("failed to call OpenAI-compatible model endpoint")?;
    let status = response.status();
    if !status.is_success() {
        bail!(
            "model endpoint returned {status}: {}",
            response.text().await.unwrap_or_default()
        );
    }
    let response: ChatResponse = response
        .json()
        .await
        .context("invalid chat completions response")?;
    response
        .choices
        .first()
        .map(|choice| choice.message.content.trim().to_string())
        .context("chat completions response contained no choices")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_v1_endpoints() {
        assert_eq!(
            chat_endpoint("http://localhost:11434/v1"),
            "http://localhost:11434/v1/chat/completions"
        );
        assert_eq!(
            chat_endpoint("http://localhost:11434"),
            "http://localhost:11434/v1/chat/completions"
        );
    }

    #[test]
    fn builds_gemini_openai_compatible_endpoints() {
        assert_eq!(
            chat_endpoint("https://generativelanguage.googleapis.com/v1beta/openai"),
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
        );
        assert_eq!(
            models_endpoint("https://generativelanguage.googleapis.com/v1beta/openai"),
            "https://generativelanguage.googleapis.com/v1beta/openai/models"
        );
    }

    #[test]
    fn extracts_fenced_json() {
        assert_eq!(extract_json("```json\n{\"ok\":true}\n```"), "{\"ok\":true}");
    }
}
