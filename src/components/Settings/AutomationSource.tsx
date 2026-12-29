// What sets an automation off, as fields: in Settings → Automations and on the step it opens as on a board (Board/flow).
import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import * as api from "@/lib/tauri";
import { reportError } from "@/lib/reportError";
import { onComputer } from "@/lib/remote/transport";
import { phoneStandalone } from "@/lib/remote/phone";
import { rawError } from "@/lib/errors";
import { keyInTheOpen } from "@/lib/calendarLink";
import { IS_MAC } from "@/lib/shortcuts";
import { ToggleRow } from "@/components/common/Toggle";
import { DAYS, inAnHour } from "@/lib/automationRows";
import type { Trigger, TriggerInput, TriggerKind } from "@/lib/types";
import { TypedInput } from "@/components/common/Typed";
import { Field, NumberInput, SettingSelect } from "./controls";
import { ProblemNote } from "./ProblemNote";

export const INPUT = "w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1.5 text-sm outline-none coarse:min-h-11 focus:border-[var(--color-accent)]";
/** Beside a select: as tall as it. */
const BESIDE = INPUT.replace("py-1.5", "py-2");
export const BTN = "flex items-center gap-1.5 rounded border border-[var(--color-border)] px-3 py-1.5 text-sm transition hover:border-[var(--color-accent)] disabled:opacity-50 coarse:min-h-11";

/** `datetime-local` wants local wall-clock time without a zone. */
const toLocalInput = (ms: number) => new Date(ms - new Date(ms).getTimezoneOffset() * 60_000).toISOString().slice(0, 16);

/** What a new automation of each kind starts with. */
export const blankConfig = (kind: TriggerKind): Record<string, any> =>
  kind === "folder" ? { path: "", globs: ["*"], events: ["created"], debounceMs: 2000 }
  : kind === "schedule" ? { repeat: "daily", timeOfDay: "09:00", intervalMinutes: 60, weekdays: [1, 2, 3, 4, 5] }
  : kind === "imap" ? { host: "", port: 993, tls: true, username: "", folder: "INBOX", from: "", subject: "", pollMinutes: 5 }
  : kind === "gmail" ? { query: "", pollMinutes: 5 }
  : kind === "github" ? { repo: "", event: "issue", label: "", word: "", pollMinutes: 5 }
  : kind === "calendar" ? { mode: "soon", minutesBefore: 15, calendarId: "primary", icsUrl: "", pollMinutes: 5 }
  : { public: false };

/** The address a webhook is reached at: the API's, from Settings → API. */
export function hookUrl(t: Trigger, s: { apiPort?: number; apiLan?: boolean; apiBindAddress?: string; apiEnabled?: boolean }): string {
  const host = s.apiLan && s.apiBindAddress ? s.apiBindAddress : "127.0.0.1";
  return `http://${host}:${s.apiPort ?? 8765}${t.hookPath ?? ""}`;
}

/** Sign in for real before saving, and say what happened. */
function CheckSignIn({ check }: { check: Parameters<typeof api.checkConnection>[0] | null }) {
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<{ ok?: string; bad?: string } | null>(null);
  const key = JSON.stringify(check);
  useEffect(() => setResult(null), [key]);
  return (
    <div className="mb-2">
      <button type="button" className={BTN} disabled={!check || busy} onClick={async () => {
        setBusy(true);
        setResult(await api.checkConnection(check!).then((ok) => ({ ok }), (e) => ({ bad: rawError(e) })));
        setBusy(false);
      }}>{busy ? "Checking…" : "Check sign-in"}</button>
      {result?.ok && <p role="status" className="mt-1.5 text-xs text-green-500">{result.ok}</p>}
      {result?.bad && <ProblemNote raw={result.bad} />}
    </div>
  );
}

/** `repeats`: a clock that has to go on (a goal's check-ins), so not one that runs once. */
export function SourceFields({ draft, set, setConfig, repeats }: { repeats?: boolean; draft: Pick<TriggerInput, "id" | "kind" | "config" | "password" | "newToken">; set: (patch: Pick<TriggerInput, "password" | "newToken">) => void; setConfig: (patch: Record<string, any>) => void }) {
  return (
    <>
      {draft.kind === "folder" && (
        <>
          <Field label="Folder">
            <div className="flex gap-2">
              {/* Grows, so a long path is seen whole. */}
              <textarea aria-label="Folder" rows={1} spellCheck={false} className={`${INPUT} resize-none break-all [field-sizing:content] coarse:py-2.5`} value={draft.config.path ?? ""} onChange={(e) => setConfig({ path: e.target.value.replace(/[\r\n]+/g, "") })} placeholder={IS_MAC ? "/Users/me/Scans" : "C:\\Users\\me\\Scans"} />
              {/* A phone or another computer has no picker for this one's folders. */}
              {onComputer() && !phoneStandalone() && (
                <button type="button" className={`${BTN} shrink-0 self-start`} onClick={() => { open({ directory: true, multiple: false }).then((p) => { if (typeof p === "string") setConfig({ path: p }); }).catch(reportError("Couldn't open the folder picker")); }}>Choose…</button>
              )}
            </div>
          </Field>
          <Field label="Which files (separate with commas)">
            <TypedInput className={INPUT} value={(draft.config.globs ?? []).join(", ")} onSave={(text) => setConfig({ globs: text.split(",").map((g) => g.trim()).filter(Boolean) })} placeholder="*.pdf, *.png" />
          </Field>
          <Field label="Look for">
            <SettingSelect value={(draft.config.events ?? []).join(",")} onChange={(v) => setConfig({ events: v.split(",") })}>
              <option value="created">A new file</option>
              <option value="changed">A changed file</option>
              <option value="created,changed">New or changed</option>
            </SettingSelect>
          </Field>
          <Field label="Wait until the file stops changing (seconds)">
            <NumberInput min={0.2} step="any" className={INPUT} value={(draft.config.debounceMs ?? 2000) / 1000} onCommit={(s) => setConfig({ debounceMs: Math.round(s * 1000) })} />
          </Field>
          <ToggleRow label="Include subfolders" checked={!!draft.config.recursive} onChange={(v) => setConfig({ recursive: v })} />
        </>
      )}
      {draft.kind === "webhook" && (
        <>
          <p className="mb-2 text-xs text-[var(--color-text-muted)]">After saving, have the other app send a POST request to its address. Needs Settings → API on.</p>
          <ToggleRow
            label="Public link"
            description="Off: only your computer, your network and Tailscale. On: anyone with the address (it holds a secret token)."
            checked={!!draft.config.public}
            onChange={(v) => setConfig({ public: v })}
          />
          {draft.id && <ToggleRow label="Make a new address (the old one stops)" checked={!!draft.newToken} onChange={(v) => set({ newToken: v })} />}
        </>
      )}
      {draft.kind === "schedule" && (
        <>
          <div className="grid grid-cols-2 gap-x-2 narrow:grid-cols-1">
            <Field label="How often">
              {/* What the other ways to repeat need is filled in as one is picked, never before: a changed clock starts again. */}
              <SettingSelect value={draft.config.repeat} onChange={(repeat) => setConfig({ ...blankConfig("schedule"), ...draft.config, repeat, ...(repeat === "once" && !(draft.config.runAt > Date.now()) && { runAt: inAnHour() }) })}>
                <option value="daily">Every day</option>
                <option value="weekly">On certain days</option>
                <option value="interval">Every so many minutes</option>
                {!repeats && <option value="once">Once</option>}
              </SettingSelect>
            </Field>
            {draft.config.repeat === "interval" ? (
              <>
                <Field label="Minutes between">
                  <NumberInput min={1} max={5_256_000} className={BESIDE} value={draft.config.intervalMinutes ?? 60} onCommit={(intervalMinutes) => setConfig({ intervalMinutes })} />
                </Field>
                <Field label="Starting at (empty: one interval from now)">
                  <TypedInput type="datetime-local" className={BESIDE} value={draft.config.runAt ? toLocalInput(draft.config.runAt) : ""} onSave={(text) => setConfig({ runAt: text ? new Date(text).getTime() : null })} />
                </Field>
              </>
            ) : draft.config.repeat === "once" ? (
              <Field label="At">
                <TypedInput type="datetime-local" className={BESIDE} value={draft.config.runAt ? toLocalInput(draft.config.runAt) : ""} onSave={(text) => text && setConfig({ runAt: new Date(text).getTime() })} />
              </Field>
            ) : (
              <Field label={onComputer() ? "At" : "At (your computer's time)"}>
                <TypedInput type="time" className={BESIDE} value={draft.config.timeOfDay ?? "09:00"} onSave={(timeOfDay) => timeOfDay && setConfig({ timeOfDay })} />
              </Field>
            )}
          </div>
          {draft.config.repeat === "weekly" && (
            <div role="group" aria-label="Days" className="mb-2 flex flex-wrap gap-1">
              {DAYS.map((d, i) => {
                const days: number[] = draft.config.weekdays ?? [];
                const on = days.includes(i);
                return (
                  <button key={d} type="button" aria-pressed={on} onClick={() => setConfig({ weekdays: on ? days.filter((x) => x !== i) : [...days, i].sort() })}
                    className={`rounded border px-2 py-1 text-xs coarse:min-h-11 coarse:min-w-11 ${on ? "border-[var(--color-accent)] text-[var(--color-accent-ink)]" : "border-[var(--color-border)] text-[var(--color-text-muted)]"}`}>{d}</button>
                );
              })}
            </div>
          )}
        </>
      )}
      {draft.kind === "imap" && (
        <>
          <Field label="Mail server (IMAP)">
            <input className={INPUT} value={draft.config.host ?? ""} onChange={(e) => setConfig({ host: e.target.value })} placeholder="imap.gmail.com, imap.mail.me.com, outlook.office365.com" />
          </Field>
          <Field label="Email address">
            <input className={INPUT} value={draft.config.username ?? ""} onChange={(e) => setConfig({ username: e.target.value })} placeholder="me@example.com" />
          </Field>
          <Field label={draft.id ? "App password (leave empty to keep it)" : "App password"}>
            <input type="password" className={INPUT} value={draft.password ?? ""} onChange={(e) => set({ password: e.target.value })} placeholder="Made in your mail account's security settings" />
          </Field>
          <p className="mb-2 text-2xs text-[var(--color-text-muted)]">Stored in the macOS keychain, else MultiZone's database on your computer. Use an app password, not your normal one.</p>
          <CheckSignIn check={draft.config.host && draft.config.username && draft.password ? { kind: "mail", config: draft.config, password: draft.password } : null} />
          <Field label="Folder">
            <input className={INPUT} value={draft.config.folder ?? "INBOX"} onChange={(e) => setConfig({ folder: e.target.value })} />
          </Field>
          <Field label="Only from (contains)">
            <input className={INPUT} value={draft.config.from ?? ""} onChange={(e) => setConfig({ from: e.target.value })} placeholder="bank.com" />
          </Field>
          <Field label="Subject contains">
            <input className={INPUT} value={draft.config.subject ?? ""} onChange={(e) => setConfig({ subject: e.target.value })} />
          </Field>
        </>
      )}
      {draft.kind === "gmail" && (
        <Field label="Gmail search">
          <input className={INPUT} value={draft.config.query ?? ""} onChange={(e) => setConfig({ query: e.target.value })} placeholder="from:bank.com is:unread" />
        </Field>
      )}
      {draft.kind === "github" && (
        <>
          <Field label="Repository">
            <input className={INPUT} value={draft.config.repo ?? ""} onChange={(e) => setConfig({ repo: e.target.value })} placeholder="owner/name" />
          </Field>
          <Field label={draft.id ? "Token (leave empty to keep it)" : "Token"}>
            <input type="password" className={INPUT} value={draft.password ?? ""} onChange={(e) => set({ password: e.target.value })} placeholder="A personal access token that can read issues" />
          </Field>
          <p className="mb-2 text-2xs text-[var(--color-text-muted)]">Stored in the macOS keychain, else MultiZone's database on your computer. The first check only notes what is there.</p>
          <CheckSignIn check={draft.config.repo && draft.password ? { kind: "github", repo: draft.config.repo, token: draft.password } : null} />
          <Field label="Start on">
            <SettingSelect value={draft.config.event ?? "issue"} onChange={(v) => setConfig({ event: v })}>
              <option value="issue">A new issue</option>
              <option value="pr">A new pull request</option>
              <option value="label">A label added</option>
              <option value="comment">A comment mentioning a word</option>
            </SettingSelect>
          </Field>
          {draft.config.event === "label" && (
            <Field label="Label"><input className={INPUT} value={draft.config.label ?? ""} onChange={(e) => setConfig({ label: e.target.value })} placeholder="bug" /></Field>
          )}
          {draft.config.event === "comment" && (
            <Field label="Word"><input className={INPUT} value={draft.config.word ?? ""} onChange={(e) => setConfig({ word: e.target.value })} placeholder="deploy" /></Field>
          )}
        </>
      )}
      {draft.kind === "calendar" && (
        <>
          <Field label="Calendar link or file">
            <input className={INPUT} value={draft.config.icsUrl ?? ""} onChange={(e) => setConfig({ icsUrl: e.target.value })} placeholder="https://… .ics, or leave empty to use Google" />
          </Field>
          <p className="-mt-1 mb-2 text-xs text-[var(--color-text-muted)]">{draft.config.icsUrl ? "Read straight from the link, no sign-in." : "Paste a calendar's private .ics address (Google, Outlook and Apple all give one) to skip signing in."}</p>
          {keyInTheOpen(draft.config.icsUrl) && (
            <p className="mb-2 text-xs text-amber-600 dark:text-amber-400">This link has a password or key in it. MultiZone tries a secure connection first; if the calendar has none, others on the network could read the link and the calendar.</p>
          )}
          {!draft.config.icsUrl && <Field label="Start">
            <SettingSelect value={draft.config.mode} onChange={(v) => setConfig({ mode: v })}>
              <option value="soon">Before an event starts</option>
              <option value="new">When an event is added</option>
            </SettingSelect>
          </Field>}
          {(draft.config.icsUrl || draft.config.mode !== "new") && (
            <Field label="Minutes before">
              <NumberInput min={1} className={INPUT} value={draft.config.minutesBefore ?? 15} onCommit={(minutesBefore) => setConfig({ minutesBefore })} />
            </Field>
          )}
        </>
      )}
      {(draft.kind === "imap" || draft.kind === "gmail" || draft.kind === "calendar" || draft.kind === "github") && (
        <Field label="Check every (minutes)">
          <NumberInput min={1} className={INPUT} value={draft.config.pollMinutes ?? 5} onCommit={(pollMinutes) => setConfig({ pollMinutes })} />
        </Field>
      )}
    </>
  );
}
