import { useEffect, useRef, useState } from "react";
import { useKept } from "@/lib/kept";
import { useMaker, type Makes } from "@/lib/useMaker";
import { keepInStep } from "@/lib/rebase";
import { ClampText } from "@/components/common/ClampText";
import { MiddlePath } from "@/components/common/MiddlePath";
import { onComputer } from "@/lib/remote/transport";
import { ConfirmDelete } from "@/components/common/ConfirmDelete";
import { Toggle } from "@/components/common/Toggle";
import { Plus, Trash2, RefreshCw, Folder, FolderOpen, Copy, Check, FileUp, FileDown } from "lucide-react";
import { open } from "@tauri-apps/plugin-dialog";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { saveTextFile } from "@/lib/saveFile";
import { fileSlug } from "@/lib/exportText";
import { type SkillSeed, serializeSkill, skillNeeds, parseSkill } from "@/lib/skillFile";
import type { Skill, SkillPack } from "@/lib/types";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { ErrorNote } from "@/components/common/ErrorNote";
import { reportError } from "@/lib/reportError";
import { useAutosave } from "@/lib/useAutosave";

export function SkillsTab() {
  const skills = useApp((s) => s.skills);
  const zones = useApp((s) => s.zones);
  const refreshSkills = useApp((s) => s.refreshSkills);
  const fileRef = useRef<HTMLInputElement>(null);
  const [editing, setEditing] = useState<Skill | null>(null);
  const [creating, setCreating] = useKept<(SkillSeed & { makes?: Makes }) | null>("skill.new", null);

  useEffect(() => { refreshSkills().catch(reportError("Couldn't load skills")); }, [refreshSkills]);

  async function importFile(file: File) {
    const raw = await file.text();
    const fallbackName = file.name.replace(/\.(md|markdown|txt)$/i, "");
    const parsed = parseSkill(raw, fallbackName);
    setEditing(null);
    setCreating(parsed);
  }

  async function toggle(s: Skill) {
    await api.setSkillEnabled(s.id, !s.enabled);
    await refreshSkills();
  }

  const [askDelete, setAskDelete] = useState<Skill | null>(null);
  async function remove(s: Skill) {
    await api.deleteSkill(s.id);
    await refreshSkills();
  }

  // Skills a zone wrote itself and that the user hasn't looked at yet. Sorted to
  // the top so the review queue is the first thing on the page.
  const pendingReview = skills.filter((s) => s.authoredByZoneId && !s.enabled);
  const sortedSkills = [...skills].sort((a, b) => {
    const aPending = a.authoredByZoneId && !a.enabled ? 0 : 1;
    const bPending = b.authoredByZoneId && !b.enabled ? 0 : 1;
    return aPending - bPending || a.name.localeCompare(b.name);
  });
  const zoneName = (id: string) => zones.find((z) => z.id === id)?.name ?? "a zone";

  if (editing || creating) {
    return (
      <SkillEditor
        skill={editing && (skills.find((s) => s.id === editing.id) ?? editing)}
        seed={creating}
        onTyped={(typed) => setCreating((c) => ({ ...c, ...typed }))}
        makes={[creating?.makes, (makes) => setCreating((c) => c && { ...c, makes })]}
        onDone={async () => { setEditing(null); setCreating(null); await refreshSkills(); }}
        onCancel={() => { setEditing(null); setCreating(null); }}
      />
    );
  }

  return (
    <div className="flex flex-col gap-4">
      {askDelete && (
        <ConfirmDelete
          name={askDelete.name}
          detail="Zones and chats that use it lose it. This can't be undone."
          onConfirm={() => { const s = askDelete; setAskDelete(null); void remove(s).catch(reportError("Couldn't delete the skill")); }}
          onCancel={() => setAskDelete(null)}
        />
      )}
      <section data-search="disabled until you enable">
        <h3 className="mb-1 text-sm font-medium">Skills</h3>
        <p className="text-xs text-[var(--color-text-muted)]">Instructions a zone with the <span className="font-mono">Skills</span> tool loads when the description matches.</p>
      </section>

      <div className="flex gap-2">
        <button
          onClick={() => { setEditing(null); setCreating({ name: "", description: "", content: "" }); }}
          className="flex items-center gap-1.5 rounded border border-dashed border-[var(--color-border)] px-3 py-1.5 text-xs transition hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
        >
          <Plus size={12} /> New skill
        </button>
        <button
          onClick={() => fileRef.current?.click()}
          className="flex items-center gap-1.5 rounded border border-[var(--color-border)] px-3 py-1.5 text-xs transition hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
        >
          <FileUp size={12} /> Import .md
        </button>
        <input
          ref={fileRef}
          type="file"
          accept=".md,.markdown,.txt,text/markdown,text/plain"
          className="hidden"
          onChange={(e) => { const f = e.target.files?.[0]; if (f) importFile(f); e.target.value = ""; }}
        />
      </div>

      {/* Self-authored drafts (0.9.2): a zone wrote these itself via `create_skill`.
          They are created disabled and enter no agent's catalog until reviewed, so
          surface them here rather than letting them sit unnoticed in the list. */}
      {pendingReview.length > 0 && (
        <div className="rounded border border-[var(--color-accent)]/40 bg-[var(--color-accent)]/5 p-3 text-xs">
          <div className="font-medium">
            {pendingReview.length === 1
              ? "1 skill written by a zone is waiting for your review"
              : `${pendingReview.length} skills written by zones are waiting for your review`}
          </div>
          <div className="mt-0.5 text-[var(--color-text-muted)]">
            Off until you turn them on below.
          </div>
        </div>
      )}

      {skills.length === 0 ? (
        <div className="rounded border border-dashed border-[var(--color-border)] p-4 text-xs text-[var(--color-text-muted)]">
          No skills yet.
        </div>
      ) : (
        <div className="flex flex-col gap-2">
          {sortedSkills.map((s) => (
            <div
              key={s.id}
              className={`mz-fold rounded border bg-[var(--color-bg)] p-3 ${
                s.authoredByZoneId && !s.enabled
                  ? "border-[var(--color-accent)]/40"
                  : "border-[var(--color-border)]"
              }`}
            >
              <div className="mz-fold-line">
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                    <span className="truncate text-sm font-medium">{s.name}</span>
                    {!s.enabled && (
                      <span className="rounded border border-[var(--color-border)] px-1.5 py-0.5 text-2xs text-[var(--color-text-muted)]">off</span>
                    )}
                    {s.authoredByZoneId && (
                      <span
                        className="rounded border border-[var(--color-accent)]/40 bg-[var(--color-accent)]/10 px-1.5 py-0.5 text-2xs text-[var(--color-accent)]"
                        title={`Written by the ${zoneName(s.authoredByZoneId)} zone on ${new Date(s.createdAt).toLocaleDateString()}. Read it before you turn it on`}
                      >
                        written by {zoneName(s.authoredByZoneId)}
                      </span>
                    )}
                  </div>
                  {s.description && <ClampText text={s.description} className="mt-0.5 text-xs text-[var(--color-text-muted)]" />}
                </div>
                <div className="mz-fold-acts">
                  <span title={s.enabled ? "On. Click to stop agents using it" : "Off. Click to let agents use it"} className="flex"><Toggle checked={s.enabled} onChange={() => toggle(s).catch(reportError("Couldn't change the skill"))} label={`${s.name} enabled`} /></span>
                  <button onClick={() => { setCreating(null); setEditing(s); }} aria-label={`Edit ${s.name}`} className="rounded px-2 py-0.5 text-2xs text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)]">Edit</button>
                  <button onClick={() => setAskDelete(s)} className="rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-danger-ink)]" title="Delete" aria-label={`Delete ${s.name}`}>
                    <Trash2 size={12} />
                  </button>
                </div>
              </div>
            </div>
          ))}
        </div>
      )}

      <SkillPacksSection />
    </div>
  );
}

/**
 * Folder-backed skills (0.9.9). The ecosystem publishes skills as directories —
 * `SKILL.md` plus reference pages and scripts — installed by a CLI rather than
 * pasted in. MultiZone scans for those trees and offers them to agents next to
 * the skills written above; `load_skill` serves the sub-files, so a zone needs
 * no filesystem tools to read one.
 *
 * Read-only by design: the installer owns the tree and its `update` command
 * overwrites it, so an edit made here would vanish on the next update.
 */
function SkillPacksSection() {
  const packs = useApp((s) => s.skillPacks);
  const refreshSkillPacks = useApp((s) => s.refreshSkillPacks);
  const appSettings = useApp((s) => s.appSettings);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const [root, setRoot] = useState("");
  const [copied, setCopied] = useState<string | null>(null);
  const [showHelp, setShowHelp] = useState(false);

  const extraDirs = appSettings.skillPackDirs ?? [];

  useEffect(() => {
    refreshSkillPacks().catch(reportError("Couldn't load skill packs"));
    api.skillPacksRoot().then(setRoot).catch(reportError("Couldn't find the skill packs folder"));
  }, [refreshSkillPacks]);

  async function togglePack(pack: SkillPack) {
    await setAppSettings(({ disabledSkillPacks }) => {
      const others = (disabledSkillPacks ?? []).filter((n) => n.toLowerCase() !== pack.name.toLowerCase());
      return { disabledSkillPacks: pack.enabled ? [...others, pack.name] : others };
    });
    await refreshSkillPacks();
  }

  async function addFolder() {
    const selected = await open({ directory: true, multiple: false });
    if (typeof selected !== "string") return;
    if (extraDirs.some((d) => d === selected)) return;
    await setAppSettings((s) => ({ skillPackDirs: [...(s.skillPackDirs ?? []), selected] }));
    await refreshSkillPacks();
  }

  async function removeFolder(dir: string) {
    await setAppSettings((s) => ({ skillPackDirs: (s.skillPackDirs ?? []).filter((d) => d !== dir) }));
    await refreshSkillPacks();
  }

  function copy(text: string, key: string) {
    navigator.clipboard.writeText(text).then(() => {
      setCopied(key);
      setTimeout(() => setCopied((c) => (c === key ? null : c)), 1500);
    }, reportError("Couldn't copy"));
  }

  // The install line is the whole point of the help panel, so it carries the
  // real path rather than a placeholder the user has to substitute.
  const installTarget = root || "<skills folder>";

  return (
    <section className="mt-2 border-t border-[var(--color-border)] pt-4" data-search="rescan|.claude/skills|.agents/skills|rescan the folders below">
      <div className="mb-1 flex items-center justify-between gap-2">
        <h3 className="text-sm font-medium">Installed skill folders</h3>
        <div className="flex items-center gap-1">
          <button
            onClick={() => refreshSkillPacks().catch(reportError("Couldn't load skill packs"))}
            className="flex items-center gap-1 rounded px-2 py-1 text-2xs text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)]"
            title="Look in the folders below again"
          >
            <RefreshCw size={11} /> Look again
          </button>
          <button
            onClick={() => setShowHelp((v) => !v)}
            className="rounded px-2 py-1 text-2xs text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)]"
          >
            {showHelp ? "Hide setup" : "How to install"}
          </button>
        </div>
      </div>
      <p className="text-xs text-[var(--color-text-muted)]">Installed by other tools. Edit them there.</p>

      {showHelp && (
        <div className="mt-3 rounded border border-[var(--color-border)] bg-[var(--color-panel)] p-3 text-xs">
          <div className="mb-2 text-[var(--color-text-muted)]">
            Install into MultiZone's skills folder, then press Look again. Anything that writes a <span className="font-mono">SKILL.md</span> folder works
            the same way.
          </div>
          <div className="mb-1 font-medium">Impeccable (frontend design)</div>
          <CopyLine
            text={`cd "${installTarget}"\nnpx impeccable install -y --providers=claude --scope=project`}
            copied={copied === "impeccable"}
            onCopy={() => copy(`cd "${installTarget}"\nnpx impeccable install -y --providers=claude --scope=project`, "impeccable")}
          />
          <div className="mb-1 mt-3 font-medium">HyperFrames (video composition)</div>
          <CopyLine
            text={`cd "${installTarget}"\nnpx hyperframes skills install`}
            copied={copied === "hyperframes"}
            onCopy={() => copy(`cd "${installTarget}"\nnpx hyperframes skills install`, "hyperframes")}
          />
          <div className="mt-3 text-[var(--color-text-muted)]">
            They ask which coding tool you use. Pick any: it only names the folder, and MultiZone reads them all.
            Already installed them in a project? Add that folder below instead.
          </div>
          <div className="mt-2 text-[var(--color-text-muted)]">
            Some skills run their own scripts. That needs Node on your computer and a zone with the
            <span className="font-mono"> Terminal</span> or <span className="font-mono">Code execution</span>{" "}
            tool. Without them an agent only gets the instructions.
          </div>
        </div>
      )}

      <div className="mt-3 flex flex-wrap items-center gap-2">
        {root && !api.filesElsewhere() && (
          <button
            onClick={() => api.openPath(root).catch(reportError("Couldn't open the folder"))}
            className="flex items-center gap-1.5 rounded border border-[var(--color-border)] px-3 py-1.5 text-xs transition hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
            title={root}
          >
            <FolderOpen size={12} /> Open skills folder
          </button>
        )}
        {onComputer() && (
<button
          onClick={addFolder}
          className="flex items-center gap-1.5 rounded border border-dashed border-[var(--color-border)] px-3 py-1.5 text-xs transition hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
        >
          <Plus size={12} /> Add folder
        </button>
)}
      </div>

      {extraDirs.length > 0 && (
        <div className="mt-2 flex flex-col gap-1">
          {extraDirs.map((dir) => (
            <div key={dir} className="flex items-center gap-2 text-2xs text-[var(--color-text-muted)]">
              <Folder size={11} className="shrink-0" />
              <MiddlePath path={dir} className="flex-1" />
              <button
                onClick={() => removeFolder(dir).catch(reportError("Couldn't load skill packs"))}
                className="ml-auto shrink-0 rounded p-1 hover:text-[var(--color-danger-ink)]"
                title="Stop looking in this folder"
              >
                <Trash2 size={11} />
              </button>
            </div>
          ))}
        </div>
      )}

      {packs.length === 0 ? (
        <div className="mt-3 rounded border border-dashed border-[var(--color-border)] p-4 text-xs text-[var(--color-text-muted)]">
          No skills found. Install one, or add a folder that has some.
        </div>
      ) : (
        <div className="mt-3 flex flex-col gap-2">
          {packs.map((pack) => (
            <div key={pack.dir} className="mz-fold rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-3">
              <div className="mz-fold-line">
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                    <span className="truncate text-sm font-medium">{pack.name}</span>
                    {pack.fileCount !== null && (
                      <span className="rounded border border-[var(--color-border)] px-1.5 py-0.5 text-2xs text-[var(--color-text-muted)]">
                        {pack.fileCount} {pack.fileCount === 1 ? "file" : "files"}
                      </span>
                    )}
                    {!pack.enabled && (
                      <span className="rounded border border-[var(--color-border)] px-1.5 py-0.5 text-2xs text-[var(--color-text-muted)]">off</span>
                    )}
                  </div>
                  {pack.description && (
                    <ClampText text={pack.description} className="mt-0.5 text-xs text-[var(--color-text-muted)]" />
                  )}
                  <MiddlePath path={pack.dir} className="mt-1 block text-2xs text-[var(--color-text-muted)]" />
                </div>
                <div className="mz-fold-acts">
                  <span title={pack.enabled ? "On. Click to stop agents using it" : "Off. Click to let agents use it"} className="flex"><Toggle checked={pack.enabled} onChange={() => togglePack(pack).catch(reportError("Couldn't load skill packs"))} label={`${pack.name} enabled`} /></span>
                  {!api.filesElsewhere() && <button
                    onClick={() => api.openPath(pack.dir).catch(reportError("Couldn't open the folder"))}
                    className="rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-accent)]"
                    title="Open folder"
                  >
                    <FolderOpen size={12} />
                  </button>}
                </div>
              </div>
            </div>
          ))}
        </div>
      )}
    </section>
  );
}

/** A copyable shell snippet in the skill-folder setup panel. */
function CopyLine({ text, copied, onCopy }: { text: string; copied: boolean; onCopy: () => void }) {
  return (
    <div className="flex items-start gap-2 rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-2">
      <pre className="min-w-0 flex-1 overflow-x-auto whitespace-pre font-mono text-2xs">{text}</pre>
      <button
        onClick={onCopy}
        className="shrink-0 rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-accent)]"
        title="Copy"
      >
        {copied ? <Check size={12} /> : <Copy size={12} />}
      </button>
    </div>
  );
}

function SkillEditor({
  skill,
  seed,
  onTyped,
  makes,
  onDone,
  onCancel,
}: {
  skill: Skill | null;
  seed: SkillSeed | null;
  onTyped: (seed: SkillSeed) => void;
  makes: [Makes | undefined, (m: Makes) => void];
  onDone: () => void;
  onCancel: () => void;
}) {
  const [name, setName] = useState(skill?.name ?? seed?.name ?? "");
  const [description, setDescription] = useState(skill?.description ?? seed?.description ?? "");
  const [content, setContent] = useState(skill?.content ?? seed?.content ?? "");
  const [enabled, setEnabled] = useState(skill?.enabled ?? true);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<unknown>(null);
  const refreshSkills = useApp((s) => s.refreshSkills);
  useEffect(() => { if (!skill) onTyped({ name, description, content }); }, [skill, name, description, content]); // eslint-disable-line react-hooks/exhaustive-deps

  const form = () => ({ name: name.trim(), description: description.trim() || null, content, enabled });
  // A change made elsewhere (an agent, a switch flipped in another window) comes into the form, or the next save undid it.
  const [step] = useState(() => keepInStep<ReturnType<typeof form>>());
  useEffect(() => {
    const now = step.arrived(skill, form);
    if (!now) return;
    setName(now.name);
    setDescription(now.description ?? "");
    setContent(now.content);
    setEnabled(now.enabled);
  }, [skill?.updatedAt]); // eslint-disable-line react-hooks/exhaustive-deps

  const skills = useApp((s) => s.skills);
  const make = useMaker(skill ? null : form, (f, id) => api.upsertSkill({ ...f, id }), makes, skills, onDone);
  const needs = skillNeeds({ name, description, content });
  async function onCreate() {
    if (needs) return;
    setSaving(true);
    try {
      await make();
      onDone();
    } catch (e) {
      setSaveError(e); // e.g. another skill already has this name up to case
    } finally { setSaving(false); }
  }

  // An existing skill saves itself: this is a page of prose you scroll, and a
  // Save button at the bottom of one is a Save button you leave without pressing.
  useAutosave(skill?.id, skill?.id && name.trim() ? async () => {
    try {
      if (await step.save(skill.id, form(), (p, at) => { setSaving(true); return api.upsertSkill({ id: skill.id, ...p }, at); }, async () => (await api.listSkills()).find((s) => s.id === skill.id))) await refreshSkills();
      setSaveError(null);
    } catch (e) {
      setSaveError(e);
      throw e;
    } finally { setSaving(false); }
  } : null, [name, description, content, enabled]);

  async function onExport() {
    const slug = fileSlug(name, "skill");
    // Emit name/description as YAML frontmatter so a skill exported here
    // round-trips intact through importFile() on another machine — previously
    // only `content` was written and the description was lost on import.
    await saveTextFile(`${slug}.md`, serializeSkill(name, description, content), [
      { name: "Markdown", extensions: ["md"] },
    ]).catch(reportError("Couldn't export the skill"));
  }

  return (
    <div className="flex flex-col gap-3">
      <div className="flex items-center justify-between">
        <h3 className="text-sm font-medium">{skill ? "Edit skill" : "New skill"}</h3>
        <button onClick={onCancel} className="text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)]">← Back</button>
      </div>

      <label className="block">
        <div className="mb-1 text-xs text-[var(--color-text-muted)]">Name</div>
        <input autoFocus={!skill} value={name} onChange={(e) => setName(e.target.value)} onBlur={() => { if (skill && !name.trim()) setName(skill.name); }} className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-3 py-2 text-sm outline-none focus:border-[var(--color-accent)]" placeholder="e.g. release-notes" />
      </label>

      <label className="block">
        <div className="mb-1 text-xs text-[var(--color-text-muted)]">
          Description <span className="ml-1 opacity-60">(when an agent should use it)</span>
        </div>
        <textarea value={description} onChange={(e) => setDescription(e.target.value)} rows={2} className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-3 py-2 text-sm outline-none focus:border-[var(--color-accent)]" placeholder="Use when the user asks for release notes or a changelog…" />
      </label>

      <label className="block">
        <div className="mb-1 text-xs text-[var(--color-text-muted)]">Instructions <span className="ml-1 opacity-60">(Markdown; the agent reads this when it uses the skill)</span></div>
        <textarea value={content} onChange={(e) => setContent(e.target.value)} rows={14} className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-3 py-2 font-mono text-xs outline-none focus:border-[var(--color-accent)]" />
      </label>

      <label className="flex cursor-pointer items-center gap-2 text-sm">
        <Toggle checked={enabled} onChange={() => setEnabled((v) => !v)} />
        <span>On: agents can use it</span>
      </label>

      <div className="flex items-center justify-end gap-2 border-t border-[var(--color-border)] pt-3">
        {skill && (
          <button onClick={onExport} className="mr-auto flex items-center gap-1 rounded border border-[var(--color-border)] px-3 py-1.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]">
            <FileDown size={12} /> Export
          </button>
        )}
        {skill ? (
          <>
            {!name.trim() ? (
              // Autosave skips a blank name, so say so rather than claim it saved.
              <span className="text-2xs text-[var(--color-danger-ink)]">Not saved: a skill needs a name</span>
            ) : saveError ? (
              <ErrorNote error={saveError} context="Not saved" className="text-2xs text-[var(--color-danger-ink)]" />
            ) : (
              <span className="text-2xs text-[var(--color-text-muted)]">
                {saving ? "Saving…" : "Changes save as you make them"}
              </span>
            )}
            <button onClick={onDone} className="rounded px-3 py-1.5 text-xs text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)]">Done</button>
          </>
        ) : (
          <>
            {saveError ? <ErrorNote error={saveError} context="Not created" className="text-2xs text-[var(--color-danger-ink)]" />
              : needs && <span role="status" className="text-2xs text-[var(--color-text-muted)]">{needs}</span>}
            <button onClick={onCancel} className="rounded px-3 py-1.5 text-xs text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)]">Cancel</button>
            <button onClick={onCreate} disabled={saving || !!needs} className={`rounded px-3 py-1.5 text-xs ${PRIMARY_ACTION}`}>
              Create skill
            </button>
          </>
        )}
      </div>
    </div>
  );
}

// ─── MCP (Model Context Protocol) ───────────────────────────────────────────────
