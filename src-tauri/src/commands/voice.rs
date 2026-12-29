//! Dictation commands (release 0.8.0): capture the mic (`audio.rs`) and
//! transcribe the recording through a user-configured provider's
//! OpenAI-compatible endpoint (`stt_api.rs`). There is no embedded transcription
//! engine — "local" transcription is done by pointing the provider at a local
//! server (e.g. LM Studio serving a whisper model), the same way the rest of the
//! app treats providers.

use base64::Engine;
use serde::Deserialize;
use tauri::State;

use crate::audio::{self, CaptureHandle, VoiceInputDevice};
use crate::error::{AppError, AppResult};
use crate::llm::client::LlmClient;
use crate::llm::thinking::strip_thinking_of_reply;
use crate::llm::types::{ChatMessage, ChatRequest, MessageContent};
use crate::state::AppState;

#[tauri::command(root = "crate")]
pub fn list_voice_input_devices() -> AppResult<Vec<VoiceInputDevice>> {
    audio::list_input_devices()
}

/// Minimal read of the fields this feature needs out of the single
/// `app_settings` JSON blob (see `commands::settings`), rather than
/// introducing a separate settings row — mirrors how other backend code that
/// needs a setting value reads through the same key.
///
/// `stt_provider_id` is the id of one of the app's existing `Provider` rows
/// (base URL + API key) — the same providers zones already point at, so any
/// OpenAI-compatible transcription endpoint (OpenAI's hosted one, or a local
/// server like LM Studio) works the same way. `None` means the user hasn't
/// picked a dictation provider yet, and `stop_dictation` returns a typed error
/// prompting them to configure one.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct SttSettings {
    stt_provider_id: Option<String>,
    stt_model: String,
    stt_language: String,
    /// Local dictation on the GPU when the GPU build is installed. `None` = on.
    stt_local_gpu: Option<bool>,
}

/// Reads typed settings out of `app_settings`. A key set to null (the API
/// allows it) counts as unset rather than failing the whole read, which would
/// lose the provider and read as "not set up".
fn settings_from<T: serde::de::DeserializeOwned + Default>(raw: &str) -> T {
    let mut v: serde_json::Value = serde_json::from_str(raw).unwrap_or_default();
    if let Some(m) = v.as_object_mut() {
        m.retain(|_, x| !x.is_null());
    }
    serde_json::from_value(v).unwrap_or_default()
}

async fn read_stt_settings(state: &AppState) -> SttSettings {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT value FROM settings WHERE key = 'app_settings'")
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();
    let Some((raw,)) = row else {
        return SttSettings::default();
    };
    settings_from(&raw)
}

/// Everything a transcription call needs, resolved from settings + the provider
/// row: (base_url, api_key, model, language).
///
/// Every entry point into STT — dictation, a cloned voice's reference clip, an
/// uploaded file — needs exactly this and used to re-derive it inline, which is
/// three copies of the same "no provider configured" / "no model selected"
/// wording drifting apart. `language` is `None` for auto-detect, which is the
/// default: whisper identifies the language itself, and forcing the wrong one is
/// worse than letting it decide.
async fn stt_config(state: &AppState) -> AppResult<(String, Option<String>, String, Option<String>)> {
    let settings = read_stt_settings(state).await;
    let provider_id = settings.stt_provider_id.ok_or_else(|| {
        AppError::Invalid(
            "no transcription provider configured — pick one in Settings → Dictation".to_string(),
        )
    })?;
    if settings.stt_model.is_empty() {
        return Err(AppError::Invalid(
            "no transcription model selected for this provider — pick one in Settings → Dictation"
                .to_string(),
        ));
    }
    let lang = Some(settings.stt_language.clone()).filter(|l| !l.is_empty());
    let (url, key) = stt_endpoint(state, &provider_id, &settings.stt_model, settings.stt_local_gpu.unwrap_or(true)).await?;
    Ok((url, key, settings.stt_model, lang))
}

/// The base URL and key for transcribing with `provider_id` and `model`: the
/// local whisper server (started if need be) or a provider row. Shared with the
/// notebook, which can pick a different transcriber from dictation's.
pub(crate) async fn stt_endpoint(state: &AppState, provider_id: &str, model: &str, gpu: bool) -> AppResult<(String, Option<String>)> {
    // Dictation on this computer (0.18): no provider row, a server this app
    // starts on demand. Everything past here treats it as any other provider.
    if provider_id == crate::local_stt::PROVIDER_ID {
        if cfg!(mobile) {
            return Err(AppError::Invalid(LOCAL_STT_PHONE.into()));
        }
        let url = crate::local_stt::ensure_running(&state.app_data_dir, model, gpu).await?;
        return Ok((url, None));
    }
    let provider: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT base_url, api_key FROM providers WHERE id = ?1")
            .bind(provider_id)
            .fetch_optional(&state.db)
            .await?;
    provider.ok_or_else(|| {
        AppError::NotFound(format!("transcription provider not found: {provider_id}"))
    })
}

#[tauri::command(root = "crate")]
pub async fn start_dictation(
    state: State<'_, AppState>,
    device_name: Option<String>,
) -> AppResult<String> {
    // Said before recording, not after: a clip with nowhere to go is lost words.
    let settings = read_stt_settings(&state).await;
    if settings.stt_provider_id.is_none() || settings.stt_model.is_empty() {
        return Err(AppError::Invalid(
            "set up speech to text first — Settings → Dictation".to_string(),
        ));
    }
    let mut sessions = state.voice_sessions.lock().await;
    if !sessions.is_empty() {
        return Err(AppError::Other(
            "a dictation session is already in progress".to_string(),
        ));
    }
    let handle = tokio::task::spawn_blocking(move || audio::start_capture(device_name))
        .await
        .map_err(|e| AppError::Other(format!("couldn't start recording: {e}")))??;
    let session_id = crate::commands::new_id();
    sessions.insert(session_id.clone(), handle);
    *state.voice_kept.lock().await = None;
    Ok(session_id)
}

/// Current input level for a live dictation session, 0.0–1.0.
///
/// Polled by the composer's meter a dozen times a second while recording, which
/// is why it is a plain read of an atomic rather than an event stream: there is
/// nothing to buffer, a missed sample is the next frame's problem, and a session
/// that has already stopped answers 0 instead of erroring (the poll and the stop
/// race by design).
#[tauri::command(root = "crate")]
pub async fn dictation_level(state: State<'_, AppState>, session_id: String) -> AppResult<f32> {
    let sessions = state.voice_sessions.lock().await;
    Ok(sessions.get(&session_id).map_or(0.0, |h| h.level()))
}

fn take_session(
    sessions: &mut std::collections::HashMap<String, CaptureHandle>,
    session_id: &str,
) -> AppResult<CaptureHandle> {
    sessions
        .remove(session_id)
        .ok_or_else(|| AppError::NotFound(format!("dictation is no longer running ({session_id}). Start it again")))
}

#[tauri::command(root = "crate")]
pub async fn stop_dictation(
    state: State<'_, AppState>,
    session_id: String,
) -> AppResult<String> {
    let handle = {
        let mut sessions = state.voice_sessions.lock().await;
        take_session(&mut sessions, &session_id)?
    };
    let samples = tokio::task::spawn_blocking(move || audio::stop_capture(handle))
        .await
        .map_err(|e| AppError::Other(format!("couldn't stop recording: {e}")))??;
    if samples.is_empty() {
        return Ok(String::new());
    }

    let result = transcribe_samples(&state, &samples).await;
    if result.is_err() {
        *state.voice_kept.lock().await = Some(samples);
    }
    result
}

/// Transcribes again the recording `stop_dictation` couldn't, kept until the
/// next recording starts.
#[tauri::command(root = "crate")]
pub async fn retry_dictation(state: State<'_, AppState>) -> AppResult<String> {
    let samples = state.voice_kept.lock().await.clone().ok_or_else(|| {
        AppError::NotFound("no recording kept to retry".to_string())
    })?;
    let text = transcribe_samples(&state, &samples).await?;
    *state.voice_kept.lock().await = None;
    Ok(text)
}

/// Transcribes captured mic samples through the configured STT provider.
/// Shared by the final transcript and the live partials, so both resolve the
/// provider, model and language identically.
async fn transcribe_samples(state: &AppState, samples: &[f32]) -> AppResult<String> {
    let (base_url, api_key, model, lang) = stt_config(state).await?;
    let wav_bytes = encode_wav(samples)?;
    // Dictation wants the words and nothing else — no metadata request, so a
    // provider that only speaks plain JSON is never sent a parameter it might
    // choke on for the app's most-used voice path.
    let result = crate::stt_api::transcribe_via_provider(
        &state.http,
        &base_url,
        api_key.as_deref(),
        &model,
        wav_bytes,
        "dictation.wav",
        lang.as_deref(),
        false,
    )
    .await?;
    Ok(result.text)
}

/// Shortest snapshot worth sending: below roughly a third of a second there is
/// no word to hear yet, and every provider answers an empty string for it.
const MIN_PARTIAL_SAMPLES: usize = (crate::audio::WHISPER_SAMPLE_RATE as usize) / 3;

/// Transcribes the audio recorded *so far* in a live session and returns it,
/// without stopping the recording (0.11.5).
///
/// This is what makes words appear while the user is still speaking against an
/// ordinary `/audio/transcriptions` endpoint, which has no streaming of its
/// own: the composer polls this on an interval and each answer replaces the
/// last, because every call transcribes the whole utterance from the start
/// (see `CaptureHandle::snapshot`). The caller is expected to treat the result
/// as provisional — `stop_dictation`'s transcript is still the authority.
///
/// A session that has already stopped answers an empty string rather than
/// erroring: the poll and the stop race by design, exactly as `dictation_level`
/// does.
#[tauri::command(root = "crate")]
pub async fn dictation_partial(
    state: State<'_, AppState>,
    session_id: String,
) -> AppResult<String> {
    let samples = {
        let sessions = state.voice_sessions.lock().await;
        match sessions.get(&session_id) {
            Some(handle) => handle.snapshot(),
            None => return Ok(String::new()),
        }
    };
    if samples.len() < MIN_PARTIAL_SAMPLES {
        return Ok(String::new());
    }
    transcribe_samples(&state, &samples).await
}

/// Encodes 16kHz mono `f32` samples as an in-memory WAV file — the format
/// OpenAI-compatible transcription endpoints expect as the uploaded file
/// (they don't accept raw PCM floats directly).
pub(crate) fn encode_wav(samples: &[f32]) -> AppResult<Vec<u8>> {
    let mut buf = std::io::Cursor::new(Vec::new());
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: crate::audio::WHISPER_SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    {
        let mut writer = hound::WavWriter::new(&mut buf, spec)
            .map_err(|e| AppError::Other(format!("couldn't save the recording: {e}")))?;
        for &s in samples {
            let clamped = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
            writer
                .write_sample(clamped)
                .map_err(|e| AppError::Other(format!("couldn't save the recording: {e}")))?;
        }
        writer
            .finalize()
            .map_err(|e| AppError::Other(format!("couldn't save the recording: {e}")))?;
    }
    Ok(buf.into_inner())
}

/// Text-to-speech settings, read out of the same `app_settings` JSON blob as
/// the STT ones. `tts_provider_id` is the id of an existing `Provider` row, so
/// any OpenAI-compatible `/audio/speech` endpoint (OpenAI's, or a local server)
/// works the same way. `None` means the user hasn't configured a TTS provider
/// yet, and `synthesize_speech` returns a typed error prompting them to.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct TtsSettings {
    tts_provider_id: Option<String>,
    tts_model: String,
    tts_voice: String,
    tts_rate: f32,
}

async fn read_tts_settings(state: &AppState) -> TtsSettings {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT value FROM settings WHERE key = 'app_settings'")
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();
    let Some((raw,)) = row else {
        return TtsSettings::default();
    };
    settings_from(&raw)
}

/// Base64 audio plus its MIME type, so the webview can build a playable data
/// URL with the type the endpoint actually returned (MP3, WAV, …).
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SynthesizedAudio {
    audio: String,
    mime: String,
    /// Long text is spoken in parts, in order. `audio` holds them joined when
    /// they are MP3; for another format it is empty and only `parts` plays.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    parts: Vec<SynthesizedAudio>,
}

/// Read aloud's limit, the same as the window's (`MAX_CHUNK` in store/tts.ts).
const SPEECH_CHUNK: usize = 240;

/// Splits text the way the window's Read aloud does: at each sentence end, and
/// at the first space after 240 characters. A stretch with no space is cut at
/// twice that, so no request is unbounded.
fn speech_parts(text: &str) -> Vec<String> {
    const END: [char; 7] = ['.', '!', '?', '。', '！', '？', '\n'];
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut push = |part: &[char]| {
        let t = part.iter().collect::<String>();
        if !t.trim().is_empty() {
            out.push(t.trim().to_string());
        }
    };
    let (mut start, mut p) = (0, 0);
    while p < chars.len() {
        if END.contains(&chars[p]) {
            let mut e = p + 1;
            while e < chars.len() && (END.contains(&chars[e]) || chars[e] == ' ') {
                e += 1;
            }
            push(&chars[start..e]);
            (start, p) = (e, e);
            continue;
        }
        if p - start > SPEECH_CHUNK && chars[p] == ' ' {
            push(&chars[start..p]);
            start = p + 1;
        } else if p - start >= 2 * SPEECH_CHUNK {
            push(&chars[start..p]);
            start = p;
        }
        p += 1;
    }
    push(&chars[start..]);
    out
}

/// Synthesizes `text` to speech through the configured TTS provider and returns
/// the base64-encoded audio and its MIME type. An optional `voice` override lets
/// a per-zone voice win over the global default.
#[tauri::command(root = "crate")]
pub async fn synthesize_speech(
    state: State<'_, AppState>,
    text: String,
    voice: Option<String>,
) -> AppResult<SynthesizedAudio> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(SynthesizedAudio { audio: String::new(), mime: String::new(), parts: Vec::new() });
    }

    let settings = read_tts_settings(&state).await;
    let provider_id = settings.tts_provider_id.ok_or_else(|| {
        AppError::Invalid(
            "no speech provider configured — pick one in Settings → Speech".to_string(),
        )
    })?;
    if settings.tts_model.is_empty() {
        return Err(AppError::Invalid(
            "no speech model selected for this provider — pick one in Settings → Speech".to_string(),
        ));
    }
    let chosen_voice = voice
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| settings.tts_voice.clone());
    if chosen_voice.is_empty() {
        return Err(AppError::Invalid(
            "no voice selected for speech — pick one in Settings → Speech".to_string(),
        ));
    }
    let rate = if settings.tts_rate > 0.0 { settings.tts_rate } else { 1.0 };

    let provider: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT base_url, api_key FROM providers WHERE id = ?1")
            .bind(&provider_id)
            .fetch_optional(&state.db)
            .await?;
    let (base_url, api_key) = provider
        .ok_or_else(|| AppError::NotFound(format!("speech provider not found: {provider_id}")))?;

    // If the chosen voice is a cloned voice, attach its reference clip + text so
    // the endpoint can synthesize toward it (handled entirely in-app).
    let reference = cloned_voice_reference(&state, &chosen_voice).await;
    let reference = reference.as_ref().map(|(audio_b64, ref_text)| crate::tts_api::VoiceReference {
        audio_b64,
        ref_text,
    });

    let b64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    let mut spoken = Vec::new();
    for part in speech_parts(text) {
        let reference = reference.as_ref().map(|r| crate::tts_api::VoiceReference { audio_b64: r.audio_b64, ref_text: r.ref_text });
        spoken.push(
            crate::tts_api::synthesize_via_provider(
                &state.http,
                &base_url,
                api_key.as_deref(),
                &settings.tts_model,
                &chosen_voice,
                &part,
                rate,
                reference,
            )
            .await?,
        );
    }
    if let [(bytes, mime)] = spoken.as_slice() {
        return Ok(SynthesizedAudio { audio: b64(bytes), mime: mime.clone(), parts: Vec::new() });
    }
    // MP3 frames play back to back, so MP3 parts join into one clip; WAV and others don't.
    let mp3 = spoken.iter().all(|(_, m)| m.contains("mpeg") || m.contains("mp3"));
    Ok(SynthesizedAudio {
        audio: if mp3 { b64(&spoken.iter().flat_map(|(b, _)| b.iter().copied()).collect::<Vec<u8>>()) } else { String::new() },
        mime: spoken.first().map(|(_, m)| m.clone()).unwrap_or_default(),
        parts: spoken.iter().map(|(b, m)| SynthesizedAudio { audio: b64(b), mime: m.clone(), parts: Vec::new() }).collect(),
    })
}

/// Resolves the configured TTS provider's (base_url, api_key), or a typed error
/// prompting configuration. Shared by the voice-cloning commands.
async fn tts_provider(state: &AppState) -> AppResult<(String, Option<String>)> {
    let settings = read_tts_settings(state).await;
    let provider_id = settings.tts_provider_id.ok_or_else(|| {
        AppError::Invalid("no speech provider configured — pick one in Settings → Speech".to_string())
    })?;
    let provider: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT base_url, api_key FROM providers WHERE id = ?1")
            .bind(&provider_id)
            .fetch_optional(&state.db)
            .await?;
    provider.ok_or_else(|| AppError::NotFound(format!("speech provider not found: {provider_id}")))
}

/// Lists the voices the configured speech provider offers (via its shim-only
/// `/audio/voices` endpoint). Empty when the provider doesn't expose one.
#[tauri::command(root = "crate")]
pub async fn list_tts_voices(state: State<'_, AppState>) -> AppResult<Vec<String>> {
    let (base_url, api_key) = tts_provider(&state).await?;
    crate::tts_api::list_voices_via_provider(&state.http, &base_url, api_key.as_deref()).await
}

// ── Cloned voices (stored in-app, sent per synthesis request) ────────────────
//
// A cloned voice is entirely app-side: its reference clip lives under the app
// data dir and its transcript is stored alongside. There is no server-side
// registration — the reference travels with each `synthesize_speech` call, so
// any capable endpoint can clone toward it. `ClonedVoice` is what the UI sees;
// the on-disk file name is kept internal.

/// The cloned voices catalog, as exposed to the UI.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClonedVoice {
    pub name: String,
    pub ref_text: String,
    #[serde(default)]
    file: String,
}

fn cloned_voices_dir(state: &AppState) -> std::path::PathBuf {
    state.app_data_dir.join("voices")
}

async fn read_cloned_voices(state: &AppState) -> Vec<ClonedVoice> {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT value FROM settings WHERE key = 'tts_cloned_voices'")
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();
    let voices: Vec<ClonedVoice> = row.and_then(|(raw,)| serde_json::from_str(&raw).ok()).unwrap_or_default();
    // An older voice with no file is kept: joined on, an empty name reads nothing.
    voices.into_iter().filter(|v| v.file.is_empty() || is_bare_file_name(&v.file)).collect()
}

/// The settings row is writable over the API, so a voice's `file` is only
/// trusted as a name inside the voices folder: never a path that leaves it,
/// which speaking would read and send to the provider, and deleting would remove.
fn is_bare_file_name(file: &str) -> bool {
    !file.is_empty()
        && !file.starts_with('.')
        && std::path::Path::new(file).file_name().and_then(|n| n.to_str()) == Some(file)
        && !file.contains(['/', '\\'])
}

/// Held across each read-change-write of the list, so two voices saved at once both stay.
static CLONED_VOICES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn write_cloned_voices(state: &AppState, voices: &[ClonedVoice]) -> AppResult<()> {
    let json = serde_json::to_string(voices).unwrap_or_else(|_| "[]".to_string());
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES ('tts_cloned_voices', ?1)
         ON CONFLICT(key) DO UPDATE SET value = ?1",
    )
    .bind(json)
    .execute(&state.db)
    .await?;
    Ok(())
}

/// Looks up a cloned voice by name and returns (base64 audio, ref_text).
pub async fn cloned_voice_reference(
    state: &AppState,
    name: &str,
) -> Option<(String, String)> {
    let voices = read_cloned_voices(state).await;
    let v = voices.into_iter().find(|v| v.name == name)?;
    let path = cloned_voices_dir(state).join(&v.file);
    let bytes = std::fs::read(&path).ok()?;
    Some((
        base64::engine::general_purpose::STANDARD.encode(&bytes),
        v.ref_text,
    ))
}

/// The cloned voices catalog (names + transcripts) for the settings UI.
#[tauri::command(root = "crate")]
pub async fn list_cloned_voices(state: State<'_, AppState>) -> AppResult<Vec<ClonedVoice>> {
    Ok(read_cloned_voices(&state).await)
}

/// Registers a cloned voice in-app: copies the reference clip into the app data
/// dir and records its name + transcript. The reference is sent with each
/// synthesis request, so no server-side setup is needed.
#[tauri::command(root = "crate")]
pub async fn create_cloned_voice(
    state: State<'_, AppState>,
    name: String,
    audio_path: String,
    ref_text: String,
) -> AppResult<ClonedSaved> {
    if name.trim().is_empty() {
        return Err(AppError::Invalid("voice name is required".to_string()));
    }
    let bytes = std::fs::read(&audio_path)
        .map_err(|e| AppError::Invalid(format!("couldn't read the recording {audio_path}: {e}")))?;
    store_cloned_voice(&state, name, &bytes, &audio_path, ref_text).await
}

/// A cloned voice from audio the caller holds (`POST /api/voice/cloned`, 5 Dec):
/// the same as choosing a file in Settings, with the clip sent as base64.
pub async fn create_cloned_voice_upload(
    state: State<'_, AppState>,
    name: String,
    file_name: String,
    audio_b64: String,
    ref_text: String,
) -> AppResult<ClonedSaved> {
    if name.trim().is_empty() {
        return Err(AppError::Invalid("voice name is required".to_string()));
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(audio_b64.as_bytes())
        .map_err(|e| AppError::Invalid(format!("audio upload was not valid base64: {e}")))?;
    if bytes.is_empty() {
        return Err(AppError::Invalid(format!("{file_name} is empty")));
    }
    store_cloned_voice(&state, name, &bytes, &file_name, ref_text).await
}

/// The stored clip's extension: the file's own when it is a plain one, else wav.
fn clip_ext(file_name: &str) -> String {
    std::path::Path::new(file_name)
        .extension()
        .and_then(|s| s.to_str())
        .filter(|e| !e.is_empty() && e.len() <= 5 && e.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or("wav")
        .to_ascii_lowercase()
}

/// A saved cloned voice; `note` says what the app did or could not do about its
/// reference text (transcribed it, or why it left it for the user).
#[derive(Debug, Clone, serde::Serialize)]
pub struct ClonedSaved {
    pub name: String,
    pub note: Option<String>,
}

fn plain(e: &AppError) -> String {
    let s = e.to_string();
    s.strip_prefix("invalid input: ").unwrap_or(&s).to_string()
}

/// The reference text for a clip the user gave none for: the clip run through
/// the speech-to-text provider. `Err` is the plain reason it was left blank.
async fn transcribe_reference(state: &AppState, bytes: &[u8], file_name: &str) -> Result<String, String> {
    let (base_url, api_key, model, lang) = stt_config(state).await.map_err(|e| plain(&e))?;
    let prepared = crate::transcode::prepare_for_transcription(bytes.to_vec(), file_name).await;
    let t = crate::stt_api::transcribe_via_provider(&state.http, &base_url, api_key.as_deref(), &model, prepared.bytes, &prepared.file_name, lang.as_deref(), false)
        .await
        .map_err(|e| plain(&e))?;
    let text = t.text.trim().to_string();
    if text.is_empty() { Err("the clip had no speech to transcribe".into()) } else { Ok(text) }
}

/// Keep the clip under a fresh name (its extension from `file_name`) and record
/// the voice, replacing one of the same name. With no reference text given, the
/// clip is transcribed with the speech-to-text provider; without one set, the
/// text stays blank and `note` says so.
async fn store_cloned_voice(state: &AppState, name: String, bytes: &[u8], file_name: &str, ref_text: String) -> AppResult<ClonedSaved> {
    let name = name.trim().to_string();
    let mut note = None;
    let mut ref_text = ref_text;
    if ref_text.trim().is_empty() {
        match transcribe_reference(state, bytes, file_name).await {
            Ok(t) => {
                ref_text = t;
                note = Some("The sample's text was transcribed; edit it if it is wrong.".to_string());
            }
            Err(why) => note = Some(format!("The sample's text was not filled in: {why}. Add it yourself.")),
        }
    }
    let ext = clip_ext(file_name);

    let dir = cloned_voices_dir(&state);
    std::fs::create_dir_all(&dir)?;
    let file = format!("{}.{ext}", crate::commands::new_id());
    std::fs::write(dir.join(&file), bytes)
        .map_err(|e| AppError::Other(format!("couldn't save the voice sample: {e}")))?;

    let _one_at_a_time = CLONED_VOICES.lock().await;
    let mut voices = read_cloned_voices(&state).await;
    // Replace an existing same-named voice, and delete its old file once the new one is in the list.
    let old = voices.iter().position(|v| v.name == name).map(|at| voices.remove(at));
    voices.push(ClonedVoice { name: name.clone(), ref_text: ref_text.trim().to_string(), file });
    write_cloned_voices(&state, &voices).await?;
    if let Some(old) = old {
        let _ = std::fs::remove_file(dir.join(&old.file));
    }
    Ok(ClonedSaved { name, note })
}

/// Edits a cloned voice's reference text (what the clip says).
#[tauri::command(root = "crate")]
pub async fn set_cloned_voice_text(state: State<'_, AppState>, name: String, ref_text: String) -> AppResult<()> {
    let _one_at_a_time = CLONED_VOICES.lock().await;
    let mut voices = read_cloned_voices(&state).await;
    let v = voices.iter_mut().find(|v| v.name == name).ok_or_else(|| AppError::NotFound(format!("cloned voice {name}")))?;
    v.ref_text = ref_text.trim().to_string();
    write_cloned_voices(&state, &voices).await
}

/// Deletes a cloned voice and its stored reference clip.
#[tauri::command(root = "crate")]
pub async fn delete_cloned_voice(state: State<'_, AppState>, name: String) -> AppResult<()> {
    let dir = cloned_voices_dir(&state);
    let _one_at_a_time = CLONED_VOICES.lock().await;
    let mut voices = read_cloned_voices(&state).await;
    if let Some(pos) = voices.iter().position(|v| v.name == name) {
        let removed = voices.remove(pos);
        write_cloned_voices(&state, &voices).await?;
        let _ = std::fs::remove_file(dir.join(&removed.file));
        return Ok(());
    }
    Err(AppError::NotFound(format!("cloned voice {name}")))
}

/// Transcribes an existing audio file through the configured STT provider —
/// used to auto-fill a cloned voice's reference transcript from its sample.
#[tauri::command(root = "crate")]
pub async fn transcribe_audio_file(
    state: State<'_, AppState>,
    audio_path: String,
) -> AppResult<String> {
    let (base_url, api_key, model, lang) = stt_config(&state).await?;
    let bytes = std::fs::read(&audio_path)
        .map_err(|e| AppError::Invalid(format!("couldn't read the recording {audio_path}: {e}")))?;
    let file_name = std::path::Path::new(&audio_path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("audio.wav");
    let result = crate::stt_api::transcribe_via_provider(
        &state.http,
        &base_url,
        api_key.as_deref(),
        &model,
        bytes,
        file_name,
        lang.as_deref(),
        false,
    )
    .await?;
    Ok(result.text)
}

/// Transcribes an audio file the user dropped into a composer (0.12.0).
///
/// The bytes arrive base64-encoded rather than as a path because the webview
/// holds a `File` — from a drag-drop, a file picker or a paste — and never
/// necessarily a readable path on disk. That is also why the size ceiling is
/// enforced on the caller's side, where the file's size is known before it is
/// read into memory; by the time the bytes are here they have already been paid
/// for. This decodes, uploads and hands back the transcript.
///
/// `with_metadata` asks the endpoint for `verbose_json`, which is what makes the
/// timestamps / language / per-segment confidence available. It is off by
/// default: the extra fields are useless to most turns and some OpenAI-compatible
/// shims only implement plain JSON.
///
/// Note on speaker labels: OpenAI's transcription endpoint does not diarize, so
/// there is deliberately no speaker field here. Adding one would mean either a
/// second vendor-specific integration or an invented guess presented as data.
#[tauri::command(root = "crate")]
pub async fn transcribe_audio_upload(
    state: State<'_, AppState>,
    file_name: String,
    audio_b64: String,
    with_metadata: bool,
    language: Option<String>,
) -> AppResult<crate::stt_api::Transcription> {
    let (base_url, api_key, model, default_lang) = stt_config(&state).await?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(audio_b64.as_bytes())
        .map_err(|e| AppError::Invalid(format!("audio upload was not valid base64: {e}")))?;
    if bytes.is_empty() {
        return Err(AppError::Invalid(format!("{file_name} is empty")));
    }
    // A per-upload language wins over the global default, so one foreign-language
    // recording doesn't require changing a setting and changing it back.
    let lang = language.filter(|l| !l.trim().is_empty()).or(default_lang);

    // The computer prepares the audio; it does not merely relay it (0.17.5).
    //
    // The desktop's own capture path hands endpoints 16 kHz mono WAV — see
    // `audio.rs`, which resamples at capture for exactly that reason. Uploads
    // did not, so a phone's `audio/webm;codecs=opus` went out untouched and a
    // local whisper or MLX server, which is the case this app exists for,
    // refused it. `transcode` puts both paths on the same format.
    let prepared = crate::transcode::prepare_for_transcription(bytes, &file_name).await;
    let result = crate::stt_api::transcribe_via_provider(
        &state.http,
        &base_url,
        api_key.as_deref(),
        &model,
        prepared.bytes,
        &prepared.file_name,
        lang.as_deref(),
        with_metadata,
    )
    .await;

    // A provider that refuses unconverted audio is the *symptom*; the missing
    // converter is the cause, and it is the half the user can act on. Naming it
    // here rather than in a log is the difference between "dictation doesn't
    // work from my phone" and one install command.
    match (result, prepared.note) {
        (Err(e), Some(note)) => Err(AppError::Other(format!("{e} — {note}"))),
        (result, _) => result,
    }
}

/// Condenses a long assistant response into a short, speech-friendly summary
/// so text-to-speech doesn't read out massive verbose blocks (code, tables,
/// long enumerations). Runs through the chat's effective zone/provider — the
/// same model the chat already uses — so no extra configuration is needed.
#[tauri::command(root = "crate")]
pub async fn summarize_for_speech(
    state: State<'_, AppState>,
    chat_id: String,
    text: String,
) -> AppResult<String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(String::new());
    }

    let (zone, provider) =
        crate::commands::messages::effective_zone_and_provider(&state.db, &chat_id).await?;
    crate::remote::share::refuse_cli(&state.db, &chat_id, &provider.base_url).await?;

    let prompt = format!(
        "Rewrite the following assistant response as a concise spoken summary suitable for text-to-speech. \
Drop code blocks, tables, URLs and markdown formatting; keep it to a few natural sentences that capture the key points. \
Respond with ONLY the spoken summary — no preamble, no markdown.\n\nResponse:\n{text}"
    );

    let req = ChatRequest {
        model: zone.model.clone(),
        messages: vec![ChatMessage {
            role: "user".into(),
            content: Some(MessageContent::Text(prompt)),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            reasoning_content: None,
        }],
        temperature: Some(0.3),
        max_tokens: Some(1024),
        top_p: None,
        tools: None,
        tool_choice: None,
        reasoning_effort: None,
        chat_template_kwargs: None,
        thinking_extra: Default::default(),
        thinking_ask: None,
        stream_options: None,
        stream: false,
    };

    let client = LlmClient::new(&state.http, &provider.base_url, provider.api_key.as_deref())
        .for_chat(&chat_id);
    let resp = client.chat_completion(&req).await?;
    let summary = resp
        .choices
        .first()
        .and_then(|c| match &c.message.content {
            Some(MessageContent::Text(s)) => Some(s.clone()),
            Some(MessageContent::Parts(parts)) => {
                let joined: String = parts
                    .iter()
                    .filter_map(|p| match p {
                        crate::llm::types::ContentPart::Text { text } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                if joined.is_empty() { None } else { Some(joined) }
            }
            None => None,
        })
        .unwrap_or_default();

    let summary = strip_thinking_of_reply(&summary);
    let summary = summary.trim().to_string();
    if summary.is_empty() {
        // Fall back to the original text if the model returned nothing usable.
        Ok(text.to_string())
    } else {
        Ok(summary)
    }
}

#[tauri::command(root = "crate")]
pub async fn cancel_dictation(state: State<'_, AppState>, session_id: String) -> AppResult<()> {
    let handle = {
        let mut sessions = state.voice_sessions.lock().await;
        take_session(&mut sessions, &session_id)?
    };
    tokio::task::spawn_blocking(move || audio::cancel_capture(handle))
        .await
        .map_err(|e| AppError::Other(format!("couldn't cancel the recording: {e}")))?;
    Ok(())
}

/// What local dictation has installed and is running (0.18).
#[tauri::command(root = "crate")]
pub async fn local_stt_status(state: State<'_, AppState>) -> AppResult<crate::local_stt::Status> {
    Ok(crate::local_stt::status(&state.app_data_dir).await)
}

/// The local engine is a whisper.cpp server: a computer's job, not a phone's.
const LOCAL_STT_PHONE: &str = "dictation on this device runs on the computer; on the phone, pick a provider in Settings → Dictation";

/// Download whisper.cpp's server (once) and `model`, verified, reporting
/// progress as `local-stt-progress` events. Returns when both are on disk.
#[tauri::command(root = "crate")]
pub async fn install_local_stt(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    model: String,
    gpu: Option<bool>,
) -> AppResult<()> {
    if cfg!(mobile) {
        return Err(AppError::Invalid(LOCAL_STT_PHONE.into()));
    }
    crate::local_stt::install(&app, &state.http, &state.app_data_dir, &model, gpu.unwrap_or(false)).await
}

#[tauri::command(root = "crate")]
pub fn cancel_local_stt_install() {
    crate::local_stt::cancel_install();
}

#[tauri::command(root = "crate")]
pub fn remove_local_stt_model(state: State<'_, AppState>, model: String) -> AppResult<()> {
    crate::local_stt::remove_model(&state.app_data_dir, &model)
}

#[tauri::command(root = "crate")]
pub fn remove_local_stt_gpu_engine(state: State<'_, AppState>) -> AppResult<()> {
    crate::local_stt::remove_gpu_engine(&state.app_data_dir)
}

#[cfg(test)]
mod voice_file_tests {
    use super::*;

    #[test]
    fn a_null_setting_does_not_lose_the_provider() {
        let t: TtsSettings = settings_from(r#"{"ttsProviderId":"p","ttsModel":null,"ttsVoice":"v","ttsRate":null,"other":1}"#);
        assert_eq!((t.tts_provider_id.as_deref(), t.tts_model.as_str(), t.tts_voice.as_str(), t.tts_rate), (Some("p"), "", "v", 0.0));
        let s: SttSettings = settings_from(r#"{"sttProviderId":"p","sttModel":null,"sttLanguage":null}"#);
        assert_eq!(s.stt_provider_id.as_deref(), Some("p"));
        assert!(settings_from::<TtsSettings>("not json").tts_provider_id.is_none());
    }

    #[test]
    fn long_speech_is_split_like_the_window() {
        assert_eq!(speech_parts("Hi there. How are you?! Fine\n\nok"), ["Hi there.", "How are you?!", "Fine", "ok"]);
        assert_eq!(speech_parts("  one part  "), ["one part"]);
        assert!(speech_parts(" . ").len() == 1 && speech_parts("").is_empty());
        // No sentence end: a break at the first space after 240 characters.
        let words = "word ".repeat(200);
        let parts = speech_parts(&words);
        assert!(parts.len() > 1 && parts.iter().all(|p| p.chars().count() <= SPEECH_CHUNK + 5), "{parts:?}");
        assert_eq!(parts.join(" "), words.trim());
        // No space either: cut at twice the limit, characters kept whole.
        let solid = "é".repeat(1000);
        let parts = speech_parts(&solid);
        assert_eq!(parts.iter().map(|p| p.chars().count()).collect::<Vec<_>>(), [480, 480, 40]);
        assert_eq!(parts.concat(), solid);
    }

    #[test]
    fn an_uploaded_clip_keeps_a_plain_extension_only() {
        assert_eq!(clip_ext("sample.MP3"), "mp3");
        assert_eq!(clip_ext("/Users/me/voice.m4a"), "m4a");
        for odd in ["noext", "", "x.w/a", "x.toolongext", "x.w a", "x."] {
            assert_eq!(clip_ext(odd), "wav", "{odd}");
        }
    }

    #[test]
    fn a_voice_file_is_a_name_in_the_voices_folder() {
        assert!(is_bare_file_name("6f1c2d3e-aaaa-bbbb-cccc-0123456789ab.wav"));
        for bad in ["", "../../.ssh/id_rsa", "/Users/me/.ssh/id_rsa", "a/b.wav", "a\\b.wav", "..", ".hidden"] {
            assert!(!is_bare_file_name(bad), "{bad}");
        }
    }
}
