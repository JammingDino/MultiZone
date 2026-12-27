use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentPart {
    Text {
        text: String,
    },
    #[serde(rename = "image_url")]
    ImageUrl {
        image_url: ImageUrl,
    },
    /// Stored in the DB but hidden from the chat UI. Converted to `Text` when
    /// building API requests so the model still receives the content.
    HiddenText {
        text: String,
    },
    /// Stored in the DB but hidden from the chat UI. Converted to `ImageUrl`
    /// when building API requests so the model still receives the image.
    HiddenImage {
        image_url: ImageUrl,
    },
    /// A recording sent to the model as sound (0.18.1), OpenAI's
    /// `input_audio` shape — what Qwen-Omni, Gemini and vLLM accept.
    InputAudio {
        input_audio: InputAudio,
    },
    /// A video sent to the model as frames and sound (0.18.1) — the
    /// `video_url` part vLLM and DashScope accept, here as a data URL.
    VideoUrl {
        video_url: VideoUrl,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InputAudio {
    /// Bare base64, no `data:` prefix.
    pub data: String,
    /// `wav`, `mp3`, … — the file's own format.
    pub format: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoUrl {
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageUrl {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum MessageContent {
    Text(String),
    Parts(Vec<ContentPart>),
}

impl From<String> for MessageContent {
    fn from(s: String) -> Self { MessageContent::Text(s) }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<MessageContent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<ToolCall>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Echoed back on in-turn tool steps only for makers that require it (DeepSeek).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_content: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    #[serde(rename = "type", default = "default_tool_type")]
    pub call_type: String,
    pub function: FunctionCall,
    /// Never part of a call as it is stored, shown or exported: see [`Replay`].
    #[serde(skip)]
    pub replay: Option<Replay>,
}

/// What a maker gives with a tool call and wants back with it, word for word. It means something only to the model that
/// gave it, so the client sends it to no other. Kept in the table `call_replay`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Replay {
    pub base_url: String,
    pub model: String,
    /// Google: `extra_content`, as it came on the call. OpenAI's Responses API: the encrypted reasoning items that came
    /// before the step's text (`before_text`) and before this call (`before_call`).
    pub data: Value,
}

fn default_tool_type() -> String {
    "function".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FunctionCall {
    pub name: String,
    /// JSON-encoded arguments string (OpenAI returns a string here, not an object)
    pub arguments: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tool {
    #[serde(rename = "type", default = "default_tool_type")]
    pub tool_type: String,
    pub function: ToolFunction,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolFunction {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<Tool>>,
    /// Raw OpenAI `tool_choice` value, e.g. `{"type":"function","function":{"name":"x"}}`
    /// to force one specific call. Left unset on ordinary turns so the model
    /// decides for itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_choice: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    /// Extra arguments passed to the server's chat template, e.g.
    /// `{"enable_thinking": false}` — how vLLM, SGLang, llama.cpp and LM Studio
    /// turn a thinking model's reasoning off. Hosted APIs reject unknown request
    /// fields, so anything that sets this must be able to retry without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat_template_kwargs: Option<Value>,
    /// The other thinking shapes (0.18.1) — `reasoning`, `thinking`,
    /// `enable_thinking` — as top-level fields. Empty for most requests.
    #[serde(flatten)]
    pub thinking_extra: serde_json::Map<String, Value>,
    /// How the thinking fields were chosen, so the client can re-express a
    /// refused guess in the next shape. Never sent.
    #[serde(skip)]
    pub thinking_ask: Option<crate::llm::thinking::Ask>,
    /// OpenAI's `stream_options`, set to `{"include_usage": true}` so the
    /// provider appends a final chunk carrying its own token counts. Those are
    /// exact where ours are estimated, and they are the only way to see prompt
    /// cache hits at all. Not universally supported — a provider that 400s on it
    /// is retried without (see `LlmClient::chat_stream`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream_options: Option<Value>,
    pub stream: bool,
}

/// The provider's own token counts for one request.
///
/// Field names follow OpenAI's `usage` block, which every compatible provider
/// mirrors. The cache figures are the exception: DeepSeek reports them as flat
/// `prompt_cache_{hit,miss}_tokens`, OpenAI nests the same idea under
/// `prompt_tokens_details.cached_tokens`, and most local servers omit both.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Usage {
    #[serde(default)]
    pub prompt_tokens: i64,
    #[serde(default)]
    pub completion_tokens: i64,
    #[serde(default)]
    pub prompt_cache_hit_tokens: Option<i64>,
    #[serde(default)]
    pub prompt_tokens_details: Option<PromptTokensDetails>,
    /// What the request cost in dollars, when the provider says (OpenRouter's `usage.cost`).
    #[serde(default)]
    pub cost: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PromptTokensDetails {
    #[serde(default)]
    pub cached_tokens: Option<i64>,
    /// Prompt tokens written to the cache, which cost more than plain input
    /// (Claude Code's `cache_creation_input_tokens`); `cache_write_1h_tokens`
    /// of them were written for an hour, which costs more again.
    #[serde(default)]
    pub cache_write_tokens: Option<i64>,
    #[serde(default)]
    pub cache_write_1h_tokens: Option<i64>,
}

impl Usage {
    /// Prompt tokens the provider served from cache, in whichever dialect it
    /// reported them. Zero when it reported neither — which reads the same as a
    /// cold prompt, and is the safe way round: a session is never made to look
    /// cheaper than it was.
    pub fn cached_prompt_tokens(&self) -> i64 {
        self.prompt_cache_hit_tokens
            .or_else(|| self.prompt_tokens_details.as_ref().and_then(|d| d.cached_tokens))
            .unwrap_or(0)
            .clamp(0, self.prompt_tokens)
    }

    /// Prompt tokens written to the cache, and of those the ones kept for an hour.
    pub fn cache_write_tokens(&self) -> (i64, i64) {
        let d = self.prompt_tokens_details.as_ref();
        let all = d.and_then(|d| d.cache_write_tokens).unwrap_or(0).clamp(0, self.prompt_tokens);
        (all, d.and_then(|d| d.cache_write_1h_tokens).unwrap_or(0).clamp(0, all))
    }

    /// A usage block that says nothing is not worth recording over our own
    /// estimate — some providers send the field with every counter at zero.
    pub fn is_empty(&self) -> bool {
        self.prompt_tokens <= 0 && self.completion_tokens <= 0
    }
}

/// Read a reply or one frame of it. One that doesn't fit is read again with what some servers shape differently put as the
/// others do; skipped, its words were lost.
pub fn lenient<T: serde::de::DeserializeOwned>(data: &str) -> serde_json::Result<T> {
    serde_json::from_str(data).or_else(|e| {
        let mut v: Value = serde_json::from_str(data)?;
        for choice in v.get_mut("choices").and_then(Value::as_array_mut).into_iter().flatten() {
            let Some(said) = ["delta", "message"].into_iter().find(|k| choice[*k].is_object()).map(|k| &mut choice[k]) else { continue };
            // Mistral: the text and the thinking, each in pieces.
            if let Some(parts) = said["content"].as_array().cloned() {
                let thought = parts.iter().filter(|p| p["type"] == "thinking").map(|p| pieces(&p["thinking"])).collect::<String>();
                if !thought.is_empty() {
                    said["reasoning_content"] = thought.into();
                }
                said["content"] = pieces(&Value::Array(parts)).into();
            }
            for call in said["tool_calls"].as_array_mut().into_iter().flatten() {
                let args = &mut call["function"]["arguments"];
                if args.is_object() {
                    *args = args.to_string().into();
                }
            }
        }
        if let Some(counts) = v.get_mut("usage").and_then(Value::as_object_mut) {
            counts.retain(|_, n| !n.is_null());
        }
        serde_json::from_value(v).map_err(|_| e)
    })
}

/// The text of a string, or of a list's text parts.
fn pieces(v: &Value) -> String {
    match v {
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect(),
        v => v.as_str().unwrap_or_default().to_string(),
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct StreamChunk {
    /// Empty on the final usage-only chunk, which several providers send after
    /// the last content delta. It used to be required, so that chunk failed to
    /// parse and was skipped — taking the token counts with it.
    #[serde(default)]
    pub choices: Vec<StreamChoice>,
    #[serde(default)]
    pub usage: Option<Usage>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StreamChoice {
    /// Left out of the last frame by some servers, which only carries the reason it ended.
    #[serde(default)]
    pub delta: StreamDelta,
    #[serde(default)]
    pub finish_reason: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct StreamDelta {
    /// Sent on the first delta of a choice; captured to mirror the wire format
    /// but not consumed (role is fixed to "assistant" on our side).
    #[allow(dead_code)]
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub tool_calls: Option<Vec<StreamToolCall>>,
    /// Some providers (DeepSeek, vLLM, etc.) stream model reasoning here.
    #[serde(default)]
    pub reasoning_content: Option<String>,
    /// Alternate field name used by some providers / OpenRouter pass-throughs.
    #[serde(default)]
    pub reasoning: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StreamToolCall {
    /// Gemini's endpoint sends none (see `streaming::slot_of`).
    #[serde(default)]
    pub index: Option<usize>,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default, rename = "type")]
    pub call_type: Option<String>,
    #[serde(default)]
    pub function: Option<StreamFunction>,
    /// Google's own part of a call: its thought signature.
    #[serde(default)]
    pub extra_content: Option<Value>,
    /// From `llm::responses`: this call's [`Replay::data`].
    #[serde(skip)]
    pub replay: Option<Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StreamFunction {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub arguments: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChatResponse {
    pub choices: Vec<ChatChoice>,
    #[serde(default)]
    pub usage: Option<Usage>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChatChoice {
    pub message: ChatMessage,
    /// Captured to mirror the wire format; not consumed for non-streaming reads.
    #[allow(dead_code)]
    #[serde(default)]
    pub finish_reason: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModelList {
    pub data: Vec<ModelEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModelEntry {
    pub id: String,
    /// Everything else the server says about the model (oMLX `model_type`, LM Studio `type`, OpenRouter
    /// `architecture`, ...), read by [`crate::ocr::vision_from_listing`].
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[cfg(test)]
mod media_part_tests {
    use super::*;

    /// The shapes providers parse — OpenAI's `input_audio`, vLLM's `video_url`.
    #[test]
    fn audio_and_video_serialise_as_the_providers_expect() {
        let a = ContentPart::InputAudio { input_audio: InputAudio { data: "AAA".into(), format: "wav".into() } };
        assert_eq!(
            serde_json::to_value(&a).unwrap(),
            serde_json::json!({ "type": "input_audio", "input_audio": { "data": "AAA", "format": "wav" } })
        );
        let v = ContentPart::VideoUrl { video_url: VideoUrl { url: "data:video/mp4;base64,AAA".into() } };
        assert_eq!(
            serde_json::to_value(&v).unwrap(),
            serde_json::json!({ "type": "video_url", "video_url": { "url": "data:video/mp4;base64,AAA" } })
        );
    }

    #[test]
    fn listening_models_are_recognised_and_text_models_are_not() {
        use crate::commands::messages::MediaKind::{Audio, Video};
        assert!(crate::ocr::is_media_capable("Qwen3-Omni-30B-A3B-Instruct", Audio));
        assert!(crate::ocr::is_media_capable("qwen2.5-vl-7b", Video));
        assert!(crate::ocr::is_media_capable("gemini-2.5-flash", Video));
        assert!(!crate::ocr::is_media_capable("qwen3-32b", Audio));
        assert!(!crate::ocr::is_media_capable("qwen2.5-vl-7b", Audio));
    }
}
