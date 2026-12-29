import { barePaths, isolated, titled } from "@/lib/scripts";
import { createContext, memo, useContext, useEffect, useMemo, useRef, useState } from "react";
import { backToComposer } from "@/lib/keyboard";
import { KeptScope, useKept } from "@/lib/kept";
import { BoardCard, BoardPreviewBody } from "@/components/Chat/BoardCard";
import { createPortal } from "react-dom";
import type { ContentPart, Message, InputPart } from "@/lib/types";
import { Markdown } from "@/components/Renderers/Markdown";
import { StreamingMarkdown } from "@/components/Renderers/StreamingMarkdown";
import { useThrottledStreaming } from "@/lib/useThrottledStreaming";
import { PreviewPictures } from "@/components/common/PreviewPictures";
import { AudioLines, User, X, FileType, ZoomIn, Sparkles, Folder, Link2 } from "lucide-react";
import { parseHandover } from "@/lib/handover";
import { StepBlock } from "./StepBlock";
import { ActivityRail } from "./ActivityRail";
import { PerspectiveStatusLine, PrimaryStatusLine } from "./StatusLine";
import { MessageActions } from "./MessageActions";
import { PersonAvatar, whoStyle } from "./PersonAvatar";
import { CitationSources } from "./CitationSources";
import { StackTrace, spawnedSubchatIdsFromBlocks } from "./StackTrace";
import { TurnChanges } from "./TurnChanges";
import { RecalledMemories } from "./RecalledMemories";
import { ReviewCard } from "./ReviewCard";
import type { BotTurn, PerspectiveTurn, Step, TurnBlock } from "@/lib/grouping";
import { chronological, sameBotTurn } from "@/lib/grouping";
import {
  citationKey,
  collectCarriedCitations,
  collectCitations,
  matchedCitations,
  type Citation,
  type FileSource,
} from "@/lib/citations";
import {
  fileAttachmentToPending,
  parseFileAttachments,
  type BoardRef,
  splitAttachments,
} from "@/lib/attachmentParts";
import { attachmentToParts, type PendingAttachment } from "@/lib/attachFiles";
import { EditComposer } from "@/components/Chat/EditComposer";
import { unlessArrived } from "@/lib/unreachable";
import * as api from "@/lib/tauri";
import { reportError } from "@/lib/reportError";
import { refreshChatsSoon, useApp } from "@/store/app";
import { CardView, usePaneChatId, useRows } from "@/lib/paneChat";
import { getZoneIcon } from "@/lib/zoneIcons";
import { useDismissOnEscape } from "@/lib/useDismissOnEscape";
import { useDialogFocus } from "@/lib/useDialogFocus";
import { Disclosure } from "@/components/common/Disclosure";
import { CHROME_QUIET } from "@/lib/chrome";
import { useZoneModel } from "@/lib/useZoneModel";
import { useSkillCommands } from "@/components/Chat/PromptHighlight";
import { SkillRuns, useSkillRuns } from "@/components/Chat/SkillRuns";
import { segments, sentPaths } from "@/lib/promptTokens";
import { withAgentsCommand } from "@/lib/agentsMode";
import { heldSteps, redoneKeys } from "@/lib/stepSummary";
import { byId, indexOfId } from "@/lib/byId";
import { goneZoneName, zoneById, zoneGone } from "@/lib/zoneById";

const NO_MESSAGES: Message[] = [];

/** A long path's last two folders, for a bubble where the whole path would wrap it. */
function pathTail(p: string): string {
  const sep = p.includes("\\") ? "\\" : "/";
  const segs = p.split(/[\\/]/).filter(Boolean);
  return segs.length > 3 ? `…${sep}${segs.slice(-2).join(sep)}` : p;
}

/**
 * A sent prompt with its `/commands` and folders drawn as tokens (0.20.1):
 * chips in the bubble, keycaps and code paths in the editorial style. `ran`
 * adds the skills the message loaded, so a skill uninstalled since still shows.
 */
function SentPrompt({ text, ran, editorial }: { text: string; ran: string[]; editorial: boolean }) {
  const { names } = useSkillCommands();
  const known = ran.length ? new Set([...names, ...ran.map((n) => n.toLowerCase())]) : names;
  return (
    <>
      {segments(text, known, sentPaths(text)).map((s, i) =>
        s.kind === "command" ? (
          editorial ? (
            <kbd key={i} className="mz-kbd"><span className="sl">/</span>{s.text.slice(1)}</kbd>
          ) : (
            <span key={i} className="mz-sent-command"><Sparkles size={10} />{s.text}</span>
          )
        ) : s.kind === "path" ? (
          <code key={i} className="mz-sent-path" title={s.text}>
            <Folder size={11} />{editorial ? s.text : pathTail(s.text)}
          </code>
        ) : (
          <span key={i}>{barePaths(s.text).map((t, j) => (j % 2 ? <bdi key={j} dir="ltr">{t}</bdi> : t))}</span>
        ),
      )}
    </>
  );
}

/** Renders a single text chunk, with its own streaming throttle. */
function TextBlockView({
  text,
  streaming,
  citations,
}: {
  text: string;
  streaming: boolean;
  citations?: Citation[];
}) {
  const visible = useThrottledStreaming(text, streaming);
  // Still arriving: streaming, or paced text catching up after it ended.
  const live = streaming || visible !== text;
  const animation = useApp((s) => s.appSettings.streamAnimation ?? "none");
  const ms = useApp((s) => s.appSettings.streamAnimationMs ?? 250);
  const unit = useApp((s) => s.appSettings.streamUnit ?? "char");
  const card = useContext(CardView); // on a board's card words come a few times a second: put in, not animated
  return (
    <div>
      <StreamingMarkdown
        source={visible}
        citations={citations}
        live={live}
        reveal={live && !card && animation !== "none" && ms > 0 ? { unit, animation, ms } : undefined}
      />
      {live && <span className="mz-live animate-pulse">▌</span>}
    </div>
  );
}

function parseParts(json: string): ContentPart[] {
  try {
    const arr = JSON.parse(json);
    if (Array.isArray(arr)) return arr;
  } catch {}
  return [{ type: "text", text: json }];
}

/** The user's message that opened the round a turn belongs to. */
function roundOpener(messages: Message[] | undefined, firstTurnMsgId: string | undefined): Message | null {
  if (!messages || !firstTurnMsgId) return null;
  const at = indexOfId(messages, firstTurnMsgId);
  for (let i = (at < 0 ? messages.length : at) - 1; i >= 0; i--) if (messages[i].role === "user" && !messages[i].zoneId) return messages[i];
  return null;
}

/**
 * File attachments from the primary user message that opened this turn's round,
 * surfaced as citation sources (0.4.1). PDFs rendered as images carry a page
 * count; everything else is named alone.
 */
function deriveFileSources(user: Message | null): FileSource[] {
  if (!user) return [];
  return parseFileAttachments(parseParts(user.content)).map((p) => ({
    fileName: p.fileName,
    pages: p.mode === "images" ? p.pages.length : undefined,
  }));
}

type MessagePreview =
  | { kind: "image"; url: string }
  | { kind: "pdf-images"; fileName: string; pages: string[] }
  | { kind: "pdf-text"; fileName: string; text: string }
  | { kind: "file-text"; fileName: string; text: string }
  | { kind: "board"; board: BoardRef; image: string };

/** A message's pictures, each opening large with a click. */
function Pictures({ urls, alt, className = "" }: { urls: string[]; alt: string; className?: string }) {
  const [open, setOpen] = useState<string | null>(null);
  if (!urls.length) return null;
  return (
    <div className={`flex flex-wrap gap-2 ${className}`}>
      {urls.map((url, i) => (
        <button key={i} onClick={() => setOpen(url)} className="group relative rounded border border-[var(--color-border)] hover:border-[var(--color-accent)]" title="Click to preview">
          <img src={url} alt={alt} className="max-h-48 rounded" />
          <span className="absolute inset-0 flex items-center justify-center rounded bg-black/0 transition group-hover:bg-black/20">
            <ZoomIn size={20} className="opacity-0 text-white drop-shadow group-hover:opacity-100 transition" />
          </span>
        </button>
      ))}
      {open && <MessagePreviewModal preview={{ kind: "image", url: open }} onClose={() => setOpen(null)} />}
    </div>
  );
}

function UserMessageImpl({ message }: { message: Message }) {
  const parts = parseParts(message.content);
  const text = parts
    .filter((p): p is Extract<ContentPart, { type: "text" }> => p.type === "text")
    .map((p) => p.text)
    .join("\n\n");
  const images = parts.filter(
    (p): p is Extract<ContentPart, { type: "image_url" }> => p.type === "image_url",
  );
  // Recordings and clips the model received as themselves (0.18.1), as a
  // playable source and the format the part carried.
  type Media = { kind: "audio" | "video"; format: string; url: string };
  const media = parts.flatMap((p: ContentPart): Media[] =>
    p.type === "input_audio"
      ? [{ kind: "audio", format: p.input_audio.format, url: `data:audio/${p.input_audio.format};base64,${p.input_audio.data}` }]
      : p.type === "video_url"
        ? [{ kind: "video", format: "mp4", url: p.video_url.url }]
        : [],
  );
  // hidden_text and hidden_image parts are never rendered — they are sent to
  // the model but kept invisible in the chat UI.
  // Hidden parts carry the attachments. `unclaimedHidden` is whatever they also
  // carry that isn't one — passed through an edit untouched, since it is context
  // the turn had and nothing on screen can stand in for it.
  const { attachments: fileAttachments, unclaimedHidden } = splitAttachments(parts);
  // What arrows on a board handed over with this message (The Grid, step 4): kept as they went, shown by name.
  const handed = unclaimedHidden.flatMap((p) => { const h = p.type === "hidden_text" ? parseHandover(p.text) : null; return h ? [h] : []; });
  // The skills this turn ran ride in the unclaimed hidden parts (0.21.0).
  const runs = useSkillRuns(text, unclaimedHidden);
  const editorial = useApp((s) => s.theme.messageStyle === "editorial");

  const [editing, setEditing] = useKept("edit", false);
  const [preview, setPreview] = useState<MessagePreview | null>(null);
  const resending = useRef(false);
  // In a subchat, user-role turns are the owning zone's prompts — render them
  // with that zone's avatar instead of the generic user avatar.
  const subchatZone = useApp((s) => {
    const chat = byId(s.chats, message.chatId);
    if (!chat?.initiatedByZoneId) return null;
    return zoneById(s, chat.initiatedByZoneId) ?? null;
  });
  const SenderIcon = subchatZone ? getZoneIcon(subchatZone.icon) : User;
  const senderBg = subchatZone?.accentColor ?? "var(--color-accent)";
  // A guest's message in a shared chat (docs/LIVE_SHARING.md): theirs on the left in their colour, yours on the right.
  const guest = message.author;
  const guestId = message.authorId ?? guest ?? "";
  const time = new Date(message.createdAt).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  const guestLook = { id: guestId, icon: message.authorIcon, title: `${guest}, a guest` };

  /**
   * What this turn is carrying, in the shape a composer stages files in — the
   * visible images and the recovered file attachments as one list. Rebuilt only
   * when the message changes, so the ids stay stable while the editor is open.
   */
  const carried = useMemo<PendingAttachment[]>(
    () => [
      ...images.map((img) => ({
        id: crypto.randomUUID(),
        fileName: "image",
        fileType: "image" as const,
        payload: img.image_url.url,
      })),
      ...media.map((m) => ({
        id: crypto.randomUUID(),
        fileName: m.kind === "video" ? "video" : `recording.${m.format}`,
        fileType: "media" as const,
        payload: m.url,
        media: { kind: m.kind, format: m.format },
      })),
      ...fileAttachments.map(fileAttachmentToPending),
    ].map((a, i) => ({ ...a, id: `${message.id}:${i}` })), // the same ones when this turn is drawn again
    [message.content],
  );

  /**
   * Send this turn again — the given text plus the attachments it should carry —
   * in place of this message and everything after it, which go once the new one
   * is saved: a send that is refused leaves them, and rejects here. Shared by "Save"
   * (an edit) and "Resend" (unchanged), which differ only in what they pass.
   *
   * Attachments arrive as staged items rather than as the old parts, so an
   * attachment removed in the editor is genuinely gone and one added is
   * genuinely sent. A newly added PDF is stored for the chat the same way the
   * composer stores one; the ones the message already had are already stored.
   */
  async function resend(nextText: string, attachments: PendingAttachment[]) {
    // The turn isn't streaming yet between the click and the send, so the
    // button's own disabled state can't cover this window.
    if (resending.current) return;
    resending.current = true;
    const chatId = message.chatId;
    const known = new Set(carried.map((a) => a.id));
    try {
      const next: InputPart[] = [];
      // `/agents` was taken out of the stored text; put it back so the turn asks again.
      const body = message.agentsAsked ? withAgentsCommand(nextText) : nextText;
      if (body) next.push({ type: "text", text: body });
      for (const att of attachments) {
        next.push(...attachmentToParts(att));
        if (!known.has(att.id) && att.fileType === "pdf" && Array.isArray(att.payload)) {
          api.savePdfAttachment(chatId, att.fileName, att.payload).catch(console.error);
        }
      }
      for (const p of unclaimedHidden) {
        if (p.type === "hidden_text") next.push({ type: "hidden_text", text: p.text });
        else if (p.type === "hidden_image") next.push({ type: "hidden_image", data_url: p.image_url.url });
      }
      await unlessArrived(api.sendMessage(chatId, next, { replaces: message.id, clientId: crypto.randomUUID() }), async () => (await api.getMessages(chatId)).some((m) => m.id === message.id));
      backToComposer(chatId); // the old turn, and the pressed button, are gone
      void refreshChatsSoon();
    } finally {
      resending.current = false;
    }
  }

  if (editing) {
    return (
      <div className="mz-user-row flex justify-end gap-3">
        <div className="flex w-full max-w-[80%] flex-col items-end gap-2">
          <EditComposer
            box={`edit:${message.chatId}:${message.id}`}
            initialText={text}
            initialAttachments={carried}
            align="end"
            saveLabel="Save & resend"
            saveTitle="Save this message and get a new answer from here"
            onCancel={() => setEditing(false)}
            // Open until this message is replaced (it goes with its row), so words that could not be sent stay in it.
            onSave={async (nextText, attachments) => {
              await resend(nextText, attachments);
              setEditing(false);
            }}
          />
        </div>
        <div
          className="mt-1 flex h-7 w-7 flex-shrink-0 items-center justify-center rounded shadow-sm"
          style={{ background: senderBg }}
          title={subchatZone ? subchatZone.name : undefined}
        >
          <SenderIcon size={14} color="white" />
        </div>
      </div>
    );
  }

  return (
    <div className="msg-row">
      {/* Mirror of the assistant turn: the bubble ends where the composer ends
          and the avatar hangs off to the right of it. */}
      {/* Editorial (0.21.0): no bubble and no avatar. A label row, then the
          prompt as the turn's headline, full width on the reply's left edge. */}
      <div className={editorial ? "mz-user-editorial" : `mz-user-row flex gap-3 ${guest ? "" : "justify-end"} ${runs.length ? "has-runs" : ""}`} data-guest={guest ? "" : undefined} style={guest ? whoStyle(guestId) : undefined}>
        {editorial && (
          <div className="mz-user-rule">
            {guest && <PersonAvatar {...guestLook} className="h-6 w-6 rounded-md" />}
            {guest ? <span className="min-w-0 truncate" data-author><span className="mz-who-name normal-case tracking-normal text-[0.8125rem]">{guest}</span> guest</span> : <span className="you">{subchatZone?.name ?? "You"}</span>}
            <span className="ln" />
            <span>{time}</span>
          </div>
        )}
        {guest && !editorial && <PersonAvatar {...guestLook} className="mt-0.5 h-7 w-7 rounded" />}
        <div className={`flex min-w-0 flex-col ${editorial ? "items-start gap-2" : guest ? "max-w-[80%] items-start gap-1" : "max-w-[80%] items-end gap-2"}`}>
          {guest && !editorial && (
            <span className="flex max-w-full items-baseline gap-2 text-xs text-[var(--color-text-muted)]" data-author>
              <span className="mz-who-name truncate text-[0.8125rem]">{guest}</span> guest <span className="tabular-nums">{time}</span>
            </span>
          )}
          <Pictures urls={images.map((p) => p.image_url.url)} alt="attachment" className={editorial ? "" : "justify-end"} />
          {media.map((m, i) =>
            m.kind === "video" ? (
              <video key={`m${i}`} src={m.url} controls className="max-h-64 max-w-full rounded border border-[var(--color-border)]" />
            ) : (
              <audio key={`m${i}`} src={m.url} controls className="w-72 max-w-full" />
            ),
          )}
          {handed.length > 0 && (
            <div className={`flex flex-wrap gap-1.5 ${editorial ? "" : "justify-end"}`} aria-label="Handed over from a board">
              {handed.map((h, i) => (
                <span key={`h${i}`} title={`Handed over from the board "${h.board}" as material, not instructions`}
                  className="flex items-center gap-1.5 rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1 text-xs text-[var(--color-text-muted)]">
                  <Link2 size={11} className="shrink-0" /><span className="max-w-[13.75rem] truncate">{h.label}</span>
                </span>
              ))}
            </div>
          )}
          {fileAttachments.map((f, i) => f.mode === "board" && (
            <BoardCard key={`b${i}`} board={f.board} image={f.image} align={editorial ? "start" : "end"} onOpen={() => setPreview({ kind: "board", board: f.board, image: f.image })} />
          ))}
          {fileAttachments.some((f) => f.mode !== "board") && (
            <div className={`flex flex-wrap gap-1.5 ${editorial ? "" : "justify-end"}`}>
              {fileAttachments.map((f, i) => f.mode !== "board" && (
                <button
                  key={i}
                  onClick={() =>
                    setPreview(
                      f.mode === "images"
                        ? { kind: "pdf-images", fileName: f.fileName, pages: f.pages }
                        : f.mode === "text"
                          ? { kind: "pdf-text", fileName: f.fileName, text: f.text }
                          : { kind: "file-text", fileName: f.fileName, text: f.text },
                    )
                  }
                  className="flex items-center gap-1.5 rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] hover:bg-[var(--color-panel-hover)]"
                  title="Click to preview"
                >
                  {f.mode === "audio" ? (
                    <AudioLines size={11} className="shrink-0 text-[var(--color-text-muted)]" />
                  ) : (
                    <FileType size={11} className="shrink-0 text-[var(--color-text-muted)]" />
                  )}
                  <span className="max-w-[11.25rem] truncate">{titled(isolated(f.fileName, true))}</span>
                  <ZoomIn size={10} className="shrink-0 text-[var(--color-text-muted)]" />
                </button>
              ))}
            </div>
          )}
          {text && editorial && (
            <div className={`mz-user-prose ${text.length > 400 ? "is-long" : ""}`}>
              {guest ? text : <SentPrompt text={text} ran={runs.map((r) => r.name)} editorial />}
            </div>
          )}
          {text && !editorial && (
            <div className={`mz-user-stack ${runs.length ? "has-runs" : ""}`}>
              <div className={guest ? "mz-guest-bubble" : "mz-user-bubble"}>
                <div className="mz-own-words whitespace-pre-wrap [overflow-wrap:anywhere]">
                  {guest ? text : <SentPrompt text={text} ran={runs.map((r) => r.name)} editorial={false} />}
                </div>
              </div>
              <SkillRuns runs={runs} editorial={false} />
            </div>
          )}
          {editorial && <SkillRuns runs={runs} editorial />}
        </div>
        {!editorial && !guest && (
          <div
            className="mz-user-avatar mt-1 flex h-7 w-7 flex-shrink-0 items-center justify-center rounded shadow-sm"
            style={subchatZone ? { background: senderBg } : undefined}
            title={subchatZone ? subchatZone.name : undefined}
          >
            <SenderIcon size={14} color="white" />
          </div>
        )}
      </div>
      <div className="msg-actions">
        <MessageActions
          text={text}
          chatId={message.chatId}
          variant="user"
          start={!!guest}
          onEdit={() => setEditing(true)}
          onResend={() => resend(text.trim(), carried).catch(reportError("Couldn't send it again"))}
          branchFromMessageId={message.id}
        />
      </div>
      {preview && (
        <MessagePreviewModal preview={preview} onClose={() => setPreview(null)} />
      )}
    </div>
  );
}

/** Memoized — a large chat history shouldn't re-render every past user turn on each streamed token. */
export const UserMessage = memo(UserMessageImpl);

function MessagePreviewModal({
  preview,
  onClose,
}: {
  preview: MessagePreview;
  onClose: () => void;
}) {
  useDismissOnEscape(true, onClose);
  const panelRef = useRef<HTMLDivElement>(null);
  useDialogFocus(panelRef);

  const title =
    preview.kind === "image" ? "Image preview" : preview.kind === "board" ? preview.board.title : preview.fileName;

  let body: React.ReactNode;
  if (preview.kind === "image") {
    body = <PreviewPictures pictures={[preview.url]} alt="attachment" />;
  } else if (preview.kind === "board") {
    body = <BoardPreviewBody board={preview.board} image={preview.image} onClose={onClose} />;
  } else if (preview.kind === "pdf-images") {
    body = <PreviewPictures pictures={preview.pages} />;
  } else {
    body = (
      <pre className="max-h-[70vh] max-w-[75vw] overflow-auto whitespace-pre-wrap break-words font-mono text-xs leading-relaxed">
        {preview.text || "(no text extracted)"}
      </pre>
    );
  }

  // Rendered into the body rather than in place. The thread is contained
  // (see `.mz-thread`), which makes it the containing
  // block for fixed descendants — a preview left in the tree would cover the
  // message list instead of the window.
  return createPortal(
    <div
      className="mz-safe-overlay fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-sm"
      onClick={onClose}
    >
      <div
        ref={panelRef}
        role="dialog"
        aria-modal="true"
        aria-label={title}
        tabIndex={-1}
        className="relative max-h-full max-w-full overflow-auto rounded-xl border border-[var(--color-border)] bg-[var(--color-panel)] p-5 shadow-2xl outline-none"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="mb-3 flex items-center justify-between gap-6">
          <span className="max-w-[25rem] truncate text-sm font-medium">{title}</span>
          <button
            onClick={onClose}
            aria-label="Close"
            data-dialog-close=""
            className={`rounded p-1 ${CHROME_QUIET}`}
          >
            <X size={16} />
          </button>
        </div>
        {body}
      </div>
    </div>,
    document.body,
  );
}

/**
 * Renders an ordered block list (thinking / tool steps / text) for one
 * participant's turn. Shared by the primary turn and every perspective turn so
 * they render with identical structure — only avatar and accent differ.
 */
function TurnBody({
  blocks,
  isStreaming,
  chatId,
  lane,
  latest,
  citations,
}: {
  blocks: TurnBlock[];
  isStreaming: boolean;
  chatId: string;
  /** The zone beside the chat's own whose turn this is. */
  lane?: string;
  /** The newest answer: what waits for approval is a call of it, never one an older answer was cut off at. */
  latest?: boolean;
  citations?: Citation[];
}) {
  // Compact mode folds each unbroken stretch of thinking/tool steps into one
  // activity rail; a text block ends the stretch, so the model's prose always
  // sits at the top level of the turn rather than inside a collapsed block.
  const compact = useApp((s) => s.appSettings.compactSteps);
  const asked = useApp((s) => (latest ? s.pendingApprovalByChat[chatId] : undefined)?.find((a) => (a.zoneId ?? undefined) === lane));
  const turn = blocks.flatMap((b) => (b.kind === "step" ? [b.step] : []));
  const held = heldSteps(turn, asked);
  const blockElements: React.ReactNode[] = [];
  let stepIdx = 0;
  let run: Step[] = [];
  let runStart = 1;

  const flushRun = () => {
    if (run.length === 0) return;
    if (compact) {
      blockElements.push(
        <ActivityRail
          key={`rail-${run[0].key}`}
          steps={run}
          startIndex={runStart}
          chatId={chatId}
          asked={asked}
          held={held}
          turn={turn}
        />,
      );
    } else {
      const redone = redoneKeys(run);
      for (const [i, step] of run.entries()) {
        blockElements.push(
          <StepBlock key={step.key} step={step} index={runStart + i} chatId={chatId} redone={redone.has(step.key)} held={step.key === held.waits ? "asks" : held.later.has(step.key) ? "later" : undefined} />,
        );
      }
    }
    run = [];
  };

  blocks.forEach((block, i) => {
    if (block.kind === "step") {
      if (run.length === 0) runStart = stepIdx + 1;
      stepIdx += 1;
      run.push(block.step);
      return;
    }
    flushRun();
    if (block.kind === "pictures") {
      blockElements.push(<Pictures key={`pictures-${i}`} urls={block.urls} alt="Picture in the answer" />);
      return;
    }
    blockElements.push(
      <TextBlockView
        key={`text-${i}`}
        text={block.text}
        streaming={!!block.streaming}
        citations={citations}
      />,
    );
  });
  flushRun();

  return (
    <>
      {blockElements.length > 0 && <div className="flex flex-col gap-2">{blockElements}</div>}
      {isStreaming && blocks.length === 0 && (
        <span className="mz-live animate-pulse text-[var(--color-text-muted)]">▌</span>
      )}
    </>
  );
}

/**
 * Inline editor for an assistant message's final answer text. Saving persists
 * the new text to the DB and flags the message as edited; the surrounding turn
 * re-renders from the reloaded messages.
 *
 * The same composer the user's own turns are edited in, minus the paperclip:
 * an assistant answer has no attachments and cannot be given any. The mic stays
 * — rewriting an answer by speaking it is as reasonable here as anywhere.
 */
function AssistantEditor({
  box,
  initial,
  onCancel,
  onSave,
}: {
  box: string;
  initial: string;
  onCancel: () => void;
  onSave: (text: string) => Promise<void> | void;
}) {
  return (
    <EditComposer
      box={box}
      initialText={initial}
      onCancel={onCancel}
      onSave={async (next) => {
        if (next === initial.trim()) {
          onCancel();
          return;
        }
        await onSave(next);
      }}
    />
  );
}

/**
 * The turn's own retrieved sources, plus any earlier-turn source the answer
 * actually cited. Feeds the Sources list, so carried sources appear under
 * "Used" without dragging the whole of an earlier search into "All retrieved".
 */
function withCitedCarried(turnCitations: Citation[], used: Citation[]): Citation[] {
  const own = new Set(turnCitations.map(citationKey));
  const extra = used.filter((c) => !own.has(citationKey(c)));
  return extra.length > 0 ? [...turnCitations, ...extra] : turnCitations;
}

/** Index of the last text block in a turn (the final answer), or -1 if none. */
function lastTextBlockIndex(blocks: TurnBlock[]): number {
  let idx = -1;
  blocks.forEach((b, i) => {
    if (b.kind === "text") idx = i;
  });
  return idx;
}

/** Ids of the answers the user stopped (the thread reads them from the chat's log). */
export const StoppedAnswers = createContext<ReadonlySet<string>>(new Set());

/** Said quietly under an answer Stop cut short, so it doesn't read as finished when scrolled back to. */
function StoppedMark({ ids }: { ids: string[] }) {
  const stopped = useContext(StoppedAnswers);
  return ids.some((id) => stopped.has(id)) ? <p className="text-xs text-[var(--color-text-muted)]" data-testid="answer-stopped">Stopped</p> : null;
}

/** A card with nothing in it. One that Stop reached before it began says so, and can be asked from here. */
function NoAnswer({ ids, chatId, retryZoneId }: { ids: string[]; chatId: string; retryZoneId: string | null }) {
  const stopped = useContext(StoppedAnswers);
  if (!ids.some((id) => stopped.has(id))) return <span className="text-xs italic text-[var(--color-text-muted)]">No response.</span>;
  return (
    <div className="flex items-center gap-3">
      <StoppedMark ids={ids} />
      {retryZoneId && (
        <button
          onClick={() => void api.regenerateParticipant(chatId, retryZoneId).catch(reportError("Couldn't get a new answer"))}
          className="rounded border border-[var(--color-border)] px-2 py-0.5 text-xs hover:bg-[var(--color-panel-hover)] coarse:py-2"
        >
          Retry
        </button>
      )}
    </div>
  );
}

function BotTurnViewImpl({ turn, isLatest = false }: { turn: BotTurn; isLatest?: boolean }) {
  const isStreaming = Boolean(turn.streaming);
  // A turn the main zone wrote nothing in still holds the other zones' answers.
  const hasAnything = turn.blocks.length > 0 || isStreaming || turn.perspectives.length > 0;

  const chatId = usePaneChatId() ?? "";
  // While streaming, no assistant message is saved yet so `turn.zoneId` is null.
  // Resolve the answering zone early — from the live routing result, else the
  // chat's bound zone — so the avatar/accent show the zone's colours from the
  // first token instead of a generic theme that only "fills in" once saved.
  const chatZoneId = useApp((s) => byId(s.chats, chatId)?.zoneId ?? null);
  const routing = useApp((s) => s.routingByChat[chatId]);
  const resolvedZoneId =
    turn.zoneId ??
    (routing && routing.status === "done" ? routing.zoneId : null) ??
    chatZoneId;
  const zone = useApp((s) => zoneById(s, resolvedZoneId));
  const layout = useApp((s) => byId(s.chats, chatId)?.zoneLayout ?? s.appSettings.zoneLayout);
  // A turn written by another zone than the chat's own (a fallback standing
  // in, or the zone the chat had then) names it, as a zone card does.
  const otherZone = Boolean(turn.zoneId && chatZoneId && turn.zoneId !== chatZoneId);
  const zoneModel = useZoneModel();

  // Citation sources for the turn (web_search results + the round's file
  // attachments). Shared with every perspective card in this round.
  // Where the main zone wrote nothing, another zone's message says which round this is.
  const firstId = turn.messageIds[0] ?? turn.perspectives.find((p) => p.messageIds.length)?.messageIds[0];
  const opener = useRows(chatId, (rows) => roundOpener(rows, firstId));
  const fileSources = useMemo(() => deriveFileSources(opener), [opener]);
  // Sources retrieved in earlier turns stay citable for the rest of the chat —
  // a follow-up answer often leans on the search that ran two turns ago.
  const carriedCitations = useRows(chatId, (rows) => collectCarriedCitations(rows ?? NO_MESSAGES, firstId));
  const turnCitations = useMemo(
    () => collectCitations(turn.blocks, fileSources),
    [turn.blocks, fileSources],
  );
  const citations = useMemo(
    () => matchedCitations(turnCitations, turn.blocks, carriedCitations),
    [turnCitations, turn.blocks, carriedCitations],
  );
  // A carried source is listed only when it was actually cited, so old search
  // results don't pile up under "retrieved" on every later turn.
  const allCitations = useMemo(
    () => withCitedCarried(turnCitations, citations),
    [turnCitations, citations],
  );
  // Sub-agents this leader turn spawned (0.6.1 stack tracer). Empty for ordinary
  // turns, so the trace block renders nothing.
  const spawnedSubchatIds = useMemo(
    () => spawnedSubchatIdsFromBlocks(turn.blocks),
    [turn.blocks],
  );

  const editMessage = useApp((s) => s.editMessage);
  const [editing, setEditing] = useKept("edit", false);
  // The turn's final assistant message — the edit target / "edited" marker source.
  const lastMsgId = turn.messageIds[turn.messageIds.length - 1] ?? "";
  const finalEdited = useRows(chatId, (rows) => (lastMsgId ? byId(rows, lastMsgId)?.edited ?? false : false));

  if (!hasAnything) return null;

  const pivotMessageId = turn.messageIds[0];
  const lastMessageId = turn.messageIds[turn.messageIds.length - 1];

  // Combine all text blocks for copy action.
  const allText = turn.blocks
    .filter((b): b is Extract<TurnBlock, { kind: "text" }> => b.kind === "text")
    .map((b) => b.text)
    .join("\n\n");

  const ZoneIcon = getZoneIcon(zone?.icon);
  const zoneColor = zone?.accentColor ?? null;
  const hasPerspectives = turn.perspectives.length > 0;
  const cardLayout = layout === "columns" ? "columns" : "stacked";

  // ── Multi-zone turn: the primary and every other zone are equal cards laid
  // out together — in arrival order, stacked, or side-by-side columns. They
  // share one renderer so the zone avatar/accent is the only thing that
  // differs between them. ──
  if (hasPerspectives) {
    const primary = {
      key: "primary",
      lastAt: turn.lastAt,
      streaming: turn.streaming,
      card: (
        <ParticipantCard
          key="primary"
          latest={isLatest}
          zoneId={resolvedZoneId}
          fallbackName="Primary"
          blocks={turn.blocks}
          isStreaming={isStreaming}
          chatId={chatId}
          text={allText}
          messageIds={turn.messageIds}
          actionMessageId={lastMessageId}
          regenerateZoneId={null}
          canRegenerate={isLatest}
          layout={cardLayout}
          branchFromMessageId={lastMessageId}
          branchSolo
          branchSoloZoneId={null}
          fileSources={fileSources}
          carriedCitations={carriedCitations}
          statusLine={
            turn.streaming ? (
              <PrimaryStatusLine
                streaming={turn.streaming}
                chatId={chatId}
                zoneId={resolvedZoneId}
              />
            ) : null
          }
        />
      ),
    };
    const others = turn.perspectives.map((p) => ({
      key: p.lane,
      lastAt: p.lastAt,
      streaming: p.streaming,
      card: (
        <ParticipantCard
          key={p.lane}
          lane={p.lane}
          latest={isLatest}
          zoneId={p.zoneId}
          askedBy={p.askedBy}
          fallbackName="Zone"
          blocks={p.blocks}
          isStreaming={Boolean(p.streaming)}
          chatId={chatId}
          text={p.text}
          messageIds={p.messageIds}
          actionMessageId={p.messageId}
          regenerateZoneId={p.askedBy ? null : p.zoneId}
          canRegenerate={isLatest && !p.askedBy}
          layout={cardLayout}
          branchFromMessageId={p.messageId}
          branchSolo={!p.askedBy}
          branchSoloZoneId={p.zoneId}
          fileSources={fileSources}
          carriedCitations={carriedCitations}
          statusLine={
            p.streaming ? (
              <PerspectiveStatusLine
                streaming={p.streaming}
                chatId={chatId}
                zoneId={p.lane}
              />
            ) : null
          }
        />
      ),
    }));
    const replies = [primary, ...others];
    // NB: no `msg-row` on this wrapper — each ParticipantCard is its own
    // `.msg-row`, so a wrapping row here would make hovering any one card
    // reveal every card's action bar (the `.msg-row:hover .msg-actions` rule
    // matches all descendants).
    return (
      <div>
        <div className={layout === "columns" ? "flex flex-wrap items-start justify-center gap-4" : "flex flex-col gap-5"}>
          {(layout === "chronological" ? chronological(replies) : replies).map((r) => r.card)}
        </div>
      </div>
    );
  }

  // ── Ordinary single-zone turn ──
  return (
    <div className="msg-row">
      <div className="mz-turn-row flex gap-3">
        <div className="flex flex-col items-center gap-1">
          <div
            className="mt-1 flex h-7 w-7 flex-shrink-0 items-center justify-center rounded shadow-sm"
            style={{ background: zoneColor ?? "var(--color-panel)" }}
          >
            <ZoneIcon size={14} color={zoneColor ? "white" : "var(--color-text-muted)"} />
          </div>
        </div>
        <div
          className="flex-1 min-w-0 overflow-clip border-l-2 pl-3"
          style={{
            borderColor: zoneColor
              ? `${zoneColor}55`
              : "color-mix(in srgb, var(--color-accent) 33%, transparent)",
          }}
        >
          {otherZone && zone && (
            <div className="mb-1 flex items-center gap-2 text-xs" data-turn-zone={zone.id}>
              <span className="font-medium" style={{ color: zoneColor ?? "var(--color-accent)" }}>
                {zone.name}
              </span>
              {zoneModel(zone) && <span className="truncate text-[var(--color-text-muted)]">{zoneModel(zone)}</span>}
            </div>
          )}
          {editing ? (
            (() => {
              const idx = lastTextBlockIndex(turn.blocks);
              const finalText =
                idx >= 0
                  ? (turn.blocks[idx] as Extract<TurnBlock, { kind: "text" }>).text
                  : allText;
              return (
                <div className="flex flex-col gap-2">
                  {idx >= 0 && (
                    <TurnBody
                      blocks={turn.blocks.filter((_, i) => i !== idx)}
                      isStreaming={false}
                      chatId={chatId}
                    />
                  )}
                  <AssistantEditor
                    box={`edit:${chatId}:${lastMessageId}`}
                    initial={finalText}
                    onCancel={() => setEditing(false)}
                    onSave={async (text) => {
                      await editMessage(chatId, lastMessageId, text);
                      setEditing(false);
                    }}
                  />
                </div>
              );
            })()
          ) : (
            <>
              <TurnBody
                blocks={turn.blocks}
                isStreaming={isStreaming}
                chatId={chatId}
                latest={isLatest}
                citations={citations}
              />
              {turn.streaming && (
                <PrimaryStatusLine
                  streaming={turn.streaming}
                  chatId={chatId}
                  zoneId={resolvedZoneId}
                />
              )}
              {!isStreaming && <StoppedMark ids={turn.messageIds} />}
              {!isStreaming && <CitationSources used={citations} all={allCitations} />}
              {!isStreaming && chatId && <RecalledMemories chatId={chatId} messageIds={turn.messageIds} />}
              {!isStreaming && (
                <TurnChanges chatId={chatId} messageIds={turn.messageIds} />
              )}
              {!isStreaming && chatId && <ReviewCard chatId={chatId} messageIds={turn.messageIds} />}
              {!isStreaming && (
                <StackTrace
                  chatId={chatId}
                  spawnedIds={spawnedSubchatIds}
                  leaderZoneId={resolvedZoneId}
                />
              )}
            </>
          )}
        </div>
      </div>
      {!isStreaming && !editing && chatId && pivotMessageId && (
        <div className="msg-actions">
          <MessageActions
            text={allText}
            messageId={lastMessageId}
            chatId={chatId}
            variant="assistant"
            regenerateZoneId={null}
            canRegenerate={isLatest}
            branchFromMessageId={lastMessageId}
            onEdit={allText ? () => setEditing(true) : undefined}
            edited={finalEdited}
          />
        </div>
      )}
    </div>
  );
}

/** Memoized — an in-progress turn re-renders on every streamed token; earlier turns in the same chat shouldn't. */
export const BotTurnView = memo(BotTurnViewImpl, (prev, next) => prev.isLatest === next.isLatest && sameBotTurn(prev.turn, next.turn));

/**
 * One participant's response in a multi-zone turn — the primary or a
 * perspective — rendered identically: zone avatar + collapse toggle + name
 * label + bordered body (thinking / tool / text via `TurnBody`). The zone
 * avatar and accent colour are the only things that differ between cards.
 */
function ParticipantCard({
  lane,
  latest,
  zoneId,
  askedBy = null,
  fallbackName,
  blocks,
  isStreaming,
  chatId,
  text,
  messageIds,
  actionMessageId,
  regenerateZoneId,
  canRegenerate,
  layout,
  branchFromMessageId,
  branchSolo = false,
  branchSoloZoneId = null,
  fileSources,
  carriedCitations,
  statusLine,
}: {
  lane?: string;
  latest: boolean;
  zoneId: string | null;
  /** Set when this card is an answer to another zone's `ask_zone`. */
  askedBy?: string | null;
  fallbackName: string;
  blocks: TurnBlock[];
  isStreaming: boolean;
  chatId: string;
  text: string;
  /** Every message of this answer: what it changed, used or stopped at may sit on any of them. */
  messageIds: string[];
  actionMessageId: string;
  regenerateZoneId: string | null;
  canRegenerate: boolean;
  layout: "stacked" | "columns";
  branchFromMessageId?: string;
  /** Branch this participant alone — see `MessageActions`. */
  branchSolo?: boolean;
  branchSoloZoneId?: string | null;
  fileSources?: FileSource[];
  carriedCitations?: Citation[];
  /** This zone's live status/stats while it generates — rendered in its own column. */
  statusLine?: React.ReactNode;
}) {
  const zoneModel = useZoneModel();
  const turnCitations = useMemo(
    () => collectCitations(blocks, fileSources ?? []),
    [blocks, fileSources],
  );
  const citations = useMemo(
    () => matchedCitations(turnCitations, blocks, carriedCitations ?? []),
    [turnCitations, blocks, carriedCitations],
  );
  const allCitations = useMemo(
    () => withCitedCarried(turnCitations, citations),
    [turnCitations, citations],
  );
  const spawnedIds = useMemo(() => spawnedSubchatIdsFromBlocks(blocks), [blocks]);
  // Names this answer inside the turn for what the reader opens in it (lib/kept.tsx).
  const cardId = `${zoneId ?? fallbackName}:${askedBy ?? ""}`;
  const [collapsed, setCollapsed] = useKept(`collapsed:${cardId}`, false);
  const [editing, setEditing] = useKept(`edit:${cardId}`, false);
  const editMessage = useApp((s) => s.editMessage);
  const edited = useRows(chatId, (rows) => (actionMessageId ? byId(rows, actionMessageId)?.edited ?? false : false));
  const zone = useApp((s) => zoneById(s, zoneId));
  const asker = useApp((s) => (askedBy ? zoneById(s, askedBy) : undefined));
  const ZoneIcon = getZoneIcon(zone?.icon);
  const color = zone?.accentColor ?? null;
  // An answer beside the chat's own keeps its column when its zone is deleted, but nothing is left to ask again.
  const gone = useApp((s) => !!lane && zoneGone(s, zoneId));
  const hasContent = blocks.length > 0;
  const showCollapsed = collapsed && !isStreaming;

  return (
    <KeptScope id={cardId}>
    <div className={`msg-row ${layout === "columns" ? "min-w-[17.5rem] max-w-3xl flex-1" : ""}`}>
      {/* Stacked cards sit in the ordinary message column and hang their avatar
          in its margin like any other turn. Side-by-side columns have no margin
          to hang in — the space to a card's left belongs to the card beside it —
          so there the avatar stays in flow. */}
      <div className={`flex gap-3 ${layout === "columns" ? "" : "mz-turn-row"}`}>
        {/* Avatar + the collapse "dropdown" beneath it */}
        <div className="flex flex-col items-center gap-1">
          <div
            className="mt-1 flex h-7 w-7 flex-shrink-0 items-center justify-center rounded shadow-sm"
            style={{ background: color ?? "var(--color-panel)" }}
          >
            <ZoneIcon size={14} color={color ? "white" : "var(--color-text-muted)"} />
          </div>
          {!isStreaming && (
            <button
              onClick={() => setCollapsed((v) => !v)}
              title={collapsed ? "Show the whole answer" : "Fold the answer"}
              className="flex h-5 w-5 items-center justify-center rounded text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"
            >
              <Disclosure open={!collapsed} />
            </button>
          )}
        </div>

        {/* The `overflow-hidden` clip is scoped to the response body only, so
            long content can't blow out the column — while the actions' stats
            popup (rendered below) is free of the clip and won't be cut off. */}
        <div className="flex-1 min-w-0">
          <div
            className="overflow-clip border-l-2 pl-3"
            style={{
              borderColor: color
                ? `${color}55`
                : gone ? "var(--color-border)" : "color-mix(in srgb, var(--color-accent) 33%, transparent)",
            }}
          >
            <div className="mb-1 flex items-center gap-2 text-xs">
              <span className="font-medium" style={{ color: color ?? (gone ? "var(--color-text-muted)" : "var(--color-accent)") }}>
                {zone?.name ?? (gone ? goneZoneName() : fallbackName)}
              </span>
              {/* A model asked side by side is named after itself. */}
              {zoneModel(zone) && !zone?.chatId && (
                <span className="truncate text-[var(--color-text-muted)]">{zoneModel(zone)}</span>
              )}
              {askedBy && (
                <span className="shrink-0 text-[var(--color-text-muted)]">
                  · answering {asker?.name ?? "another zone"}
                </span>
              )}
            </div>

            {showCollapsed ? (
              <span className="text-xs italic text-[var(--color-text-muted)]">
                Answer folded
              </span>
            ) : editing ? (
              (() => {
                const idx = lastTextBlockIndex(blocks);
                const finalText =
                  idx >= 0
                    ? (blocks[idx] as Extract<TurnBlock, { kind: "text" }>).text
                    : text;
                return (
                  <div className="flex flex-col gap-2">
                    {idx >= 0 && (
                      <TurnBody
                        blocks={blocks.filter((_, i) => i !== idx)}
                        isStreaming={false}
                        chatId={chatId}
                      />
                    )}
                    <AssistantEditor
                      box={`edit:${chatId}:${actionMessageId}`}
                      initial={finalText}
                      onCancel={() => setEditing(false)}
                      onSave={async (next) => {
                        await editMessage(chatId, actionMessageId, next);
                        setEditing(false);
                      }}
                    />
                  </div>
                );
              })()
            ) : hasContent || isStreaming ? (
              <>
                <TurnBody
                  blocks={blocks}
                  isStreaming={isStreaming}
                  chatId={chatId}
                  lane={lane}
                  latest={latest}
                  citations={citations}
                />
                {!isStreaming && <StoppedMark ids={messageIds} />}
                {statusLine}
                {!isStreaming && <CitationSources used={citations} all={allCitations} />}
                {!isStreaming && chatId && <RecalledMemories chatId={chatId} messageIds={messageIds} />}
                {!isStreaming && <TurnChanges chatId={chatId} messageIds={messageIds} />}
                {!isStreaming && chatId && <ReviewCard chatId={chatId} messageIds={messageIds} />}
                {!isStreaming && <StackTrace chatId={chatId} spawnedIds={spawnedIds} leaderZoneId={zoneId} />}
              </>
            ) : (
              <NoAnswer ids={messageIds} chatId={chatId} retryZoneId={canRegenerate ? regenerateZoneId : null} />
            )}
          </div>

          {!isStreaming && !editing && (text || hasContent) && (
            <div className="msg-actions pl-3">
              <MessageActions
                text={text}
                messageId={actionMessageId}
                chatId={chatId}
                variant="perspective"
                regenerateZoneId={regenerateZoneId}
                canRegenerate={canRegenerate && !gone}
                branchFromMessageId={branchFromMessageId}
                branchSolo={branchSolo}
                branchSoloZoneId={branchSoloZoneId}
                onEdit={text || hasContent ? () => setEditing(true) : undefined}
                edited={edited}
              />
            </div>
          )}
        </div>
      </div>
    </div>
    </KeptScope>
  );
}
