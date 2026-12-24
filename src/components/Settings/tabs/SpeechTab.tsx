import { useEffect, useState } from "react";
import { onComputer } from "@/lib/remote/transport";
import { Plus, Trash2, Loader2, FileUp, Mic, AudioLines } from "lucide-react";
import { open } from "@tauri-apps/plugin-dialog";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { ModelCombobox } from "@/components/common/ModelCombobox";
import { ToggleRow } from "@/components/common/Toggle";
import type { Provider } from "@/lib/types";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { errorText } from "@/lib/errors";
import { reportError } from "@/lib/reportError";
import { useConfirmDelete } from "@/components/common/ConfirmDelete";
import { SettingSelect, SliderRow } from "../controls";
import { TypedInput } from "@/components/common/Typed";

const COMMON_TTS_VOICES = ["alloy", "echo", "fable", "onyx", "nova", "shimmer"];

export function SpeechTab() {
  return (
    <div className="flex flex-col gap-6">
      <SpeechSynthesisSettings />
      <div className="border-t border-[var(--color-border)]" />
      <VoiceCloningSettings />
      <div className="border-t border-[var(--color-border)]" />
      <ConversationModeSettings />
    </div>
  );
}

function SpeechSynthesisSettings() {
  const appSettings = useApp((s) => s.appSettings);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const providers = useApp((s) => s.providers);
  const [providerModels, setProviderModels] = useState<string[]>([]);
  const [serverVoices, setServerVoices] = useState<string[]>([]);
  const [clonedVoices, setClonedVoices] = useState<string[]>([]);

  useEffect(() => {
    if (!appSettings.ttsProviderId) { setProviderModels([]); return; }
    let cancelled = false;
    api.fetchModels(appSettings.ttsProviderId)
      .then((m) => { if (!cancelled) setProviderModels(m); })
      .catch(() => { if (!cancelled) setProviderModels([]); });
    return () => { cancelled = true; };
  }, [appSettings.ttsProviderId]);

  // Voices advertised by the provider itself (a local shim's /audio/voices),
  // merged with the OpenAI names as datalist suggestions.
  useEffect(() => {
    if (!appSettings.ttsProviderId || !appSettings.ttsModel) { setServerVoices([]); return; }
    let cancelled = false;
    api.listTtsVoices()
      .then((v) => { if (!cancelled) setServerVoices(v); })
      .catch(() => { if (!cancelled) setServerVoices([]); });
    return () => { cancelled = true; };
  }, [appSettings.ttsProviderId, appSettings.ttsModel]);

  useEffect(() => {
    let cancelled = false;
    api.listClonedVoices()
      .then((v) => { if (!cancelled) setClonedVoices(v.map((c) => c.name)); })
      .catch(() => { if (!cancelled) setClonedVoices([]); });
    return () => { cancelled = true; };
  }, [appSettings.ttsVoice]);

  const voiceOptions = Array.from(new Set([...clonedVoices, ...serverVoices, ...COMMON_TTS_VOICES]));

  return (
    <>
      <section>
        <h3 className="mb-1 text-sm font-medium">Speech (read aloud)</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          Any provider with an OpenAI-compatible <span className="font-mono">/audio/speech</span>{" "}
          address, including one on this computer.
        </p>
        {providers.length === 0 ? (
          <p className="text-xs text-amber-600 dark:text-amber-400">
            No providers yet. Add one in Providers.
          </p>
        ) : (
          <div className="flex flex-col gap-2">
            <p className="text-xs text-[var(--color-text-muted)]">Provider</p>
            <SettingSelect
              label="Speech provider"
              value={appSettings.ttsProviderId ?? ""}
              onChange={(v) => setAppSettings({ ttsProviderId: v || null, ttsModel: "" })}
            >
              <option value="">— choose a provider —</option>
              {providers.map((p) => (
                <option key={p.id} value={p.id}>{p.name}</option>
              ))}
            </SettingSelect>
            <p className="mt-1 text-xs text-[var(--color-text-muted)]">Model</p>
            <ModelCombobox
              label="Speech model"
              value={appSettings.ttsModel}
              onChange={(v) => setAppSettings({ ttsModel: v })}
              options={providerModels}
              placeholder="e.g. tts-1"
              className="input"
            />
            <p className="mt-1 text-xs text-[var(--color-text-muted)]">Voice</p>
            <TypedInput
              type="text"
              list="tts-voice-options"
              aria-label="Voice"
              value={appSettings.ttsVoice}
              onSave={(v) => setAppSettings({ ttsVoice: v.trim() })}
              placeholder="e.g. alloy"
              spellCheck={false}
              className="w-full rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1.5 text-sm outline-none focus:border-[var(--color-accent)]"
            />
            <datalist id="tts-voice-options">
              {voiceOptions.map((v) => <option key={v} value={v} />)}
            </datalist>
            {serverVoices.length > 0 && (
              <p className="text-2xs text-[var(--color-text-muted)]">
                Voices from this provider: {serverVoices.map((v) => (
                  <button
                    key={v}
                    aria-pressed={appSettings.ttsVoice === v} onClick={() => setAppSettings({ ttsVoice: v })}
                    className={`mr-1 rounded px-1.5 py-0.5 ${appSettings.ttsVoice === v ? "bg-[var(--color-accent)]/15 text-[var(--color-accent)]" : "hover:bg-[var(--color-panel-hover)]"}`}
                  >
                    {v}
                  </button>
                ))}
              </p>
            )}
            <p className="text-2xs text-[var(--color-text-muted)]">A zone can set its own voice.</p>
          </div>
        )}
      </section>

      <section>
        <h3 className="mb-1 text-sm font-medium">Speed</h3>
        <SliderRow
          label="Playback speed"
          value={Math.round(appSettings.ttsRate * 100)}
          min={50}
          max={200}
          step={5}
          display={`${appSettings.ttsRate.toFixed(2)}×`}
          onChange={(v) => setAppSettings({ ttsRate: v / 100 })}
        />
      </section>

      <section data-search="summarize long responses|summarize before speaking|summarize above">
        <h3 className="mb-1 text-sm font-medium">Sum up long answers</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">Speaks a short summary instead of the whole answer.</p>
        <ToggleRow
          label="Speak a summary of long answers"
          checked={appSettings.ttsAutoSummarize}
          onChange={(v) => setAppSettings({ ttsAutoSummarize: v })}
        />
        {appSettings.ttsAutoSummarize && (
          <div className="mt-2">
            <SliderRow
              label="Longer than"
              value={appSettings.ttsSummarizeThreshold}
              min={300}
              max={4000}
              step={100}
              display={`${appSettings.ttsSummarizeThreshold} characters`}
              onChange={(v) => setAppSettings({ ttsSummarizeThreshold: v })}
            />
          </div>
        )}
      </section>

      <section data-search="auto-speak">
        <h3 className="mb-1 text-sm font-medium">Read answers aloud</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">As they arrive. With no provider set, your device's own voice reads finished answers.</p>
        <ToggleRow
          label="Speak answers automatically"
          checked={appSettings.ttsAutoSpeak}
          onChange={(v) => setAppSettings({ ttsAutoSpeak: v })}
        />
      </section>

      <section data-search="prefetch|sequential|1 (sequential)">
        <h3 className="mb-1 text-sm font-medium">Prepare ahead</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">Sentences made ready in advance. More means fewer gaps.</p>
        <SliderRow
          label="Sentences ahead"
          value={appSettings.ttsPrefetch}
          min={1}
          max={8}
          step={1}
          display={appSettings.ttsPrefetch === 1 ? "1 (one at a time)" : `${appSettings.ttsPrefetch}`}
          onChange={(v) => setAppSettings({ ttsPrefetch: v })}
        />
      </section>
    </>
  );
}

// ─── Voice cloning (0.8.3) ────────────────────────────────────────────────────

function VoiceCloningSettings() {
  const appSettings = useApp((s) => s.appSettings);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const supported = appSettings.ttsSupportsCloning;

  const [name, setName] = useState("");
  const [audioPath, setAudioPath] = useState<string | null>(null);
  const [refText, setRefText] = useState("");
  const [busy, setBusy] = useState<null | "transcribing" | "creating">(null);
  const [msg, setMsg] = useState<{ kind: "ok" | "err"; text: string } | null>(null);
  const [voices, setVoices] = useState<import("@/lib/tauri").ClonedVoice[]>([]);
  const [ask, dialog] = useConfirmDelete();

  const canConfigureProvider = !!appSettings.ttsProviderId && !!appSettings.ttsModel;

  const refreshVoices = () => {
    api.listClonedVoices().then(setVoices).catch(() => setVoices([]));
  };
  useEffect(() => { refreshVoices(); }, []);

  async function pickAudio() {
    const picked = await open({
      multiple: false,
      filters: [{ name: "Audio", extensions: ["wav", "mp3", "m4a", "ogg", "flac", "webm"] }],
    });
    if (typeof picked === "string") { setAudioPath(picked); setMsg(null); }
  }

  async function autoTranscribe() {
    if (!audioPath) return;
    setBusy("transcribing"); setMsg(null);
    try {
      const text = await api.transcribeAudioFile(audioPath);
      setRefText(text);
    } catch (e) {
      setMsg({ kind: "err", text: `Transcription failed. ${errorText(e)}` });
    } finally {
      setBusy(null);
    }
  }

  async function createVoice() {
    if (!name.trim() || !audioPath) return;
    setBusy("creating"); setMsg(null);
    try {
      const saved = await api.createClonedVoice(name.trim(), audioPath, refText.trim());
      setMsg({ kind: "ok", text: `Created voice "${saved.name}". ${saved.note ? saved.note + " " : ""}Pick it as your voice above, or in a zone.` });
      setName(""); setAudioPath(null); setRefText("");
      refreshVoices();
    } catch (e) {
      setMsg({ kind: "err", text: errorText(e) });
    } finally {
      setBusy(null);
    }
  }

  const fileName = audioPath ? audioPath.split(/[\\/]/).pop() : null;

  return (
    <section data-search="reference sample|auto-transcribe">
      {dialog}
      <div className="mb-1 flex items-center gap-2">
        <AudioLines size={14} className="text-[var(--color-accent)]" />
        <h3 className="text-sm font-medium">Voice cloning</h3>
      </div>
      <p className="mb-3 text-xs text-[var(--color-text-muted)]">For local models that clone a voice from a sample, like F5-TTS.</p>
      <ToggleRow
        label="This model can clone a voice"
        checked={supported}
        onChange={(v) => setAppSettings({ ttsSupportsCloning: v })}
      />

      {!supported ? null : !canConfigureProvider ? (
        <p className="mt-3 text-xs text-amber-600 dark:text-amber-400">
          Choose a speech provider and model above first.
        </p>
      ) : (
        <div className="mt-4 flex flex-col gap-3 rounded-lg border border-[var(--color-border)] p-3">
          <div>
            <p className="mb-1 text-xs text-[var(--color-text-muted)]">Voice name</p>
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="e.g. my-voice"
              spellCheck={false}
              className="input"
            />
          </div>

          <div>
            <p className="mb-1 text-xs text-[var(--color-text-muted)]">Sample of the voice</p>
            <div className="flex items-center gap-2">
              {onComputer() && (
<button
                onClick={pickAudio}
                className="flex items-center gap-1.5 rounded border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-10.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
              >
                <FileUp size={12} /> Choose audio…
              </button>
)}
              {fileName && <span className="truncate text-xs text-[var(--color-text-muted)]">{fileName}</span>}
            </div>
            <p className="mt-1 text-2xs text-[var(--color-text-muted)]">
              3–10 seconds of clean, single-speaker speech works best.
            </p>
          </div>

          <div>
            <div className="mb-1 flex items-center justify-between">
              <p className="text-xs text-[var(--color-text-muted)]">Sample transcript (optional; filled in from the clip if empty)</p>
              <button
                onClick={autoTranscribe}
                disabled={!audioPath || busy !== null}
                className="flex items-center gap-1 rounded px-1.5 py-0.5 text-xs text-[var(--color-accent)] hover:bg-[var(--color-panel-hover)] disabled:opacity-40"
                title="Transcribe with your dictation provider"
              >
                {busy === "transcribing" ? <Loader2 size={11} className="animate-spin" /> : <Mic size={11} />}
                Write it out for me
              </button>
            </div>
            <textarea
              value={refText}
              onChange={(e) => setRefText(e.target.value)}
              rows={2}
              placeholder="Words spoken in the sample. Empty: the server transcribes."
              className="input font-normal"
            />
          </div>

          <div className="flex items-center gap-2">
            <button
              onClick={createVoice}
              disabled={!name.trim() || !audioPath || busy !== null}
              className={`flex items-center gap-1.5 rounded px-3 py-1.5 text-xs ${PRIMARY_ACTION}`}
            >
              {busy === "creating" ? <Loader2 size={12} className="animate-spin" /> : <Plus size={12} />}
              Create voice
            </button>
            {msg && (
              <span className={`text-xs ${msg.kind === "ok" ? "text-emerald-500" : "text-red-500"}`}>
                {msg.text}
              </span>
            )}
          </div>

          {voices.length > 0 && (
            <div className="border-t border-[var(--color-border)] pt-2">
              <p className="mb-1 text-2xs text-[var(--color-text-muted)]">Your cloned voices</p>
              <div className="flex flex-col gap-1">
                {voices.map((v) => (
                  <div key={v.name} className="flex items-center gap-2">
                    <button
                      onClick={() => setAppSettings({ ttsVoice: v.name })}
                      className={`rounded-full border px-2 py-0.5 text-xs ${appSettings.ttsVoice === v.name ? "border-[var(--color-accent)] bg-[var(--color-accent)]/10 text-[var(--color-accent)]" : "border-[var(--color-border)] text-[var(--color-text-muted)] hover:border-[var(--color-accent)]"}`}
                      title="Use this voice"
                    >
                      {v.name}{appSettings.ttsVoice === v.name ? " ✓" : ""}
                    </button>
                    <input
                      defaultValue={v.refText}
                      key={v.name + v.refText}
                      placeholder="What the sample says"
                      spellCheck={false}
                      onBlur={async (e) => {
                        if (e.target.value.trim() !== v.refText) { await api.setClonedVoiceText(v.name, e.target.value).then(refreshVoices, reportError("Couldn't save the words")); }
                      }}
                      className="input min-w-0 flex-1 !py-0.5 text-2xs"
                      title="The sample's text; edit if wrong"
                    />
                    <button
                      onClick={async () => { if (!(await ask({ name: v.name, detail: "The recording it was made from goes too. This can't be undone." }))) return; await api.deleteClonedVoice(v.name).then(() => setAppSettings((s) => (s.ttsVoice === v.name ? { ttsVoice: "" } : {})), reportError("Couldn't delete the voice")); refreshVoices(); }}
                      className="text-[var(--color-text-muted)] hover:text-red-500"
                      title="Delete voice"
                    >
                      <Trash2 size={12} />
                    </button>
                  </div>
                ))}
              </div>
            </div>
          )}
        </div>
      )}
    </section>
  );
}

// ─── Hands-free conversation mode (0.8.2) ─────────────────────────────────────

function ConversationModeSettings() {
  const appSettings = useApp((s) => s.appSettings);
  const setAppSettings = useApp((s) => s.setAppSettings);
  return (
    <section data-search="conversation mode|enable conversation mode|conversation mode (hands-free)">
      <h3 className="mb-1 text-sm font-medium">Hands-free conversation</h3>
      <p className="mb-3 text-xs text-[var(--color-text-muted)]">The mic reopens after each answer. Needs dictation and speech.</p>
      <ToggleRow
        label="Hands-free conversation"
        checked={appSettings.voiceConversationEnabled}
        onChange={(v) => setAppSettings({ voiceConversationEnabled: v })}
      />
    </section>
  );
}

// ─── Skills ─────────────────────────────────────────────────────────────────────
