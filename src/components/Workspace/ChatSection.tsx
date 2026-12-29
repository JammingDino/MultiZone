import { liveProjects } from "@/lib/archive";
import { useRef, useState } from "react";
import {
  ChevronDown,
  Database,
  Eye,
  FileText,
  FileType,
  Folder,
  FolderX,
  History,
  Loader2,
  Plus,
  SplitSquareHorizontal,
  Tag as TagIcon,
  X,
  Zap,
} from "lucide-react";
import { useApp } from "@/store/app";
import { byId } from "@/lib/byId";
import { getZoneIcon } from "@/lib/zoneIcons";
import { Popover } from "@/components/common/Popover";
import { useChatExport } from "@/lib/useChatExport";
import { useZoneById } from "@/lib/zoneById";
import { reportError } from "@/lib/reportError";
import * as api from "@/lib/tauri";
import type { Zone } from "@/lib/types";

const EMPTY: never[] = [];

/**
 * What the chat *is* — its project, tags and the zones that answer — and what can be
 * done with it as a document (0.17.9).
 *
 * These were the header: a folder chip that opened a second bar of project
 * and tag controls, a "Perspectives" button with a popover, a `…` menu for
 * replay and export. Eight controls in a row that scrolled sideways on a
 * laptop, each one a popover away from doing anything. None of them is
 * something you glance at mid-conversation; they are things you set once and
 * then leave, which is what a panel section is for. The header keeps the two
 * things that are read constantly — the context ring and the zone answering.
 */
export function ChatSection({ chatId }: { chatId: string }) {
  const chat = useApp((s) => byId(s.chats, chatId) ?? null);
  const projects = useApp((s) => s.projects);
  const allTags = useApp((s) => s.tags);
  const zones = useApp((s) => s.zones), zoneOf = useZoneById();
  const refreshZones = useApp((s) => s.refreshZones);
  const chatTags = useApp((s) => s.tagsByChat[chatId] ?? EMPTY);
  const perspectiveZones = useApp((s) => s.chatZonesByChat[chatId] ?? EMPTY);
  const globalMode = useApp((s) => s.appSettings.perspectiveMode);

  const setChatProject = useApp((s) => s.setChatProject);
  const toggleProjectContext = useApp((s) => s.toggleProjectContext);
  const toggleKnowledge = useApp((s) => s.toggleKnowledge);
  const addChatTag = useApp((s) => s.addChatTag);
  const removeChatTag = useApp((s) => s.removeChatTag);
  const toggleChatTagContext = useApp((s) => s.toggleChatTagContext);
  const unsaved = reportError("Your change wasn't saved");
  const addPerspectiveZone = useApp((s) => s.addPerspectiveZone);
  const removePerspectiveZone = useApp((s) => s.removePerspectiveZone);
  const setChatPerspectiveMode = useApp((s) => s.setChatPerspectiveMode);
  const openZoneEditor = useApp((s) => s.openZoneEditor);
  const openReplay = useApp((s) => s.openReplay);
  const { busy, exportAs } = useChatExport(chatId);

  const [projectOpen, setProjectOpen] = useState(false);
  const [tagOpen, setTagOpen] = useState(false);
  const [zoneOpen, setZoneOpen] = useState(false);
  const [showInjected, setShowInjected] = useState(false);
  const projectRef = useRef<HTMLButtonElement>(null);
  const tagRef = useRef<HTMLButtonElement>(null);
  const zoneRef = useRef<HTMLButtonElement>(null);

  if (!chat) return null;

  const project = projects.find((p) => p.id === chat.projectId) ?? null;
  const ProjectIcon = project ? getZoneIcon(project.icon) : Folder;
  const projectColor = project?.accentColor ?? "var(--color-accent)";
  const projectHasSnippet = !!project?.contextSnippet?.trim();
  const projectIndexed = !!project?.kbIndexedAt;
  const unassignedTags = allTags.filter((t) => !chatTags.some((ct) => ct.tagId === t.id));
  const perspIds = new Set(perspectiveZones.map((z) => z.zoneId));
  const addableZones = zones.filter((z) => z.id !== chat.zoneId && !perspIds.has(z.id));
  const mode = chat.perspectiveMode;
  // Models asked side by side: theirs are zones only this chat has, until kept.
  const chatOnly = [chat.zoneId, ...perspectiveZones.map((z) => z.zoneId)].map(zoneOf).filter((z): z is Zone => !!z?.chatId);

  // Everything being prepended to the system prompt for this chat.
  const injected: { label: string; color: string; text: string }[] = [];
  if (chat.projectContextEnabled && project?.contextSnippet?.trim()) {
    injected.push({ label: project.name, color: projectColor, text: project.contextSnippet.trim() });
  }
  for (const ct of chatTags) {
    if (ct.contextEnabled && ct.contextSnippet?.trim()) {
      injected.push({ label: ct.name, color: ct.color ?? "var(--color-accent)", text: ct.contextSnippet.trim() });
    }
  }

  return (
    <div className="flex flex-col gap-3 text-xs">
      {/* ── Project ───────────────────────────────────────────────────── */}
      <div>
        <Label>Project</Label>
        <div className="flex flex-wrap items-center gap-1.5">
          <button
            ref={projectRef}
            onClick={() => setProjectOpen((v) => !v)}
            title="Set the project this chat belongs to"
            className="flex max-w-full items-center gap-1.5 rounded-full border border-[var(--color-border)] py-0.5 coarse:min-h-11 pl-0.5 pr-2 text-[var(--color-text)] hover:border-[var(--color-accent)]"
          >
            <span className="flex h-4 w-4 shrink-0 items-center justify-center rounded-full" style={{ background: project ? projectColor : "var(--color-border)" }}>
              <ProjectIcon size={10} color="white" />
            </span>
            <span className="truncate">{project ? project.name : "No project"}</span>
            <ChevronDown size={11} className="shrink-0 text-[var(--color-text-muted)]" />
          </button>
          <Popover
            open={projectOpen}
            onClose={() => setProjectOpen(false)}
            anchorRef={projectRef}
            zIndex={50}
            className="min-w-[11.25rem] rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] py-1 shadow-lg"
          >
            <div>
              <MenuItem
                onClick={() => { void setChatProject(chatId, null).catch(unsaved); setProjectOpen(false); }}
                active={!project}
              >
                <FolderX size={12} /> No project
              </MenuItem>
              <div className="my-1 border-t border-[var(--color-border)]" />
              {projects.length === 0 && (
                <div className="px-3 py-1.5 text-xs text-[var(--color-text-muted)]">No projects yet.</div>
              )}
              {liveProjects(projects).map((p) => {
                const Icon = getZoneIcon(p.icon);
                return (
                  <MenuItem
                    key={p.id}
                    onClick={() => { void setChatProject(chatId, p.id).catch(unsaved); setProjectOpen(false); }}
                    active={p.id === chat.projectId}
                  >
                    <span className="flex h-4 w-4 shrink-0 items-center justify-center rounded" style={{ background: p.accentColor ?? "var(--color-accent)" }}>
                      <Icon size={10} color="white" />
                    </span>
                    {p.name}
                  </MenuItem>
                );
              })}
            </div>
          </Popover>

          {project && (
            <>
              <Toggle
                on={chat.projectContextEnabled}
                color={projectColor}
                icon={<Zap size={9} />}
                label="About the project"
                onClick={() => void toggleProjectContext(chatId, !chat.projectContextEnabled).catch(unsaved)}
                title={
                  !projectHasSnippet
                    ? "Nothing is written about this project yet. Write it in Projects → New chats."
                    : chat.projectContextEnabled
                      ? "On: this chat knows what you wrote about the project."
                      : "Off: this chat isn't told what you wrote about the project."
                }
              />
              {projectIndexed && (
                <Toggle
                  on={chat.knowledgeEnabled}
                  color={projectColor}
                  icon={<Database size={9} />}
                  label="Knowledge"
                  onClick={() => void toggleKnowledge(chatId, !chat.knowledgeEnabled).catch(unsaved)}
                  title={
                    chat.knowledgeEnabled
                      ? "On: this chat can search the project's files."
                      : "Off. Click to let this chat search the project's files."
                  }
                />
              )}
            </>
          )}
        </div>
        {project && chat.projectContextEnabled && !projectHasSnippet && (
          <p className="mt-1 text-2xs italic text-[var(--color-text-muted)]">Nothing written about the project yet</p>
        )}
      </div>

      {/* ── Tags ──────────────────────────────────────────────────────── */}
      <div>
        <Label>Tags</Label>
        <div className="flex flex-wrap items-center gap-1.5">
          {chatTags.map((ct) => (
            <div
              key={ct.tagId}
              className="group flex items-center gap-1 rounded-full border py-0.5 pl-2 pr-1 transition coarse:py-0 coarse:pl-3 coarse:pr-0"
              style={
                ct.contextEnabled
                  ? { background: ct.color ?? "var(--color-accent)", borderColor: "transparent", color: "white" }
                  : { borderColor: ct.color ?? "var(--color-border)" }
              }
            >
              <button
                onClick={() => void toggleChatTagContext(chatId, ct.tagId, !ct.contextEnabled).catch(unsaved)}
                title={ct.contextEnabled ? "On: its note goes to the model. Click to turn off" : "Off. Click to send its note to the model"}
                className="flex items-center gap-1 coarse:min-h-11"
              >
                <span className="h-2 w-2 rounded-full" style={{ background: ct.contextEnabled ? "white" : (ct.color ?? "var(--color-text-muted)") }} />
                {ct.name}
              </button>
              <button
                onClick={() => void removeChatTag(chatId, ct.tagId).catch(unsaved)}
                className="rounded-full p-0.5 opacity-50 hover:opacity-100 coarse:flex coarse:h-11 coarse:w-9 coarse:items-center coarse:justify-center"
                title="Remove tag"
              >
                <X size={9} />
              </button>
            </div>
          ))}
          {unassignedTags.length > 0 ? (
            <>
              <button
                ref={tagRef}
                onClick={() => setTagOpen((v) => !v)}
                className="flex items-center gap-1 rounded-full border border-dashed border-[var(--color-border)] px-2 py-0.5 coarse:min-h-11 text-[var(--color-text-muted)] hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
              >
                <TagIcon size={10} /> Add
              </button>
              <Popover
                open={tagOpen}
                onClose={() => setTagOpen(false)}
                anchorRef={tagRef}
                zIndex={50}
                className="min-w-[10rem] rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] py-1 shadow-lg"
              >
                <div>
                  {unassignedTags.map((t) => (
                    <MenuItem key={t.id} onClick={() => { void addChatTag(chatId, t.id).catch(unsaved); setTagOpen(false); }}>
                      <span className="h-2.5 w-2.5 shrink-0 rounded-full" style={{ background: t.color ?? "var(--color-text-muted)" }} />
                      {t.name}
                    </MenuItem>
                  ))}
                </div>
              </Popover>
            </>
          ) : allTags.length === 0 ? (
            <span className="text-2xs italic text-[var(--color-text-muted)]">
              No tags yet. Make them in Projects.
            </span>
          ) : null}
        </div>
        {injected.length > 0 && (
          <div className="mt-1.5">
            <button
              onClick={() => setShowInjected((v) => !v)}
              className="flex items-center gap-1 text-2xs text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
              title="Show the notes the model gets"
            >
              <Eye size={10} />
              {showInjected ? "Hide" : "Show"} what these tell the model ({injected.length})
            </button>
            {showInjected && (
              <div className="mt-1.5 flex flex-col gap-1.5">
                {injected.map((item, i) => (
                  <div key={i} className="rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-2">
                    <div className="mb-1 flex items-center gap-1.5 text-2xs font-medium" style={{ color: item.color }}>
                      <span className="h-2 w-2 shrink-0 rounded-full" style={{ background: item.color }} />
                      {item.label}
                    </div>
                    <div className="max-h-40 overflow-auto whitespace-pre-wrap break-words font-mono text-2xs leading-relaxed text-[var(--color-text-muted)]">
                      {item.text}
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
        )}
      </div>

      {/* ── Side by side ──────────────────────────────────────────────── */}
      <div>
        <Label
          right={
            perspectiveZones.length > 0 && (
              <div className="flex overflow-hidden rounded border border-[var(--color-border)] text-2xs">
                {(
                  [
                    { value: null, label: `Default (${globalMode === "sequential" ? "one at a time" : "all at once"})` },
                    { value: "parallel", label: "All at once" },
                    { value: "sequential", label: "One at a time" },
                  ] as { value: "sequential" | "parallel" | null; label: string }[]
                ).map((opt) => (
                  <button
                    key={String(opt.value)}
                    onClick={() => void setChatPerspectiveMode(chatId, opt.value)}
                    aria-pressed={mode === opt.value}
                    className={`px-1.5 py-0.5 coarse:min-h-11 ${
                      mode === opt.value
                        ? "bg-[var(--color-accent-fill)] text-[var(--color-on-accent)]"
                        : "text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)]"
                    }`}
                  >
                    {opt.label}
                  </button>
                ))}
              </div>
            )
          }
        >
          Side by side
        </Label>
        <div className="flex flex-wrap items-center gap-1.5">
          {perspectiveZones.map((pz) => {
            const zone = zoneOf(pz.zoneId);
            return <ZoneChip key={pz.zoneId} zone={zone} fallback={pz.zoneId} onOpen={() => zone && openZoneEditor(zone.id)} onRemove={() => void removePerspectiveZone(chatId, pz.zoneId).catch(reportError("Couldn't take that zone out"))} />;
          })}
          {addableZones.length > 0 && (
            <>
              <button
                ref={zoneRef}
                onClick={() => setZoneOpen((v) => !v)}
                title="Add a zone that answers side by side with this chat's own"
                className="flex items-center gap-1 rounded-full border border-dashed border-[var(--color-border)] px-2 py-0.5 coarse:min-h-11 text-[var(--color-text-muted)] hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
              >
                <SplitSquareHorizontal size={10} /> Add
              </button>
              <Popover
                open={zoneOpen}
                onClose={() => setZoneOpen(false)}
                anchorRef={zoneRef}
                zIndex={50}
                className="min-w-[12.5rem] rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] py-1 shadow-lg"
              >
                <div>
                  {addableZones.map((z) => (
                    <MenuItem key={z.id} onClick={() => { void addPerspectiveZone(chatId, z.id); setZoneOpen(false); }}>
                      <span className="h-2 w-2 shrink-0 rounded-full" style={{ background: z.accentColor ?? "var(--color-accent)" }} />
                      <span className="flex-1 truncate">{z.name}</span>
                      <Plus size={11} className="shrink-0 text-[var(--color-text-muted)]" />
                    </MenuItem>
                  ))}
                </div>
              </Popover>
            </>
          )}
          {perspectiveZones.length === 0 && (
            <span className="text-2xs text-[var(--color-text-muted)]">
              Add a zone to get a second answer to every message.
            </span>
          )}
        </div>
        {chatOnly.length > 0 && (
          <div className="mt-2 flex flex-wrap items-center gap-1.5">
            <span className="basis-full text-2xs text-[var(--color-text-muted)]">
              {chatOnly.length === 1 ? "This model is" : "These models are"} only in this chat. Keep one to use it anywhere, with its own instructions and tools.
            </span>
            {chatOnly.map((z) => (
              <ActionButton key={z.id} title={`Add ${z.name} to your zones`} onClick={() => void api.keepZone(z.id).then(refreshZones, reportError("Couldn't keep it"))}>
                Keep {z.name}
              </ActionButton>
            ))}
          </div>
        )}
      </div>

      {/* ── Document actions ──────────────────────────────────────────── */}
      <div>
        <Label>This chat</Label>
        <div className="flex flex-wrap gap-1.5">
          <ActionButton onClick={() => openReplay(chatId)} title="Every tool call, approval and plan decision">
            <History size={12} /> Replay
          </ActionButton>
          <ActionButton onClick={() => void exportAs("md")} disabled={!!busy} title="Save the conversation as a Markdown file">
            {busy === "md" ? <Loader2 size={12} className="animate-spin" /> : <FileText size={12} />} Markdown
          </ActionButton>
          <ActionButton onClick={() => void exportAs("pdf")} disabled={!!busy} title="Save the conversation as a PDF">
            {busy === "pdf" ? <Loader2 size={12} className="animate-spin" /> : <FileType size={12} />} PDF
          </ActionButton>
        </div>
      </div>
    </div>
  );
}

function Label({ children, right }: { children: React.ReactNode; right?: React.ReactNode }) {
  return (
    <div className="mb-1 flex items-center gap-2">
      <span className="text-2xs font-medium text-[var(--color-text-muted)]">{children}</span>
      {right && <span className="ml-auto">{right}</span>}
    </div>
  );
}

function MenuItem({ onClick, active, children }: { onClick: () => void; active?: boolean; children: React.ReactNode }) {
  return (
    <button
      onClick={onClick}
      aria-current={active || undefined}
      className={`flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)] ${
        active ? "text-[var(--color-accent)]" : ""
      }`}
    >
      {children}
    </button>
  );
}

function Toggle({
  on,
  color,
  icon,
  label,
  title,
  onClick,
}: {
  on: boolean;
  color: string;
  icon: React.ReactNode;
  label: string;
  title: string;
  onClick: () => void;
}) {
  return (
    <button
      onClick={onClick}
      title={title}
      aria-pressed={on}
      className={`flex items-center gap-1 rounded-full border px-2 py-0.5 coarse:min-h-11 transition ${
        on ? "border-transparent text-white" : "border-[var(--color-border)] text-[var(--color-text-muted)] hover:border-[var(--color-accent)]"
      }`}
      style={on ? { background: color } : undefined}
    >
      {icon}
      {label} {on ? "on" : "off"}
    </button>
  );
}

function ZoneChip({ zone, fallback, onOpen, onRemove }: { zone: Zone | undefined; fallback: string; onOpen: () => void; onRemove: () => void }) {
  const Icon = getZoneIcon(zone?.icon);
  const color = zone?.accentColor ?? "var(--color-accent)";
  return (
    <div className="group flex items-center gap-1 rounded-full border border-[var(--color-border)] py-0.5 pl-0.5 pr-1 coarse:py-0 coarse:pl-2 coarse:pr-0">
      <button onClick={onOpen} title={`${zone?.name ?? fallback}: open this zone`} className="flex items-center gap-1.5 text-[var(--color-text)] coarse:min-h-11">
        <span className="flex h-4 w-4 shrink-0 items-center justify-center rounded-full" style={{ background: color }}>
          <Icon size={10} color="white" />
        </span>
        <span className="max-w-[7.5rem] truncate">{zone?.name ?? fallback}</span>
      </button>
      <button onClick={onRemove} className="rounded-full p-0.5 text-[var(--color-text-muted)] hover:text-[var(--color-danger-ink)] coarse:flex coarse:h-11 coarse:w-9 coarse:items-center coarse:justify-center" title="Remove zone">
        <X size={9} />
      </button>
    </div>
  );
}

function ActionButton({ onClick, disabled, title, children }: { onClick: () => void; disabled?: boolean; title: string; children: React.ReactNode }) {
  return (
    <button
      onClick={onClick}
      disabled={disabled}
      title={title}
      className="flex items-center gap-1.5 rounded border border-[var(--color-border)] px-2 py-1 coarse:min-h-11 text-[var(--color-text-muted)] hover:border-[var(--color-accent)] hover:text-[var(--color-text)] disabled:opacity-50"
    >
      {children}
    </button>
  );
}
