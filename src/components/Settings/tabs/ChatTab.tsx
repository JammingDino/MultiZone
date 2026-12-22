import { SandboxPlaces } from "../SandboxPlaces";
import { useEffect, useState } from "react";
import { browserProfiles, browserWipeProfile, type KeptBrowserProfile } from "@/lib/tauri";
import { HelpLink } from "@/components/common/HelpModal";
import { onComputer } from "@/lib/remote/transport";
import { X, Folder, FolderOpen } from "lucide-react";
import { open } from "@tauri-apps/plugin-dialog";
import { useApp } from "@/store/app";
import { ToggleRow } from "@/components/common/Toggle";
import { resolveBaseProvider } from "@/lib/baseZone";
import { ApprovalCategoryGrid, NumberField, OptionCards, PrefixList, SettingSelect } from "../controls";
import { useZoneModel } from "@/lib/useZoneModel";
import { PromptSectionDefaults } from "@/components/Zones/FirstRequest";
import { QuickAssistantSection } from "../QuickAssistant";
import { isPhoneApp } from "@/lib/remote/phone";
import { IS_MAC } from "@/lib/shortcuts";
import { ReviewerModel } from "@/components/common/ReviewerModel";

export function ChatTab() {
  const zoneModel = useZoneModel();
  const appSettings = useApp((s) => s.appSettings);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const zones = useApp((s) => s.zones);
  const providers = useApp((s) => s.providers);

  // What "— none —" actually resolves to, so the fallback isn't a mystery.
  const fallbackModel = resolveBaseProvider(providers, zones, null)?.defaultModel?.trim() ?? "";

  async function pickDefaultDir() {
    const selected = await open({ directory: true, multiple: false });
    if (typeof selected === "string") setAppSettings({ defaultDirectory: selected });
  }
  return (
    <div className="flex flex-col gap-6">
      <section>
        <h3 className="mb-1 text-sm font-medium">Base zone <HelpLink topic="zones" openHelp={(t) => useApp.getState().openHelp(t)} /></h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">Answers Quick Chat.</p>
        <SettingSelect
          label="Base zone"
          value={appSettings.baseZoneId ?? ""}
          onChange={(v) => setAppSettings({ baseZoneId: v || null })}
        >
          <option value="">
            — none{fallbackModel ? ` (${fallbackModel}, no prompt or tools)` : ""} —
          </option>
          {zones.map((z) => (
            <option key={z.id} value={z.id}>
              {z.name} · {zoneModel(z)}
            </option>
          ))}
        </SettingSelect>
        {zones.length === 0 && (
          <p className="mt-2 text-xs text-[var(--color-text-muted)]">
            No zones yet — create one from "Configure Zones".
          </p>
        )}
      </section>
      {!isPhoneApp() && <QuickAssistantSection />}
      <section data-search="zone editor|numbered sources|read twice">
        <h3 className="mb-1 text-sm font-medium">Deep research</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          Press the telescope or type /research. One agent searches, reads and answers with sources.
        </p>
        <div className="mb-3">
          <OptionCards
            value={appSettings.researchBudget === "fixed" ? "fixed" : "auto"}
            onChange={(researchBudget) => setAppSettings({ researchBudget })}
            options={[
              ["auto", "Agent decides", "It sets a budget to fit the question, up to 20 searches and 15 pages"],
              ["fixed", "Fixed", "The same budget for every question"],
            ]}
          />
        </div>
        <div className="flex flex-wrap items-start gap-6">
          {appSettings.researchBudget === "fixed" && (
            <>
          <label className="flex flex-col gap-1">
            <span className="text-xs text-[var(--color-text-muted)]">Searches</span>
            <NumberField value={appSettings.researchSearches} min={1} max={50} onCommit={(v) => setAppSettings({ researchSearches: v })} />
          </label>
          <label className="flex flex-col gap-1">
            <span className="text-xs text-[var(--color-text-muted)]">Pages read</span>
            <NumberField value={appSettings.researchFetches} min={1} max={50} onCommit={(v) => setAppSettings({ researchFetches: v })} />
          </label>
            </>
          )}
          <label className="flex flex-col gap-1">
            <span className="text-xs text-[var(--color-text-muted)]">Characters kept per page</span>
            <NumberField value={appSettings.researchExcerptChars} min={300} max={8000} onCommit={(v) => setAppSettings({ researchExcerptChars: v })} />
          </label>
        </div>
        <div className="mt-3">
          <ToggleRow
            label="Team research"
            description="Sub-agents research parts of a question, then merge their answers."
            checked={Boolean(appSettings.researchTeam)}
            onChange={(researchTeam) => setAppSettings({ researchTeam })}
          />
          <ToggleRow
            label="Use the whole budget"
            description="Off: a run may stop early once searches stop finding new pages."
            checked={appSettings.researchRequirement !== false}
            onChange={(researchRequirement) => setAppSettings({ researchRequirement })}
          />
        </div>
      </section>
      <section>
        <h3 className="mb-3 text-sm font-medium">Send key</h3>
        <OptionCards
          value={appSettings.sendKey}
          onChange={(sendKey) => setAppSettings({ sendKey })}
          options={[
            ["enter", "Enter", ""],
            ["ctrl_enter", "Ctrl+Enter", "⌘+Enter on Mac"],
          ]}
        />
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Clicking a chat</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          In the sidebar and command palette. Middle-click opens a new tab; Ctrl+click opens to the side.
        </p>
        <OptionCards
          value={appSettings.chatClickOpens === "replace" ? "replace" : "tab"}
          onChange={(chatClickOpens) => setAppSettings({ chatClickOpens })}
          options={[
            ["tab", "Opens a new tab"],
            ["replace", "Replaces the current tab"],
          ]}
        />
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Jumping to a search result</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          From message search in the sidebar.
        </p>
        <OptionCards
          value={appSettings.searchJumpOpens === "click" ? "click" : "tab"}
          onChange={(searchJumpOpens) => setAppSettings({ searchJumpOpens })}
          options={[
            ["tab", "Opens a new tab"],
            ["click", "Same as clicking a chat"],
          ]}
        />
      </section>
      <section data-search="activity rail|thinking|tool steps">
        <h3 className="mb-2 text-sm font-medium">Messages</h3>
        <div className="flex flex-col gap-2">
          <ToggleRow
            label="Auto-generate chat titles"
            description="Names a chat from its first response."
            checked={appSettings.autoTitle}
            onChange={(v) => setAppSettings({ autoTitle: v })}
          />
          <ToggleRow
            label="Compact steps"
            description="Off: every step is its own card."
            checked={appSettings.compactSteps}
            onChange={(v) => setAppSettings({ compactSteps: v })}
          />
          <ToggleRow
            label="Expand reasoning by default"
            description="Off: collapsed once the answer is done."
            checked={appSettings.expandThinkingByDefault}
            onChange={(v) => setAppSettings({ expandThinkingByDefault: v })}
          />
        </div>
      </section>
      <section data-search="sampling|memories|skills">
        <h3 className="mb-1 text-sm font-medium">Zone edits and old chats</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          The zone's prompt, tools and approvals stay fixed. Its model still follows the chat.
        </p>
        <ToggleRow
          label="Freeze each chat's zone"
          description="Zone edits apply to new chats; old chats offer a button to update."
          checked={appSettings.zoneSnapshots === "keep"}
          onChange={(v) => setAppSettings({ zoneSnapshots: v ? "keep" : "live" })}
        />
      </section>
      <section data-search="resets|continue|weekly">
        <h3 className="mb-1 text-sm font-medium">Usage limits</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          Shows your plan's 5-hour and weekly use beside the zone picker.
        </p>
        <div className="flex flex-col gap-2">
          <ToggleRow
            label="Continue after reset"
            description="A stopped turn resumes at the reset, up to three tries."
            checked={appSettings.autoResumeOnLimit}
            onChange={(v) => setAppSettings({ autoResumeOnLimit: v })}
          />
          <ToggleRow
            label="Hold runs near the limit"
            description="Due runs wait while weekly use is at or above the level below."
            checked={appSettings.planUsagePauseAt !== null}
            onChange={(v) => setAppSettings({ planUsagePauseAt: v ? 90 : null })}
          />
          {appSettings.planUsagePauseAt !== null && (
            <div className="flex items-center gap-3">
              <NumberField
                value={appSettings.planUsagePauseAt}
                min={1}
                max={100}
                onCommit={(planUsagePauseAt) => setAppSettings({ planUsagePauseAt })}
              />
              <span className="text-xs text-[var(--color-text-muted)]">% of the weekly limit</span>
            </div>
          )}
        </div>
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Goals</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          How many workers a goal that isn't code may run at once, and the free disk space under which no new worker starts (code goals stay at two).
        </p>
        <div className="flex flex-wrap items-start gap-6">
          <label className="flex flex-col gap-1">
            <span className="text-xs text-[var(--color-text-muted)]">Most workers at once</span>
            <NumberField value={appSettings.goalMaxWorkers} min={1} max={12} onCommit={(goalMaxWorkers) => setAppSettings({ goalMaxWorkers })} />
          </label>
          <label className="flex flex-col gap-1">
            <span className="text-xs text-[var(--color-text-muted)]">Keep free, GB (0: no guard)</span>
            <NumberField value={appSettings.goalMinFreeGb} min={0} max={1000} onCommit={(goalMinFreeGb) => setAppSettings({ goalMinFreeGb })} />
          </label>
          <label className="flex flex-col gap-1">
            <span className="text-xs text-[var(--color-text-muted)]">Monday notice of last week</span>
            <span className="flex items-center gap-2">
              <input type="checkbox" checked={appSettings.goalWeeklySummary} onChange={(e) => setAppSettings({ goalWeeklySummary: e.target.checked })} aria-label="Send a weekly goals summary" />
              <input type="time" disabled={!appSettings.goalWeeklySummary} value={appSettings.goalWeeklyAt} onChange={(e) => e.target.value && setAppSettings({ goalWeeklyAt: e.target.value })}
                className="rounded-md border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1 text-sm disabled:opacity-50" aria-label="Weekly summary time" />
            </span>
          </label>
        </div>
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Changed files</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          What each turn changed in the chat's folders, including files made by commands.
        </p>
        <OptionCards
          value={appSettings.changedFilesShow === "tool" ? "tool" : "dropdown"}
          onChange={(changedFilesShow) => setAppSettings({ changedFilesShow })}
          options={[
            ["dropdown", "A dropdown at the end of the turn"],
            ["tool", "Under the tool that changed them"],
          ]}
        />
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">The window</h3>

        <ToggleRow
          label="Close to the tray"
          description="Agents keep running. Quit from the tray icon."
          checked={appSettings.closeToTray}
          onChange={(v) => setAppSettings({ closeToTray: v })}
        />
        <ToggleRow
          label="Reopen where it was"
          description="The window comes back at its last size and place."
          checked={appSettings.restoreWindow}
          onChange={(v) => setAppSettings({ restoreWindow: v })}
        />
      </section>
      <section>
        <h3 className="mb-3 text-sm font-medium">PDF attachments</h3>
        <OptionCards
          value={appSettings.pdfMode}
          onChange={(pdfMode) => setAppSettings({ pdfMode })}
          options={[
            ["images", "Images", "Best for diagrams and scans."],
            ["text",   "Text",   "Faster, for text-heavy PDFs."],
          ]}
        />
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">OCR fallback</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">For models that can't see images.</p>
        <input
          type="text"
          aria-label="Text recognition language"
          value={appSettings.ocrLanguage}
          onChange={(e) => setAppSettings({ ocrLanguage: e.target.value.trim() })}
          placeholder="eng"
          spellCheck={false}
          className="w-32 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1.5 text-sm outline-none focus:border-[var(--color-accent)]"
        />
      </section>
      <section>
        <h3 className="mb-3 text-sm font-medium">Default file directory</h3>
        <div className="flex items-center gap-2">
          {onComputer() && (
<button
            onClick={pickDefaultDir}
            className="flex shrink-0 items-center gap-1.5 rounded border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-10.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
          >
            <FolderOpen size={13} /> Choose folder…
          </button>
)}
          {appSettings.defaultDirectory ? (
            <div className="flex min-w-0 flex-1 items-center gap-1.5 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1.5">
              <Folder size={12} className="shrink-0 text-[var(--color-text-muted)]" />
              <span className="truncate font-mono text-xs" title={appSettings.defaultDirectory}>{appSettings.defaultDirectory}</span>
              <button
                onClick={() => setAppSettings({ defaultDirectory: "" })}
                aria-label="Clear the default folder"
                className="ml-auto shrink-0 text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
              >
                <X size={12} />
              </button>
            </div>
          ) : (
            <span className="text-xs text-[var(--color-text-muted)]">No default directory set</span>
          )}
        </div>
      </section>
    </div>
  );
}

/** What a zone may do without asking, and where (split from Chat in 0.18.1). */
export function ApprovalsTab() {
  const appSettings = useApp((s) => s.appSettings);
  const setAppSettings = useApp((s) => s.setAppSettings);
  return (
    <div className="flex flex-col gap-6">
      <section>
        <h3 className="mb-1 text-sm font-medium">Tool auto-approval</h3>

        <OptionCards
          layout="column"
          value={appSettings.autoApproveLevel}
          onChange={(autoApproveLevel) => setAppSettings({ autoApproveLevel })}
          options={[
            ["all",          "Everything",          "No approval prompts."],
            ["safe_moderate","Safe + moderate",     "Dangerous tools ask first."],
            ["safe",         "Safe only",           "Moderate and dangerous tools ask first."],
            ["none",         "Nothing",             "Every tool call asks first."],
          ]}
        />
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">By kind of work</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">Inherit follows the level above.</p>
        <ApprovalCategoryGrid
          value={appSettings.approvals}
          onChange={(approvals) => setAppSettings({ approvals })}
        />
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Command rules</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">One prefix per line. Longest match wins. A command run through <code>sudo</code>, <code>bash -c</code>, <code>xargs</code> or <code>find -exec</code> is judged too (<code>find -delete</code> as <code>rm</code>), and a line whose commands can’t be read (<code>python3 -c</code>, <code>| sh</code>) is never run unasked by an allow.</p>
        <div className="grid gap-3 sm:grid-cols-2">
          <PrefixList
            label="Run without asking"
            placeholder={"git status\nnpm run test\nls"}
            value={appSettings.approvals.shellAllow}
            onChange={(shellAllow) =>
              setAppSettings({ approvals: { ...appSettings.approvals, shellAllow } })
            }
          />
          <PrefixList
            label="Never run"
            placeholder={"git push\nrm -rf\ncurl"}
            value={appSettings.approvals.shellDeny}
            onChange={(shellDeny) =>
              setAppSettings({ approvals: { ...appSettings.approvals, shellDeny } })
            }
          />
        </div>
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Where edits may land</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          One folder per line; <code>{"{project}"}</code> is the chat's project, <code>{"{granted}"}</code> each folder or file handed to it. Longest match wins.
        </p>
        <div className="grid gap-3 sm:grid-cols-2">
          <PrefixList
            label="Edit without asking"
            placeholder={"{project}\n{granted}\nC:\\Users\\me\\scratch"}
            value={appSettings.approvals.editAllow}
            onChange={(editAllow) =>
              setAppSettings({ approvals: { ...appSettings.approvals, editAllow } })
            }
          />
          <PrefixList
            label="Never edit"
            placeholder={"{project}/.git\n{project}/node_modules"}
            value={appSettings.approvals.editDeny}
            onChange={(editDeny) =>
              setAppSettings({ approvals: { ...appSettings.approvals, editDeny } })
            }
          />
        </div>
        <div className="mt-3">
          <ToggleRow
            label="Protect .git folders"
            description="File edits inside any .git are refused; git commands still work."
            checked={appSettings.protectGit !== false}
            onChange={(v) => setAppSettings({ protectGit: v })}
          />
        </div>
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Review file edits before they land</h3>

        <ToggleRow
          label="Stage file edits for review"
          description="Writes queue as a diff you apply."
          checked={appSettings.reviewQueue}
          onChange={(v) => setAppSettings({ reviewQueue: v })}
        />
      </section>
    </div>
  );
}

/** How long a run goes, what it carries, and how a team is shaped (split from Chat in 0.18.1). */
export function AgentsTab() {
  const appSettings = useApp((s) => s.appSettings);
  const setAppSettings = useApp((s) => s.setAppSettings);
  return (
    <div className="flex flex-col gap-6">
      <section data-search="loop|steps|backstop">
        <h3 className="mb-1 text-sm font-medium">Max task length</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          The most tool steps one response may take.
        </p>
        <div className="flex items-center gap-3">
          <input
            type="number"
            aria-label="Max task length"
            min={4}
            max={1000}
            value={appSettings.maxToolSteps}
            onChange={(e) => {
              const n = Number(e.target.value);
              if (Number.isFinite(n)) {
                setAppSettings({ maxToolSteps: Math.min(1000, Math.max(4, Math.round(n))) });
              }
            }}
            className="w-24 rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1.5 text-sm"
          />
          <span className="text-xs text-[var(--color-text-muted)]">steps per response (4–1000)</span>
        </div>
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Longest command</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          The longest one shell command may run. Default 2 minutes; Stop ends one at any time.
        </p>
        <div className="flex items-center gap-3">
          <input
            type="number"
            min={0}
            aria-label="Longest command, in minutes"
            value={Math.round(appSettings.bashMaxTimeoutSecs / 60)}
            onChange={(e) => {
              const n = Number(e.target.value);
              if (Number.isFinite(n)) setAppSettings({ bashMaxTimeoutSecs: Math.max(0, Math.round(n)) * 60 });
            }}
            className="w-24 rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1.5 text-sm"
          />
          <span className="text-xs text-[var(--color-text-muted)]">minutes (0 is no limit)</span>
        </div>
      </section>
      <section data-search="write folders|network|read files|ssh|aws|keys|passwords|credentials|keychain">
        <h3 className="mb-1 text-sm font-medium">Shell sandbox</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          {IS_MAC
            ? "Commands write only in the project, added folders, temp and tool caches. They can use the network and read files, but not places with saved keys and passwords."
            : "Not on this OS yet: commands run with your normal rights."}
        </p>
        <OptionCards
          value={appSettings.shellSandbox ?? "unattended"}
          onChange={(shellSandbox) => setAppSettings({ shellSandbox })}
          options={[
            ["unattended", "Unattended runs", "On for scheduled runs, compete and their sub-agents; off in ordinary chats."],
            ["always", "Always", "Every agent command runs sandboxed."],
            ["off", "Off", "Commands run with your normal rights."],
          ]}
        />
        <SandboxPlaces />
      </section>
      <section data-search="timeout|hang|stuck|no answer|unattended">
        <h3 className="mb-1 text-sm font-medium">Silent provider</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          An unattended run gives up on a model that sends nothing for this long, then retries or fails as in any outage. Local models get longer for long prompts. Your own chats keep waiting.
        </p>
        <div className="flex items-center gap-3">
          <input
            type="number"
            min={0}
            max={240}
            step={1}
            aria-label="Give up on a silent provider after, in minutes"
            value={appSettings.unattendedSilenceMinutes}
            onChange={(e) => {
              const n = Number(e.target.value);
              if (Number.isFinite(n)) setAppSettings({ unattendedSilenceMinutes: Math.min(240, Math.max(0, Math.round(n))) });
            }}
            className="w-24 rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1.5 text-sm"
          />
          <span className="text-xs text-[var(--color-text-muted)]">minutes (0 waits for ever)</span>
        </div>
      </section>
      <section data-search="searxng|json|search engines">
        <h3 className="mb-1 text-sm font-medium">Web search</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          Your own SearXNG server, tried first (needs “json” in search.formats). Empty: built-in engines.
        </p>
        <input
          type="text"
          inputMode="url"
          aria-label="SearXNG address"
          spellCheck={false}
          autoCapitalize="off"
          value={appSettings.searxngUrl ?? ""}
          placeholder="http://192.168.1.9:8080"
          onChange={(e) => setAppSettings({ searxngUrl: e.target.value })}
          className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1.5 font-mono text-xs"
        />
      </section>
      <section data-search="chrome|brave|edge|logins">
        <h3 className="mb-1 text-sm font-medium">Agent browser</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          Used by zones with browser tools, in a throwaway profile with none of your logins, deleted when it closes. Empty: Chrome, Edge, Chromium or Brave. Submitting a form, signing in or paying follows the Submit approval rule.
        </p>
        <input
          type="text"
          aria-label="Browser program"
          spellCheck={false}
          value={appSettings.browserPath ?? ""}
          placeholder={IS_MAC ? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" : "Found automatically"}
          onChange={(e) => setAppSettings({ browserPath: e.target.value })}
          className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1.5 font-mono text-xs"
        />
        <KeptBrowserProfiles />
      </section>
      <section data-search="cat -n|line_numbers|tool config">
        <h3 className="mb-1 text-sm font-medium">Reading files</h3>
        <ToggleRow
          label="Number read lines"
          description="Helps smaller models point at the right line when editing."
          checked={appSettings.readLineNumbers}
          onChange={(v) => setAppSettings({ readLineNumbers: v })}
        />
      </section>
      <section data-search="tools_on_demand|tool config|heavy tools">
        <h3 className="mb-1 text-sm font-medium">Tools on demand</h3>
        <ToggleRow
          label="Heavy tools on demand"
          description="Big tools are described briefly until the model asks. Smaller requests."
          checked={appSettings.toolsOnDemand}
          onChange={(v) => setAppSettings({ toolsOnDemand: v })}
        />
      </section>
      <section data-search="json|misspelled|quoted|replay">
        <h3 className="mb-1 text-sm font-medium">When a step goes wrong</h3>
        <ToggleRow
          label="Repair tool calls"
          description="Fixes broken JSON, misspelled tool names and numbers sent as text."
          checked={appSettings.repairToolCalls}
          onChange={(v) => setAppSettings({ repairToolCalls: v })}
        />
        {appSettings.repairToolCalls && (
          <ToggleRow
            label="Run text tool calls"
            description="For small local models that write a call in their reply. Off by default: a call merely quoted from a web page, file, email or guest would run too. Approvals still apply."
            checked={appSettings.rescueTextCalls}
            onChange={(v) => setAppSettings({ rescueTextCalls: v })}
          />
        )}
        <ToggleRow
          label="Explain failed calls"
          description="The model gets a short note on what went wrong."
          checked={appSettings.correctiveNudge}
          onChange={(v) => setAppSettings({ correctiveNudge: v })}
        />
        <ToggleRow
          label="Stop a looping reply"
          description="Cuts off a reply that repeats itself or writes calls as text."
          checked={appSettings.replyGuard}
          onChange={(v) => setAppSettings({ replyGuard: v })}
        />
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Rolling context</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          Drops the oldest messages past this size. 0 is off.
        </p>
        <div className="flex items-center gap-3">
          <input
            type="number"
            aria-label="Rolling context"
            min={0}
            step={4000}
            value={appSettings.rollingContextTokens}
            onChange={(e) => {
              const n = Math.round(Number(e.target.value));
              if (Number.isFinite(n)) setAppSettings({ rollingContextTokens: Math.max(0, n) });
            }}
            className="w-28 rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1.5 text-sm"
          />
          <span className="text-xs text-[var(--color-text-muted)]">tokens</span>
        </div>
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Smart compaction</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          Trims old tool output by rule, with no model call.
        </p>
        <div className="mb-2 flex flex-wrap items-center gap-3 text-xs text-[var(--color-text-muted)]">
          <label className="flex items-center gap-2">
            Keep
            <input
              type="number"
              min={100}
              step={100}
              value={appSettings.smartCompact.outputChars}
              onChange={(e) => {
                const n = Math.round(Number(e.target.value));
                if (Number.isFinite(n)) setAppSettings({ smartCompact: { ...appSettings.smartCompact, outputChars: Math.max(100, n) } });
              }}
              className="w-24 rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1.5 text-sm text-[var(--color-text)]"
            />
            characters of each old tool result
          </label>
          <label className="flex items-center gap-2">
            Hide tool inputs over
            <input
              type="number"
              min={100}
              step={50}
              value={appSettings.smartCompact.inputChars}
              onChange={(e) => {
                const n = Math.round(Number(e.target.value));
                if (Number.isFinite(n)) setAppSettings({ smartCompact: { ...appSettings.smartCompact, inputChars: Math.max(100, n) } });
              }}
              className="w-20 rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1.5 text-sm text-[var(--color-text)]"
            />
            characters
          </label>
        </div>
        <div className="flex flex-col gap-2">
          <ToggleRow
            label="Drop results of repeated calls"
            description="A file read twice keeps only the newer read."
            checked={appSettings.smartCompact.dedupe}
            onChange={(v) => setAppSettings({ smartCompact: { ...appSettings.smartCompact, dedupe: v } })}
          />
          <ToggleRow
            label="Strip old thinking"

            checked={appSettings.smartCompact.stripThinking}
            onChange={(v) => setAppSettings({ smartCompact: { ...appSettings.smartCompact, stripThinking: v } })}
          />
        </div>
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Session token limit</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">A chat and its sub-agents stop here. 0 is off.</p>
        <div className="flex items-center gap-3">
          <input
            type="number"
            aria-label="Session token limit"
            min={0}
            step={100000}
            value={appSettings.maxSessionTokens}
            onChange={(e) => {
              const n = Number(e.target.value);
              if (Number.isFinite(n)) {
                setAppSettings({ maxSessionTokens: Math.max(0, Math.round(n)) });
              }
            }}
            className="w-32 rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1.5 text-sm"
          />
          <span className="text-xs text-[var(--color-text-muted)]">
            {appSettings.maxSessionTokens > 0
              ? `tokens per session (${(appSettings.maxSessionTokens / 1_000_000).toFixed(2)}M)`
              : "no limit"}
          </span>
        </div>
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">The project's own instructions</h3>

        <ToggleRow
          label="Read AGENTS.md and CLAUDE.md"

          checked={appSettings.projectInstructions}
          onChange={(v) => setAppSettings({ projectInstructions: v })}
        />
      </section>
      <PromptSectionDefaults />
      <section data-search="approve|looks good|go ahead">
        <h3 className="mb-1 text-sm font-medium">Plan mode</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          Whether the model may start plan mode itself. You can always use /plan.
        </p>
        <OptionCards
          value={appSettings.planEntry}
          onChange={(planEntry) => setAppSettings({ planEntry })}
          options={[
            ["auto",   "Automatic",       "The model switches to plan mode whenever it thinks the work needs a plan."],
            ["ask",    "Ask first",       "The model can ask to switch, and you approve or decline."],
            ["manual", "Only when I ask", "The model never switches by itself."],
          ]}
        />
        <div className="mt-3">
          <ToggleRow
            label="Approve plan by reply"
            description="A short “approve” or “go ahead” approves it; more text is feedback."
            checked={appSettings.planApproveByMessage}
            onChange={(v) => setAppSettings({ planApproveByMessage: v })}
          />
        </div>
        {appSettings.planEntry === "ask" && (
          <div className="mt-3">
            <ToggleRow
              label="Skip approval when asked"
              description="If you ask for a plan, the model plans straight away."
              checked={appSettings.planAskedSkipsApproval}
              onChange={(v) => setAppSettings({ planAskedSkipsApproval: v })}
            />
          </div>
        )}
        {appSettings.planEntry !== "manual" && (
          <div className="mt-3">
            <ToggleRow
              label="Full planning prompt"
              description="Off sends one line instead (~270 tokens less)."
              checked={appSettings.planOfferFull}
              onChange={(v) => setAppSettings({ planOfferFull: v })}
            />
          </div>
        )}
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Repository map</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">The project's key definitions, for zones with file tools.</p>
        <label className="flex items-center gap-2 text-xs">
          <input
            type="number"
            min={0}
            max={8000}
            step={250}
            value={appSettings.repoMapTokens}
            onChange={(e) =>
              setAppSettings({
                repoMapTokens: Math.max(0, Math.min(8000, Number(e.target.value) || 0)),
              })
            }
            className="w-24 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1.5 text-sm outline-none focus:border-[var(--color-accent)]"
          />
          <span className="text-[var(--color-text-muted)]">tokens · 0 is off</span>
        </label>
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Side by side</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">When several zones or models answer the same message.</p>
        <OptionCards
          value={appSettings.perspectiveMode}
          onChange={(perspectiveMode) => setAppSettings({ perspectiveMode })}
          options={[
            ["parallel",   "All at once",   "Fastest."],
            ["sequential", "One at a time", "Each sees the replies before it. Easier on local models' memory."],
          ]}
        />
      </section>
      <section>
        <h3 className="mb-3 text-sm font-medium">Zones asking each other</h3>
        <OptionCards
          value={appSettings.zoneAsk}
          onChange={(zoneAsk) => setAppSettings({ zoneAsk })}
          options={[
            ["concurrent", "Answer at once", "The asked zone answers beside its own reply — two runs of it at once."],
            ["wait", "Finish first", "The asked zone finishes its own reply, then answers."],
            ["off", "Off", "Zones in a chat can't ask each other."],
          ]}
        />
      </section>
      <section data-search="compete|winner|restore|never edit">
        <h3 className="mb-2 text-sm font-medium">Sub-agents</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          For zones that don't choose. On a smaller plan, pick Only when I ask.
        </p>
        <OptionCards
          value={appSettings.agentsDefault ?? "auto"}
          onChange={(agentsDefault) => setAppSettings({ agentsDefault })}
          options={[
            ["auto", "Automatic", "Zones start sub-agents and ask other zones when they judge it useful."],
            ["on_request", "Only when I ask", "Only when a message asks (/agents or “use sub-agents”)."],
          ]}
        />
        <div className="mt-3">
          <ToggleRow
            label="Automatic compete runs"
            description="The lead's pick is applied without asking you. Restore is always available; Never edit still asks."
            checked={appSettings.competeAutoPick}
            onChange={(v) => setAppSettings({ competeAutoPick: v })}
          />
        </div>
      </section>
      <section data-search="background|composer">
        <h3 className="mb-2 text-sm font-medium">Reviewer</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          A read-only agent checks file changes and flags problems. Fix puts its prompt in the composer.
        </p>
        <ToggleRow
          label="Review file changes"
          description="Off by default. Each review is a paid model call on the provider below."
          checked={!!appSettings.reviewDefault?.enabled}
          onChange={(enabled) => setAppSettings({ reviewDefault: { ...(appSettings.reviewDefault ?? {}), enabled } })}
        />
        {appSettings.reviewDefault?.enabled && (
          <div className="mt-2">
            <ReviewerModel value={appSettings.reviewDefault} onChange={(reviewDefault) => setAppSettings({ reviewDefault })} />
          </div>
        )}
      </section>
      <section>
        <h3 className="mb-2 text-sm font-medium">Subagent depth limit</h3>
        <OptionCards
          align="center"
          value={appSettings.subchatDepthLimit || 3}
          onChange={(subchatDepthLimit) => setAppSettings({ subchatDepthLimit })}
          options={[[1, "1"], [2, "2"], [3, "3"], [4, "4"], [5, "5"]]}
        />
        <div className="mt-3">
          <ToggleRow
            label="Show team context"
            description="Adds sub-agents to the meter."
            checked={appSettings.teamContextMeter !== false}
            onChange={(v) => setAppSettings({ teamContextMeter: v })}
          />
        </div>
      </section>
    </div>
  );
}

/** The zones' kept browser profiles (docs/BROWSER.md): where each is, how big, and a wipe button. */
function KeptBrowserProfiles() {
  const [list, setList] = useState<KeptBrowserProfile[]>([]);
  const load = () => browserProfiles().then(setList).catch(() => setList([]));
  useEffect(() => { void load(); }, []);
  if (list.length === 0) return null;
  return (
    <div className="mt-3" data-testid="kept-browser-profiles">
      <h4 className="mb-1 text-xs font-medium">Kept profiles (a zone that stays signed in)</h4>
      <ul className="space-y-1">
        {list.map((p) => (
          <li key={p.zoneId} className="flex items-center gap-2 text-xs">
            <span className="min-w-0 flex-1 truncate" title={p.path}>
              {p.zoneName ?? "A deleted zone"} · {(p.bytes / 1048576).toFixed(1)} MB · <span className="font-mono text-[var(--color-text-muted)]">{p.path}</span>
              {p.inUse ? " · open now" : ""}
            </span>
            <button
              onClick={() => { void browserWipeProfile(p.zoneId).then(load); }}
              className="shrink-0 rounded border border-[var(--color-border)] px-2 py-0.5 hover:bg-[var(--color-panel-hover)]"
            >
              Wipe
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}

// ─── Voice ──────────────────────────────────────────────────────────────────────
