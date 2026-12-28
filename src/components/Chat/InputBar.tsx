import { liveProjects } from "@/lib/archive";
import { useEffect, useImperativeHandle, useLayoutEffect, useRef, useState, type Ref } from "react";
import { noteHostTyping } from "@/components/Chat/ShareChat";
import { Paperclip, Send, X, Loader2, Square, SlidersHorizontal, Maximize2, Minimize2, Zap, Brain, ScanText, AudioLines, Clock, CornerDownRight, ClipboardList, Telescope } from "lucide-react";
import { Popover } from "@/components/common/Popover";
import { Toggle } from "@/components/common/Toggle";
import * as api from "@/lib/tauri";
import { draftOf, holdDraft, keepDraft, returnDraft, watchDraft } from "@/lib/drafts";
import { keepable } from "@/lib/chatLock";
import { refreshChatsSoon, useApp } from "@/store/app";
import { sendsMessage } from "@/lib/keyboard";
import { byId } from "@/lib/byId";
import { classifyUnreachable } from "@/lib/unreachable";
import { computerOlderThan, connection } from "@/lib/remote/transport";
import { reportError } from "@/lib/reportError";
import { useTts } from "@/store/tts";
import { ModelCombobox } from "@/components/common/ModelCombobox";
import { CHROME_ACTIVE, CHROME_OUTLINED, CHROME_QUIET, PRIMARY_ACTION } from "@/lib/chrome";
import { useDictation, MicButton, DictationMeter } from "@/components/Chat/useDictation";
import { resolveMediaCapable } from "@/lib/media";
import type { InputPart, PendingMode } from "@/lib/types";
import { attachmentToParts, type PendingAttachment } from "@/lib/attachFiles";
import { SlashMenu } from "./SlashMenu";
import { SkillQueue } from "./SkillRuns";
import { PromptHighlight, insertAtCaret, skillParts, usePromptTokens } from "./PromptHighlight";
import { withAgentsCommand } from "@/lib/agentsMode";
import { pastedPictures } from "@/lib/stagedFiles";
import { commandsIn, withoutCommand } from "@/lib/promptTokens";
import {
  appendTranscript,
  AttachError,
  AttachmentRow,
  AudioModeRow,
  useAttachments,
} from "@/components/Chat/Attachments";
import { resolveVisionCapable } from "@/lib/vision";
import { useVisionDetected } from "@/lib/useVisionDetected";
import { resolveBaseModel, resolveBaseProvider, resolveBaseZone, resolveZoneRun } from "@/lib/baseZone";
import { useDismissOnEscape } from "@/lib/useDismissOnEscape";
import { HandoverRow, handoverParts, useHandover } from "./Handover";
import {
  AddFolderButton,
  FilesNeedZone,
  GrantedStrip,
  PathOffers,
  grantAll,
  makeProjectFrom,
  takeQueuedOutcome,
  useChatPaths,
  usePasteOffers,
  type OfferAction,
  type PathOffer,
} from "@/components/Chat/GrantChip";
import { useZoneById } from "@/lib/zoneById";

/** Shared empty result for store selectors. A selector that builds its own `[]`
 *  hands `useSyncExternalStore` a new snapshot on every read, which re-renders
 *  forever — one stable reference is what makes "nothing queued" a no-op. */
const EMPTY: never[] = [];

/** The composer's own commands. `/plan` toggles plan mode instead of being sent. */
const BUILTINS = ["plan", "research", "agents"];
const PLAN_SET = new Set(["plan"]);
const RESEARCH_SET = new Set(["research"]);

/** Sentinel zone id meaning "Quick chat (no zone)" for a one-shot override. */
const SIMPLE_ZONE_ID = "__simple__";
/** Sentinel zone id meaning "Smart chat (router picks zone)" for a one-shot override. */
const SMART_ZONE_ID = "__smart__";
const OV_FIELD_CLS =
  "w-full rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1 text-xs outline-none focus:border-[var(--color-accent)]";

// Lives in `@/lib/attachFiles` now, with the classification and part-building
// that has to agree with it.
export type { PendingAttachment };

export interface InputBarHandle {
  addFiles: (files: FileList | File[]) => Promise<void>;
  /** What a folder drop left to say or offer (0.19.3) — shown above the box. */
  showDropOutcome: (notice: string | null, offers: PathOffer[]) => void;
}

interface InputBarProps {
  chatId: string;
  disabled?: boolean;
  ref?: Ref<InputBarHandle>;
  /** Rendered above the composer, inside its column — for context notices that
   *  belong to the input rather than to the thread (e.g. the subchat banner). */
  notice?: React.ReactNode;
  /** The chat whose box a card (an approval, a question) has replaced. */
  cardIn?: React.RefObject<string | null>;
}

export function InputBar({ chatId, disabled, ref, notice, cardIn }: InputBarProps) {
  const [text, setText] = useState(() => draftOf(chatId));
  // Not on the device for a chat under a lock: what is typed there is not left readable (`pruneDrafts` drops one locked later).
  const mayKeep = useApp((s) => keepable(s.chats, chatId));
  useEffect(() => { (mayKeep ? keepDraft : holdDraft)(chatId, text); }, [text, mayKeep]);
  useEffect(() => watchDraft(chatId, (was, now) => setText((cur) => (cur === was ? now : cur))), [chatId]);
  // A tall editor for reading a long prompt back before it goes (0.18.1).
  const [expanded, setExpanded] = useState(false);
  // Escape (or a pick) closes the slash menu without clearing what was typed;
  // it re-arms when the text stops being a slash query.
  // A saved run stages its rendered prompt here (0.15.4). Keyed on the nonce so
  // running the same one twice still lands, and skipped on first render so a
  // stale draft does not overwrite what is already typed.
  const composerDraft = useApp((s) => s.composerDraft);
  // A draft aimed at this chat, not yet taken, is waiting for this composer to mount
  // (the chat was just brought forward): take it rather than skip it as stale.
  const seenDraftNonce = useRef(composerDraft.chatId === chatId && !composerDraft.taken ? -1 : composerDraft.nonce);
  useEffect(() => {
    if (composerDraft.nonce === seenDraftNonce.current) return;
    seenDraftNonce.current = composerDraft.nonce;
    // With chats side by side, only the focused one's composer takes it,
    // unless the draft names its chat (a review's Fix, 0.24).
    if ((composerDraft.chatId ?? useApp.getState().activeChatId) !== chatId) return;
    useApp.setState((s) => ({ composerDraft: { ...s.composerDraft, taken: true } }));
    setText((cur) =>
      composerDraft.mode === "append" && !composerDraft.text ? cur
      : composerDraft.mode === "append" && cur.trim() !== ""
        ? `${cur.replace(/\s+$/, "")}\n\n${composerDraft.text}`
        : composerDraft.text,
    );
    if (composerDraft.attachments?.length) tray.setPending((p) => [...p, ...composerDraft.attachments!]);
    taRef.current?.focus();
  }, [composerDraft]);

  const taRef = useRef<HTMLTextAreaElement>(null);
  // Commands are words anywhere in the prompt (0.20.1): the menu follows the
  // caret's `/word`, and the overlay draws commands and granted folders.
  const { paths: grantedPaths } = useChatPaths(chatId);
  const grantedList = grantedPaths.map((p) => p.path);
  const tokens = usePromptTokens(text, setText, taRef, grantedList, BUILTINS);
  const slash = tokens.slash;
  // A folder granted while this composer is open — dropped, picked, pasted —
  // goes into the prompt at the caret, so what was handed over is in the words.
  const grantsSince = useRef(Date.now());
  const insertedPaths = useRef(new Set<string>());
  useEffect(() => { grantsSince.current = Date.now(); insertedPaths.current.clear(); }, [chatId]);
  useEffect(() => {
    const fresh = grantedPaths.filter(
      (p) => !p.inherited && p.createdAt >= grantsSince.current - 2000 && !insertedPaths.current.has(p.path),
    );
    if (fresh.length === 0) return;
    fresh.forEach((p) => insertedPaths.current.add(p.path));
    setText((cur) => {
      const add = fresh.map((p) => p.path).filter((p) => !cur.includes(p));
      return add.length === 0 ? cur : insertAtCaret(cur, taRef.current, add.join(" "));
    });
  }, [grantedPaths]);
  const [sending, setSending] = useState(false);
  const sendKey = useApp((s) => s.appSettings.sendKey);
  const chat = useApp((s) => byId(s.chats, chatId) ?? null);
  const studying = useApp((s) => !!s.projects.find((p) => p.id === chat?.projectId)?.studyMode);
  const zones = useApp((s) => s.zones), zoneOf = useZoneById();
  const providers = useApp((s) => s.providers);
  const baseZoneId = useApp((s) => s.appSettings.baseZoneId);
  const setChatZone = useApp((s) => s.setChatZone);
  const visionOverrides = useApp((s) => s.appSettings.visionOverrides);
  const visionDetected = useVisionDetected();
  const audioOverrides = useApp((s) => s.appSettings.audioOverrides);
  const videoOverrides = useApp((s) => s.appSettings.videoOverrides);
  const planMode = !!chat?.planMode;
  // The Telescope button, the options switch and ⌘K arm the next message as research (0.23.x).
  const researchArmed = useApp((s) => s.researchArmed);
  const setResearchArmed = useApp((s) => s.setResearchArmed);
  // Team research (0.23.3): split across sub-agents. null follows the `researchTeam` setting.
  const researchTeamDefault = useApp((s) => Boolean(s.appSettings.researchTeam));
  const [teamOv, setTeamOv] = useState<boolean | null>(null);
  const planWaiting = useApp((s) => !!s.pendingPlanByChat[chatId]);
  const approveByReply = useApp((s) => s.appSettings.planApproveByMessage);
  const setChatPlanMode = useApp((s) => s.setChatPlanMode);
  const togglePlanMode = () =>
    setChatPlanMode(chatId, !planMode).catch(reportError("Couldn't switch plan mode"));
  const fileRef = useRef<HTMLInputElement>(null);
  // Focus-the-composer shortcut (Ctrl/Cmd+K): the store bumps a nonce and the
  // mounted composer takes focus.
  const focusComposerNonce = useApp((s) => s.focusComposerNonce);
  useEffect(() => {
    if (focusComposerNonce > 0 && useApp.getState().activeChatId === chatId) taRef.current?.focus();
  }, [focusComposerNonce]);
  // Dictation (0.8.0): mic capture + transcribe-on-stop, shared with the
  // new-chat composer. Cancels a running recording when the chat switches.
  // In conversation mode (0.8.2) the committed transcript is auto-sent.
  const dictation = useDictation({
    taRef,
    setText,
    cancelKey: chatId,
    cardIn,
    onCommit: (composed) => {
      if (useApp.getState().conversationChatId === chatId && composed.trim()) {
        onSend(composed.trim());
      }
    },
  });
  // Hands-free conversation mode (0.8.2): drives the STT → send → TTS → STT loop.
  const conversationEnabled = useApp((s) => s.appSettings.voiceConversationEnabled);
  const ttsConfigured = useApp((s) => !!s.appSettings.ttsProviderId && !!s.appSettings.ttsModel);
  const conversationActive = useApp((s) => s.conversationChatId === chatId);
  const setConversationChatId = useApp((s) => s.setConversationChatId);
  const ttsStatus = useTts((s) => s.status);
  const prevTtsStatusRef = useRef(ttsStatus);
  // Busy while any participant is generating — the primary OR a perspective
  // zone — so the stop button stays available until the whole turn settles.
  // cancel_stream cancels every participant at once (shared cancel flag).
  const isStreaming = useApp(
    (s) =>
      Boolean(s.streamingByChat[chatId]) ||
      Boolean(s.retryByChat[chatId]) ||
      Object.keys(s.perspectiveStreamsByChat[chatId] ?? {}).length > 0,
  );
  // A request waiting out a provider backoff. Counted as streaming above so the
  // stop button is already on screen — stopping a retry is the same gesture as
  // stopping a stream, and the backend checks the same flag.
  const retry = useApp((s) => s.retryByChat[chatId]);

  // Conversation loop: once a spoken response finishes (TTS returns to idle
  // after playing) and nothing else is in flight, start listening again so the
  // user can reply hands-free.
  useEffect(() => {
    const prev = prevTtsStatusRef.current;
    prevTtsStatusRef.current = ttsStatus;
    if (!conversationActive) return;
    const wasSpeaking = prev === "playing" || prev === "paused" || prev === "loading";
    if (wasSpeaking && ttsStatus === "idle" && !isStreaming && !dictation.voiceRecording && !dictation.transcribing) {
      dictation.startListening();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [conversationActive, ttsStatus, isStreaming]);

  // Leaving the chat (or unmount) ends its conversation loop.
  useEffect(() => {
    return () => {
      if (useApp.getState().conversationChatId === chatId) {
        useApp.getState().setConversationChatId(null);
        useTts.getState().stop();
      }
    };
  }, [chatId]);

  function toggleConversation() {
    if (conversationActive) {
      setConversationChatId(null);
      dictation.cancelListening();
      useTts.getState().stop();
    } else {
      setConversationChatId(chatId);
      dictation.startListening();
    }
  }

  // Sending while a turn is already running (0.9.12). Two different asks, so
  // two modes: "steer" reaches the model at its next step inside the running
  // turn, "next" waits for the turn to end and then sends normally. Defaults to
  // "next" because that is the safe reading of a message typed mid-turn — a
  // follow-up you thought of, not a correction you're sure about.
  const [queueMode, setQueueMode] = useState<PendingMode>("next");
  const queued = useApp((s) => s.pendingByChat[chatId] ?? EMPTY);
  const queuePendingMessage = useApp((s) => s.queuePendingMessage);
  const cancelPending = useApp((s) => s.cancelPendingMessage);

  // One-shot overrides for the next send only. ovZone: undefined = use the
  // chat's own zone, null = Quick chat (no zone), string = a specific zone.
  // ovModel "" = no model override.
  const [ovZone, setOvZone] = useState<string | null | undefined>(undefined);
  const [ovModel, setOvModel] = useState("");
  // The zone picked was deleted: the message goes to the chat's own, not to an error.
  useEffect(() => { if (ovZone && ovZone !== SMART_ZONE_ID && !zoneOf(ovZone)) { setOvZone(undefined); setOvModel(""); } }, [ovZone, zones]);
  // "Allow sub-agents" for this message (0.24): sends it with `/agents`.
  const [ovAgents, setOvAgents] = useState(false);
  // Its Compete item (0.23.3): `/agents compete`, candidates in copies, picked by tests.
  const [ovCompete, setOvCompete] = useState(false);
  const [ovOpen, setOvOpen] = useState(false);
  const ovBtnRef = useRef<HTMLButtonElement>(null);
  const [ovModels, setOvModels] = useState<string[]>([]);

  // A Quick turn runs the base zone (Settings → Chat), or the first provider's
  // default model when none is set — the same order the backend resolves.
  const quickProviderId = resolveBaseProvider(providers, zones, baseZoneId)?.id ?? null;
  const quickModel = resolveBaseModel(providers, zones, baseZoneId) || null;
  // Which provider's models the override picker should offer, given the chosen
  // (or default) zone for the turn.
  const ovProviderId = (() => {
    if (ovZone === null) return quickProviderId;
    const zid = ovZone === undefined ? chat?.zoneId ?? null : ovZone;
    if (zid === null) return quickProviderId;
    const z = zoneOf(zid);
    return z ? resolveZoneRun(z, providers, zones, baseZoneId).provider?.id ?? null : null;
  })();

  // Effective model for the next send, honouring one-shot overrides. Used to
  // decide OCR fallback (0.4.0). Null when it can't be predicted (Smart routing
  // picks a zone per turn) — we then skip the fallback hint and let the backend
  // OCR if needed.
  const effectiveModel = (() => {
    if (ovModel.trim()) return ovModel.trim();
    if (ovZone === SMART_ZONE_ID) return null;
    const useQuick = ovZone === null;
    if (useQuick) return quickModel;
    const zid = ovZone === undefined ? chat?.zoneId ?? null : ovZone;
    if (zid === null) return quickModel;
    const z = zoneOf(zid);
    return z ? resolveZoneRun(z, providers, zones, baseZoneId).model || null : null;
  })();
  // True when the chosen model can't see images, so any image/PDF attachment
  // will be sent as OCR-extracted text instead. Honors the per-model manual
  // override (Settings / zone editor) over the name heuristic.
  const ocrFallback =
    effectiveModel != null && !resolveVisionCapable(effectiveModel, visionOverrides, visionDetected);
  // Staged files. When the chosen model can't see images, PDFs are attached as
  // extracted text — better quality than OCR'ing rendered pages — regardless of
  // the global preference.
  // A transcribed upload lands in the composer as ordinary text the user can
  // edit and send (0.12.0) — which is what lets a text-only model take spoken
  // input at all. In "context" injection mode `onTranscript` is never called and
  // the transcript rides along as a hidden attachment part instead.
  const handover = useHandover(chatId); // what arrows on boards hand this chat with the next message
  const tray = useAttachments({
    box: chatId,
    pdfAsText: ocrFallback,
    onTranscript: (t) => appendTranscript(setText, t),
    media: {
      audio: resolveMediaCapable(effectiveModel, "audio", audioOverrides),
      video: resolveMediaCapable(effectiveModel, "video", videoOverrides),
    },
  });
  const pending = tray.pending;
  const hasVisualAttachment = pending.some((a) => a.fileType === "image" || a.fileType === "pdf" || a.fileType === "board");

  useEffect(() => {
    if (!ovOpen || !ovProviderId) return;
    let cancelled = false;
    api.fetchModels(ovProviderId)
      .then((m) => { if (!cancelled) setOvModels(m); })
      .catch(() => { if (!cancelled) setOvModels([]); });
    return () => { cancelled = true; };
  }, [ovOpen, ovProviderId]);

  const overrideActive = ovZone !== undefined || ovModel.trim() !== "" || ovAgents;
  /** The zone and model picked for the next message, as the backend takes them. */
  const pick = {
    zoneId: ovZone === undefined ? undefined : ovZone ?? SIMPLE_ZONE_ID, // includes SMART_ZONE_ID sentinel as-is
    model: ovModel.trim() || undefined,
  };
  const picked = !!(pick.zoneId || pick.model);
  const pickedZone = (id: string) => (id === SIMPLE_ZONE_ID ? "Quick chat" : id === SMART_ZONE_ID ? "Smart chat" : zoneOf(id)?.name ?? "zone");
  const overrideLabel = (() => {
    const parts: string[] = [];
    if (pick.zoneId) parts.push(pickedZone(pick.zoneId));
    if (pick.model) parts.push(pick.model);
    if (ovAgents) parts.push(ovCompete ? "compete" : "sub-agents allowed");
    return parts.join(" · ");
  })();
  function clearOverride() { setOvZone(undefined); setOvModel(""); setOvAgents(false); setOvCompete(false); }

  // Paths handed to the chat (0.19.3): offers from a paste, and what a folder
  // drop had to say. Both are per chat, so a switch clears them.
  const pasteOffers = usePasteOffers();
  const [dropNotice, setDropNotice] = useState<string | null>(null);
  const chatProjectId = chat?.projectId ?? null;
  const projects = useApp((s) => s.projects);
  const setChatProject = useApp((s) => s.setChatProject);
  useEffect(() => {
    // A chat opened from Explorer may have left something to say (0.19.3).
    const queued = takeQueuedOutcome(chatId);
    pasteOffers.setOffers(queued?.offers ?? []);
    setDropNotice(queued?.notice ?? null);
  }, [chatId]); // eslint-disable-line react-hooks/exhaustive-deps

  function offerActions(o: PathOffer): OfferAction[] {
    const out: OfferAction[] = [];
    // Already reachable through the chat's own project: nothing to grant.
    if (!o.granted && !(o.project && o.project.projectId === chatProjectId)) {
      out.push({
        label: "Give access",
        primary: true,
        title: "Let this chat's agents read and edit it, from your next message",
        run: async (x) => { await grantAll(chatId, [x.path], "paste"); pasteOffers.dismiss(x.path); },
      });
    }
    const target = o.project;
    if (target && target.projectId !== chatProjectId && liveProjects(projects).some((p) => p.id === target.projectId)) {
      out.push({
        label: `Move chat to ${target.name}`,
        title: "It then uses the project's folder, notes and files",
        run: async (x) => {
          await setChatProject(chatId, target.projectId).catch(reportError("Couldn't move the chat"));
          pasteOffers.dismiss(x.path);
        },
      });
    } else if (!target && o.looksLikeProject && o.isDir && !chatProjectId) {
      out.push({
        label: "Make it a project",
        title: "A project on this folder, with this chat in it",
        run: async (x) => {
          await makeProjectFrom(chatId, x.path).catch(reportError("Couldn't make the project"));
          pasteOffers.dismiss(x.path);
        },
      });
    }
    return out;
  }

  // As it is now: the first one went on asking for speech to text, or an older model's kind of file, after both had changed.
  const trayRef = useRef(tray);
  trayRef.current = tray;
  useImperativeHandle(ref, () => ({
    addFiles: (files) => trayRef.current.addFiles(files),
    showDropOutcome: (notice, offers) => {
      setDropNotice(notice);
      if (offers.length) {
        pasteOffers.setOffers((cur) => [...cur.filter((c) => !offers.some((o) => o.path === c.path)), ...offers]);
      }
    },
  }), [chatId]); // eslint-disable-line react-hooks/exhaustive-deps

  // Grow the textarea with its content up to the CSS max-height, after which
  // the `overflow-y-auto` class takes over and a scrollbar appears.
  useLayoutEffect(() => {
    const el = taRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${el.scrollHeight}px`;
  }, [text]);


  // One press, one send: the mic, a mode switch or a research run is waited for before `sending` shows, and a second
  // Enter in that time sent the message again.
  const pressRef = useRef<object | null>(null);
  async function press(run: (done: () => void) => Promise<void>) {
    if (pressRef.current || sending || disabled) return;
    const mine = (pressRef.current = {});
    const done = () => { if (pressRef.current === mine) pressRef.current = null; };
    try { await run(done); } finally { done(); }
  }
  const onSend = (explicitText?: string) => press((done) => send(done, explicitText));
  const onQueue = () => press(queue);

  async function send(done: () => void, explicitText?: string) {
    // A transcript or a PDF still being read would be dropped by a send that
    // doesn't wait for it — the chip carries no content until then. Guarded here
    // as well as on the button because Enter doesn't go through the button.
    if (tray.reading) return;
    // Send pressed mid-dictation means "send what I am saying": stop the mic,
    // wait for the transcript, and send that. `explicitText` is conversation
    // mode, which is already sending a transcript and must not stop the loop.
    const dictated = explicitText === undefined ? await dictation.finishForSend() : null;
    if (dictated === false) return;
    if (dictated !== null) setText(dictated); // the recording is gone: a send that stops below keeps the words
    const typed = explicitText ?? dictated ?? text;
    // `/plan` switches the mode first, then anything else typed goes as the
    // message — "/plan refactor the parser" asks for that plan in one go.
    const planned = commandsIn(typed, PLAN_SET).length > 0;
    if (planned) {
      try {
        await setChatPlanMode(chatId, !planMode);
      } catch (e) {
        reportError("Couldn't switch plan mode")(e);
        return;
      }
    }
    // `/research <question>` (0.22.x) arms a research run for this message:
    // one agent, a budget of searches and page reads, a cited answer.
    const researched = researchArmed || commandsIn(typed, RESEARCH_SET).length > 0;
    let sourceText = planned ? withoutCommand(typed, "plan") : typed;
    if (researched) {
      sourceText = withoutCommand(sourceText, "research");
      // `/research team <question>`: only a first word "team" counts, as the backend reads it.
      const teamWord = /^\s*team\s+/i.exec(sourceText);
      if (teamWord) sourceText = sourceText.slice(teamWord[0].length);
      const team = teamWord ? true : teamOv ?? undefined;
      if (!sourceText.trim()) {
        reportError("Couldn't start the research")(new Error("Type the question after /research."));
        return;
      }
      try {
        await api.startResearch(chatId, sourceText.trim(), { team });
      } catch (e) {
        reportError("Couldn't start the research")(e);
        return;
      }
      setResearchArmed(false);
      setTeamOv(null);
    }
    const hasText = sourceText.trim().length > 0;
    // Read fresh at the send: what arrows hand over now (no card on any board: nothing to ask).
    const given = handover.h && !handover.h.boards.length ? { parts: [], sent: [] } : await handoverParts(chatId).catch(() => ({ parts: [], sent: [] }));
    if (!hasText && pending.length === 0 && given.parts.length === 0) {
      if (planned) setText("");
      return;
    }

    setSending(true);
    const savedText = sourceText; // the words just dictated included
    const savedPending = pending;
    let sentParts: InputPart[] = [];
    let sentOpts: { zoneId?: string | null; model?: string | null; clientId?: string } | undefined;

    try {
      const parts: InputPart[] = [];
      const visibleTextParts: string[] = [];
      if (hasText) visibleTextParts.push(sourceText.trim());

      const joined = ovAgents ? withAgentsCommand(visibleTextParts.join("\n\n"), ovCompete) : visibleTextParts.join("\n\n");
      if (joined) {
        parts.push({ type: "text", text: joined });
      }
      // Each `/skill` in the prompt hands the model that skill's instructions,
      // unseen in the transcript, where the word itself stays (0.20.1).
      parts.push(...(await skillParts(commandsIn(sourceText, tokens.skillNames), chatId)));

      for (const att of pending) {
        parts.push(...attachmentToParts(att));
        // The rendered pages are also kept as a stored attachment, so the chat
        // can show them again without re-rendering the PDF.
        if (att.fileType === "pdf" && Array.isArray(att.payload)) {
          api.savePdfAttachment(chatId, att.fileName, att.payload).catch(console.error);
        }
      }

      parts.push(...given.parts);

      setText("");
      setExpanded(false);
      tray.clear();
      setSending(false);
      done();
      clearOverride();

      sentParts = parts;
      sentOpts = { zoneId: pick.zoneId ?? null, model: pick.model ?? null, clientId: crypto.randomUUID() };
      // Remembered as it leaves (shortcut: a send that fails before reaching the chat doesn't hand them over again; the message keeps them if it is held to resend)
      if (given.sent.length) void api.markChatHandoverSent(chatId, given.sent).then(handover.reload, console.error);
      await api.sendMessage(chatId, parts, sentOpts);
      void refreshChatsSoon();
    } catch (e) {
      // The reason is already on screen: a failed turn lands in the chat's
      // error card (TurnErrorNotice). What is left to do here is give the
      // message back for a retry — but only into an empty composer. The turn
      // may have run for minutes, and anything typed since is newer than this.
      console.error("send failed:", e);
      setSending(false);
      const down = classifyUnreachable(e);
      // The phone could not reach its computer: the message never left. Hold it,
      // visibly ("Will send when connected"), and it goes once, when the network is back.
      if (down?.kind === "computer" && sentParts.length > 0) {
        useApp.getState().holdUnsent(chatId, { parts: sentParts, opts: sentOpts, text: savedText.trim() || "(attachment)", attachments: savedPending, at: Date.now() });
        return;
      }
      // The model could not be reached: the message is already in the chat, and
      // putting it back in the box would send it twice. Retry on the card resumes.
      if (down?.kind === "model") return;
      setText((cur) => (cur.trim() ? cur : savedText));
      returnDraft(chatId, savedText, keepable(useApp.getState().chats, chatId) ? keepDraft : holdDraft); // the box may be gone by now
      tray.setPending((cur) => (cur.length ? cur : savedPending));
      if (/too large to send/.test(String(e))) reportError("Couldn't send your message")(e); // it never reached the chat, so no card says it
    }
  }

  /**
   * Hand the composer's text to a turn that is already running. Attachments
   * can't ride along (the queue carries text), so the button is disabled while
   * any are staged rather than dropping them silently.
   */
  async function queue(done: () => void) {
    if (pending.length > 0) return;
    const dictated = await dictation.finishForSend();
    if (dictated === false) return;
    if (dictated !== null) setText(dictated);
    let body = (dictated ?? text).trim();
    // Mid-turn too: the running turn re-reads the mode after each tool step.
    if (commandsIn(body, PLAN_SET).length > 0) {
      try {
        await setChatPlanMode(chatId, !planMode);
      } catch (e) {
        reportError("Couldn't switch plan mode")(e);
        return;
      }
      body = withoutCommand(body, "plan");
      if (!body) {
        setText("");
        return;
      }
    }
    if (!body) return;
    const words = body;
    if (ovAgents) body = withAgentsCommand(body, ovCompete);
    // Research starts a turn of its own: it waits for this one, and the
    // backend arms it when it is sent (`research::arm`).
    const research = researchArmed || commandsIn(body, RESEARCH_SET).length > 0;
    if (research && commandsIn(body, RESEARCH_SET).length === 0) body = `/research ${teamOv ? "team " : ""}${body}`;
    setSending(true);
    setText("");
    if (research) setResearchArmed(false);
    const cut = connection() !== "live"; // known before it is tried: it can't have arrived without us hearing
    try {
      // A `/skill` in a queued message loads like one sent directly.
      const skills = await skillParts(commandsIn(body, tokens.skillNames), chatId);
      // A computer before 0.23.14 would answer it with the chat's own zone and model.
      if (picked && (await computerOlderThan("0.23.14"))) throw new Error("Your computer needs a newer MultiZone to use another zone or model for a waiting message. Update it there, or send it when the answer is done.");
      const accepted = await queuePendingMessage(chatId, body, research || picked ? "next" : queueMode, skills.map((p) => p.text), pick);
      // The turn finished between the keystroke and the call — there is nothing
      // left to queue behind, so send it as an ordinary message.
      if (!accepted) {
        setSending(false);
        return await send(done, words);
      }
      clearOverride(); // it went with this one
    } catch (e) {
      // Away from the computer: kept here like any other, and it goes when the link is back and the answer is done.
      // Research stays in the box: only the computer's own queue arms it.
      if (cut && !research && classifyUnreachable(e)?.kind === "computer") {
        useApp.getState().holdUnsent(chatId, { parts: [{ type: "text", text: body }], opts: { zoneId: pick.zoneId ?? null, model: pick.model ?? null, clientId: crypto.randomUUID() }, text: words, at: Date.now() });
        clearOverride(); // it went with this one
        return;
      }
      reportError("Couldn't hold the message for later. Try again")(e);
      setText((cur) => (cur.trim() ? cur : body));
      returnDraft(chatId, body, keepable(useApp.getState().chats, chatId) ? keepDraft : holdDraft); // the box may be gone by now
    } finally {
      setSending(false);
    }
  }

  // Send now on a held chip: the backend sends it, with the skill part it carried.
  async function sendHeld(id: string) {
    try {
      await api.sendPendingMessage(chatId, id);
      void refreshChatsSoon();
    } catch (e) {
      // Its words stay on the chip, unless another window sent them: in the box as well they would go twice.
      reportError("Couldn't send the message")(e);
    }
  }

  function onPaste(e: React.ClipboardEvent<HTMLTextAreaElement>) {
    // A pasted path goes in as text, as it always did, and is also offered as
    // a grant once the desktop confirms it exists.
    const pastedText = e.clipboardData?.getData("text/plain");
    if (pastedText) pasteOffers.fromText(pastedText);
    const pictures = pastedPictures(e.clipboardData);
    if (pictures.length === 0) return;
    e.preventDefault();
    void tray.addFiles(pictures);
  }

  return (
    // No rule above the composer (0.18.1): the box carries its own outline,
    // and a second line across the window sat a few pixels off the sidebar
    // footer's. The bottom inset is the footer's, so the two bottoms agree.
    // No fill either: only the prompt box is opaque, and the background shows
    // either side of it.
    <div className="px-2 pb-2 pt-1 sm:px-4">
      <div className="mx-auto w-full max-w-3xl">
        {notice}
        <AttachError tray={tray} />
        <AudioModeRow tray={tray} />
        <AttachmentRow tray={tray} />
        <HandoverRow h={handover.h} onTakeOff={handover.takeOff} />
        <GrantedStrip chatId={chatId} notice={dropNotice} onDismissNotice={() => setDropNotice(null)}>
          {chat && !chat.zoneId && !chat.smartRouting && !chat.initiatedByZoneId && chat.zoneLayout !== "columns" && !studying && (
            <FilesNeedZone quick={resolveBaseZone(zones, baseZoneId)} project={projects.find((p) => p.id === chat.projectId)} onUse={(id) => void setChatZone(chatId, id).catch(reportError("Couldn't change the zone"))} />
          )}
        </GrantedStrip>
        <PathOffers offers={pasteOffers.offers} actions={offerActions} onDismiss={pasteOffers.dismiss} />
        {ocrFallback && hasVisualAttachment && (
          <div
            className="mb-2 flex w-fit items-center gap-1.5 rounded-full border border-amber-500/40 bg-amber-500/10 px-2.5 py-1 text-xs text-amber-600 dark:text-amber-400"
            title={`${effectiveModel} can't see pictures, so the text in attached pictures and PDFs is read out and sent instead.`}
          >
            <ScanText size={11} />
            <span>Pictures are sent as text</span>
          </div>
        )}
        {overrideActive && (
          <div className="mb-2 flex w-fit items-center gap-1.5 rounded-full border border-[var(--color-accent)]/40 bg-[var(--color-accent)]/10 px-2.5 py-1 text-xs text-[var(--color-accent)]">
            <Zap size={11} />
            <span>This message: {overrideLabel}</span>
            <button onClick={clearOverride} className="hover:text-[var(--color-text)]" title="Go back to this chat's zone and model">
              <X size={11} />
            </button>
          </div>
        )}
        {queued.length > 0 && (
          <div className="mb-2 flex flex-wrap gap-2">
            {queued.map((q) => (
              <div
                key={q.id}
                className="flex max-w-full items-center gap-1.5 rounded-full border border-[var(--color-accent)]/40 bg-[var(--color-accent)]/10 px-2.5 py-1 text-xs text-[var(--color-accent)]"
                data-held={q.held ? "true" : undefined}
                title={
                  q.held
                    ? `Not sent: the answer was stopped or failed.\n\n${q.text}`
                    : q.mode === "steer"
                    ? `Waiting to reach the model at its next step:\n\n${q.text}`
                    : `Will be sent when this answer is finished:\n\n${q.text}`
                }
              >
                {q.mode === "steer" ? <CornerDownRight size={11} /> : <Clock size={11} />}
                <span className="max-w-[17.5rem] truncate">{q.text || "A note from the app"}</span>
                {(q.zoneId || q.model) && <span className="max-w-[10rem] shrink-0 truncate opacity-75">to {[q.zoneId && pickedZone(q.zoneId), q.model].filter(Boolean).join(", ")}</span>}
                {q.held && (
                  <button onClick={() => sendHeld(q.id)} className="shrink-0 font-medium underline hover:text-[var(--color-text)]">
                    Send now
                  </button>
                )}
                <button
                  onClick={() => cancelPending(chatId, q.id)}
                  className="shrink-0 hover:text-[var(--color-text)]"
                  title={q.held ? "Discard" : "Take this back"}
                >
                  {q.held ? "Discard" : <X size={11} />}
                </button>
              </div>
            ))}
          </div>
        )}
        {/* A busy provider, and the wait before the next attempt. This used to
            be an error that ended the turn and then refused to send anything at
            all for thirty seconds; retrying is the app's job, and stopping is
            the button already sitting to the right of this row. */}
        {retry && (
          <div className="mx-auto mb-2 flex w-fit max-w-full items-center gap-2 rounded-full border border-amber-500/40 bg-amber-500/10 px-3 py-1 text-xs text-[var(--color-text-muted)]">
            <Loader2 size={11} className="shrink-0 animate-spin text-amber-500" />
            <span className="shrink-0">
              {retry.attempt === 0 ? "The model is still loading…" : `Provider busy — retrying${retry.secondsLeft > 0 ? ` in ${retry.secondsLeft}s` : "…"}`}
            </span>
            {retry.attempt > 0 && (
              <span className="shrink-0 tabular-nums opacity-60">
                {retry.attempt}/{retry.max}
              </span>
            )}
          </div>
        )}
        {/* Only once there is something to send: the choice between "now" and
            "after" is about a message that exists. Shown on an empty composer it
            was a permanent mid-turn fixture asking about nothing. Centred over
            the composer so it reads as part of it. */}
        {isStreaming && text.trim() !== "" && (
          <div className="mx-auto mb-2 flex w-fit max-w-full items-center gap-2 rounded-full border border-[var(--color-border)] bg-[var(--color-panel)] py-1 pl-3 pr-1 text-xs text-[var(--color-text-muted)]">
            <span className="shrink-0">Still working, send new message:</span>
            <QueueModeChip
              label="now"
              icon={<CornerDownRight size={10} />}
              active={queueMode === "steer" && !picked}
              disabled={picked}
              title={picked ? `It waits for this answer to finish, to go to ${overrideLabel}` : "Give it to the model at its next step. Nothing done so far is lost."}
              onClick={() => setQueueMode("steer")}
            />
            <QueueModeChip
              label="after"
              icon={<Clock size={10} />}
              active={queueMode === "next" || picked}
              title="Keep it until this answer is finished, then send it."
              onClick={() => setQueueMode("next")}
            />
          </div>
        )}
        {/* Plan mode withholds tools, so it has to be visible while it is on.
            Entered with /plan, the Plan panel's switch, or by the model (as
            the planEntry setting allows); this chip turns it off. */}
        {planMode && (
          <div className="mb-2 flex items-center gap-2">
            <button
              onClick={togglePlanMode}
              title="Leave plan mode (or type /plan)"
              className="mz-hit flex items-center gap-1.5 rounded-full border border-[var(--color-accent)] bg-[var(--color-accent)]/10 px-2.5 py-1 text-xs text-[var(--color-accent)] hover:bg-[var(--color-accent)]/20"
            >
              <ClipboardList size={11} />
              Plan mode
              <X size={11} />
            </button>
            <span className="text-2xs text-[var(--color-text-muted)]">
              Read-only until you approve a plan.
            </span>
          </div>
        )}
        {researchArmed && (
          <div className="mb-2 flex items-center gap-2">
            <button
              onClick={() => setResearchArmed(false)}
              title="Send the next message as a plain one"
              className="mz-hit flex items-center gap-1.5 rounded-full border border-[var(--color-accent)] bg-[var(--color-accent)]/10 px-2.5 py-1 text-xs text-[var(--color-accent)] hover:bg-[var(--color-accent)]/20"
            >
              <Telescope size={11} />
              Deep research
              <X size={11} />
            </button>
            <span className="text-2xs text-[var(--color-text-muted)]">
              The next message is researched and answered with sources.
            </span>
          </div>
        )}
        <DictationMeter dictation={dictation} />
        {/* Two rows (0.18.1): the prompt the full width of the box, so a long one
            reads as a page rather than a strip beside four buttons, and the
            controls in a quiet row underneath it. Its fill, edge and focus ring
            are `.mz-composer` in styles.css, worked out per theme and glass. */}
        <div className="mz-composer relative border px-2.5 pb-1.5 pt-2">
          {/* MCP prompts and resources (0.15.3). Opens on a `/` in the first
              column only — a path mid-sentence is not a command. */}
          {slash !== null && (
            <SlashMenu
              query={slash}
              onPick={tokens.pick}
              onClose={tokens.dismiss}
              builtins={[
                { name: "plan", description: planMode ? "Leave plan mode" : "Enter plan mode" },
                { name: "research", description: "Research the web, with sources" },
                { name: "agents", description: "Allow sub-agents for this message" },
              ]}
            />
          )}
          <SkillQueue names={commandsIn(text, tokens.skillNames)} off={commandsIn(text, tokens.offNames)} loading={sending} />
          <div className="relative">
          {tokens.highlighted && (
            <PromptHighlight
              ref={tokens.overlayRef}
              text={text}
              commands={tokens.names}
              caret={tokens.caret}
              paths={grantedList}
              className="px-1 py-1 text-sm leading-relaxed"
            />
          )}
          <textarea
            value={text}
            onChange={(e) => {
              setText(e.target.value);
              noteHostTyping(chatId);
              tokens.changed(e.target.value, e.target.selectionStart ?? e.target.value.length);
            }}
            {...tokens.textareaProps}
            onFocus={handover.reload}
            onPaste={onPaste}
            onKeyDown={(e) => {
              // The slash menu took this key (a pick), so it is not a send.
              if (e.defaultPrevented) return;
              if (sendsMessage(e, sendKey)) {
                e.preventDefault();
                if (isStreaming) onQueue();
                else onSend();
              }
            }}
            ref={taRef}
            rows={1}
            data-composer={chatId}
            placeholder={
              disabled
                ? "Pick a zone for this chat first"
                : planWaiting
                  ? approveByReply
                    ? "Say “go ahead”, or what to change…"
                    : "Say what to change in the plan…"
                  : "Send a message…"
            }
            aria-label="Message"
            className={`relative block w-full resize-none overflow-y-auto bg-transparent px-1 py-1 coarse:py-2.5 text-sm leading-relaxed outline-none ${
              tokens.textClass
            }`}
            style={{ maxHeight: expanded ? "70vh" : "40vh", minHeight: expanded ? "40vh" : 24, scrollbarGutter: "stable" }}
            disabled={disabled}
          />
          </div>
          <div className="mt-1 flex flex-wrap items-center justify-end gap-0.5">
          <button
            onClick={() => fileRef.current?.click()}
            className={`rounded p-1.5 ${CHROME_QUIET}`}
            title="Attach files"
          >
            <Paperclip size={16} />
          </button>
          <AddFolderButton onPick={(paths) => void grantAll(chatId, paths, "picker")} />
          <button
            onClick={() => { setResearchArmed(!researchArmed); taRef.current?.focus(); }}
            aria-pressed={researchArmed}
            className={`rounded p-1.5 ${researchArmed ? CHROME_ACTIVE : CHROME_QUIET}`}
            title={researchArmed ? "Don't research the next message" : "Deep research with sources (/research)"}
          >
            <Telescope size={16} />
          </button>
          <input
            ref={fileRef}
            type="file"
            multiple
            className="hidden"
            onChange={(e) => {
              tray.addFiles(e.target.files);
              e.target.value = "";
            }}
          />
          {conversationEnabled && ttsConfigured && (
            <button
              aria-pressed={conversationActive} onClick={toggleConversation}
              disabled={disabled}
              title={conversationActive ? "End the hands-free conversation" : "Start hands-free conversation"}
              className={`rounded p-1.5 disabled:opacity-40 ${
                conversationActive ? CHROME_ACTIVE : CHROME_QUIET
              }`}
            >
              <AudioLines size={16} className={conversationActive ? "animate-pulse" : ""} />
            </button>
          )}
          <div>
            <button
              ref={ovBtnRef}
              aria-haspopup="dialog" aria-expanded={ovOpen} onClick={() => setOvOpen((v) => !v)}
              disabled={disabled}
              title="Options for this message (zone / model)"
              className={`rounded p-1.5 disabled:opacity-40 ${
                overrideActive || ovOpen ? CHROME_ACTIVE : CHROME_QUIET
              }`}
            >
              <SlidersHorizontal size={16} />
            </button>
            <Popover
              open={ovOpen}
              onClose={() => setOvOpen(false)}
              anchorRef={ovBtnRef}
              side="top"
              zIndex={30}
              className="w-72 rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] p-3 shadow-lg"
            >
                <div>
                  <div className="mb-2 text-2xs font-medium text-[var(--color-text-muted)]">
                    For this message only
                  </div>

                  <div className="mb-1 text-xs text-[var(--color-text-muted)]">Zone</div>
                  <div className="mb-3 flex flex-wrap gap-1">
                    <OvChip label="Chat default" active={ovZone === undefined} onClick={() => setOvZone(undefined)} />
                    <OvChip label="Quick" icon={<Zap size={10} />} active={ovZone === null} onClick={() => setOvZone(null)} />
                    <OvChip label="Smart" icon={<Brain size={10} />} active={ovZone === SMART_ZONE_ID} onClick={() => setOvZone(SMART_ZONE_ID)} />
                    {zones.map((z) => (
                      <OvChip
                        key={z.id}
                        label={z.name}
                        active={ovZone === z.id}
                        onClick={() => setOvZone(z.id)}
                      />
                    ))}
                  </div>

                  <div className="mb-1 flex items-center justify-between text-xs text-[var(--color-text-muted)]">
                    <span>Model</span>
                    {ovModel.trim() && (
                      <button onClick={() => setOvModel("")} className="hover:text-[var(--color-text)]">Reset</button>
                    )}
                  </div>
                  <ModelCombobox
                    value={ovModel}
                    onChange={setOvModel}
                    options={ovModels}
                    className={OV_FIELD_CLS}
                    placeholder="Zone's default model"
                    label="Model for this message"
                  />

                  <label className="mt-3 flex items-center justify-between gap-2 text-xs">
                    <span title="Reads up on the web and answers with sources, like /research">Deep research</span>
                    <Toggle checked={researchArmed} onChange={setResearchArmed} />
                  </label>
                  {researchArmed && (
                    <label className="mt-1.5 flex items-center justify-between gap-2 pl-3 text-2xs text-[var(--color-text-muted)]">
                      <span title="Several sub-agents each take a part of the question (/research team)">Team</span>
                      <Toggle checked={teamOv ?? researchTeamDefault} onChange={setTeamOv} />
                    </label>
                  )}
                  <label className="mt-2 flex items-center justify-between gap-2 text-xs">
                    <span title="This message may start sub-agents, like /agents">Allow sub-agents</span>
                    <Toggle checked={ovAgents} onChange={setOvAgents} />
                  </label>
                  {ovAgents && (
                    <label className="mt-1.5 flex items-center justify-between gap-2 pl-3 text-2xs text-[var(--color-text-muted)]">
                      <span title="Candidates fix it in separate copies; the tests rank them and the lead picks one. Needs a project folder and a test command">Compete</span>
                      <Toggle checked={ovCompete} onChange={setOvCompete} />
                    </label>
                  )}
                </div>
            </Popover>
          </div>
            <div className="flex-1" />
            {(expanded || text.length > 280 || text.split("\n").length > 5) && (
              <button
                onClick={() => { setExpanded((v) => !v); taRef.current?.focus(); }}
                title={expanded ? "Make the message box smaller" : "Make the message box bigger"}
                className={`rounded p-1.5 ${expanded ? CHROME_ACTIVE : CHROME_QUIET}`}
              >
                {expanded ? <Minimize2 size={16} /> : <Maximize2 size={16} />}
              </button>
            )}
            <MicButton dictation={dictation} disabled={disabled} />
          {isStreaming ? (
            <>
              <button
                onClick={onQueue}
                disabled={
                  disabled || sending || pending.length > 0 ||
                  // Nothing typed is still something to send while the mic is
                  // live — the words are in the air, not in the box yet.
                  (text.trim() === "" && !dictation.voiceRecording)
                }
                title={
                  pending.length > 0
                    ? "Files can only be sent once this answer is finished"
                    : queueMode === "steer"
                      ? "Send to the model at its next step"
                      : "Send when this answer is finished"
                }
                className={`rounded p-1.5 ${PRIMARY_ACTION}`}
              >
                <Send size={16} />
              </button>
              <button
                onClick={() => useApp.getState().stopChat(chatId).catch(reportError("Couldn't stop the answer"))}
                className="flex items-center gap-1 rounded bg-[var(--color-panel-hover)] p-1.5 coarse:min-h-11 coarse:min-w-11 coarse:justify-center text-[var(--color-text)] hover:bg-[var(--color-border)]"
                title="Stop the answer"
              >
                <Loader2 size={14} className="mz-live animate-spin text-[var(--color-accent)]" />
                <Square size={12} />
              </button>
            </>
          ) : (
            <button
              onClick={() => onSend()}
              disabled={
                disabled || sending || tray.reading ||
                (text.trim() === "" && pending.length === 0 && !dictation.voiceRecording && !handover.h?.items.some((i) => i.state === "ready"))
              }
              className={`rounded p-1.5 ${PRIMARY_ACTION}`}
              title={tray.transcribing ? "Waiting for the transcript…" : tray.reading ? "Reading the file…" : "Send"}
            >
              <Send size={16} />
            </button>
          )}
          </div>
        </div>
      </div>
    </div>
  );
}

/** One option of the mid-turn send-mode toggle. */
function QueueModeChip({
  label, icon, active, title, onClick, disabled,
}: {
  label: string; icon: React.ReactNode; active: boolean; title: string; onClick: () => void; disabled?: boolean;
}) {
  return (
    <button
      aria-pressed={active} onClick={onClick} disabled={disabled}
      title={title}
      className={`flex shrink-0 items-center gap-1 rounded-full px-2 py-0.5 disabled:cursor-default disabled:opacity-50 ${
        active ? `${CHROME_ACTIVE} bg-[var(--color-accent)]/10` : CHROME_QUIET
      }`}
    >
      {icon}
      {label}
    </button>
  );
}

function OvChip({
  label, active, icon, onClick,
}: {
  label: string; active: boolean; icon?: React.ReactNode; onClick: () => void;
}) {
  return (
    <button
      aria-pressed={active}
      onClick={onClick}
      className={`flex items-center gap-1 rounded-full px-2 py-0.5 coarse:min-h-10 coarse:px-3 text-xs ${
        active ? `${CHROME_ACTIVE} bg-[var(--color-accent)]/10` : CHROME_OUTLINED
      }`}
    >
      {icon}
      {label}
    </button>
  );
}
