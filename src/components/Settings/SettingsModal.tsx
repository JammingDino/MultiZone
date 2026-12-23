import { useCallback, useEffect, useRef, useState } from "react";
import { KeptScope } from "@/lib/kept";
import { CircleHelp, PenLine, Bell, Bot, ShieldCheck, Server, Smartphone, Palette, MessageSquare, Database, Globe, Brain, Sparkles, Plug, Library, Layers, Mic, Volume2, CalendarClock, Zap, SquareArrowOutUpRight, Bookmark, Cable, ChartColumn, KeyRound } from "lucide-react";
import { useApp } from "@/store/app";
import { useIsNarrow } from "@/lib/useIsNarrow";
import { layerOpen } from "@/lib/useDismissOnEscape";
import { Modal, ModalTitle } from "@/components/common/Modal";
import { CHROME_QUIET } from "@/lib/chrome";
import { SETTINGS_TAB, focusedGroup } from "@/lib/tabLayout";
import { ErrorBoundary } from "@/components/common/ErrorBoundary";
import { NavGroup, NavItem, NavRail } from "@/components/common/NavRail";
import { ConnectionsTab } from "./tabs/ConnectionsTab";
import { ApiTab } from "./tabs/ApiTab";
import { AppearanceTab } from "./tabs/AppearanceTab";
import { AgentsTab, ApprovalsTab, ChatTab } from "./tabs/ChatTab";
import { finish } from "@/lib/speed";
import { DataTab } from "./tabs/DataTab";
import { UsageTab } from "./tabs/UsageTab";
import { KnowledgeTab } from "./tabs/KnowledgeTab";
import { McpTab } from "./tabs/McpTab";
import { SecretsTab } from "./tabs/SecretsTab";
import { MemoryTab } from "./tabs/MemoryTab";
import { NotificationsTab } from "./tabs/NotificationsTab";
import { BoardsTab } from "./tabs/BoardsTab";
import { ProvidersTab } from "./tabs/ProvidersTab";
import { RemoteTab } from "./tabs/RemoteTab";
import { SchedulesTab } from "./tabs/SchedulesTab";
import { AutomationsTab } from "./tabs/AutomationsTab";
import { SavedRunsTab } from "./tabs/SavedRunsTab";
import { SkillsTab } from "./tabs/SkillsTab";
import { SpeechTab } from "./tabs/SpeechTab";
import { VoiceTab } from "./tabs/VoiceTab";
import { ZoneLibrary } from "@/components/Zones/ZoneLibrary";
import { useSettingsSearch } from "./SettingsSearch";
import { isPhoneApp, phoneStandalone } from "@/lib/remote/phone";

type Tab = "connections" | "providers" | "zones" | "appearance" | "chat" | "boards" | "notifications" | "agents" | "approvals" | "schedules" | "automations" | "savedRuns" | "voice" | "speech" | "skills" | "mcp" | "secrets" | "knowledge" | "memory" | "remote" | "api" | "usage" | "data";

const TAB_IDS: Tab[] = ["connections", "providers", "zones", "appearance", "chat", "boards", "notifications", "agents", "approvals", "schedules", "automations", "savedRuns", "voice", "speech", "skills", "mcp", "secrets", "knowledge", "memory", "remote", "api", "usage", "data"];
/** On the phone (0.24) "Phone & remote" comes first: it holds "Connect to my
 *  computer". On its own, a phone has no schedules to set up. */
const PHONE = isPhoneApp();
const PHONE_ALONE = phoneStandalone();

/** The nav label for each tab, reused when a tab fails to render so the message
 * names the screen the user actually clicked. */
const TAB_LABELS: Record<Tab, string> = {
  connections: "Connections", providers: "Providers", zones: "Zones", appearance: "Appearance", chat: "Chat", boards: "Boards", notifications: "Notifications", agents: "Runs", approvals: "Approvals", schedules: "Schedules", automations: "Automations", savedRuns: "Saved runs",
  voice: "Dictation", speech: "Speech", skills: "Skills", mcp: "MCP", secrets: "Secrets",
  knowledge: "Knowledge", memory: "Memory", remote: "Phone & remote", api: "API", usage: "Usage", data: "Data",
};

/** Tabs that set up one kind of connection: each links to the page that lists them all. */
const HOOKS_UP = new Set<Tab>(["providers", "mcp", "automations", "voice", "speech", "remote"]);

function isTab(v: string | null): v is Tab {
  return !!v && (TAB_IDS as string[]).includes(v);
}

/**
 * Settings that cannot be saved say so, once, at the top.
 *
 * Both loads are all-or-nothing: the store holds a whole settings object and a
 * whole theme, and writes replace them. When a read has failed — an unreachable
 * desktop, a transport that could not make sense of the answer — the store
 * refuses to write rather than persisting its defaults over whatever is really
 * stored. That refusal is right and completely invisible, so it gets a line.
 */
function UnsavableWarning() {
  const settingsLoaded = useApp((s) => s.appSettingsLoaded);
  const themeLoaded = useApp((s) => s.themeLoaded);
  if (settingsLoaded && themeLoaded) return null;
  return (
    <div className="shrink-0 border-b border-[var(--color-danger)]/40 bg-[var(--color-danger)]/10 px-4 py-2 text-xs">
      Your saved settings could not be read
      {settingsLoaded !== themeLoaded ? " in full" : ""}, so changes won't stick. Nothing is overwritten until the read works. On a phone, check it can reach your computer.
    </div>
  );
}

/** An editor in here with a Save button keeps what was typed: a stray Escape, a click beside the dialog or a look at
 * another tab dropped a long prompt. In memory only: an automation's draft can hold a mail password. */
const KEPT = (body: React.ReactNode) => <KeptScope chat="@settings" id="edit">{body}</KeptScope>;

/** What the dialog's search held when it became a tab, for the tab to start from. */
let handoffQuery = "";

/** Settings as the dialog. */
export function SettingsModal() {
  const closeSettings = useApp((s) => s.closeSettings);
  const showSettingsTab = useApp((s) => s.showSettingsTab);
  const search = useSettingsSearch();
  // A phone shows one tab at a time and keeps Settings out of them: nothing to pop out to.
  const narrow = useIsNarrow();
  return (
    <Modal
      onClose={closeSettings}
      header={<><ModalTitle>Settings</ModalTitle>{search.field}</>}
      actions={
        narrow ? undefined : <button
          onClick={() => {
            handoffQuery = search.query;
            showSettingsTab();
          }}
          aria-label="Open as tab"
          title="Open as a tab"
          className={`rounded-md p-1.5 ${CHROME_QUIET}`}
        >
          <SquareArrowOutUpRight size={15} />
        </button>
      }
    >
      {KEPT(<SettingsBody search={search} />)}
    </Modal>
  );
}

/**
 * Settings as a tab in the main column (0.21), `@settings` in the layout. The
 * same page as the dialog, at whatever size its pane is: below about 40rem the
 * rail folds into the strip a phone gets (styles.css, "Settings as a tab").
 */
export function SettingsView() {
  const root = useRef<HTMLDivElement>(null);
  // Ctrl+F and "/" are Settings' only from inside it: the window is shared
  // with chats now. Focus on the page itself counts when Settings is in front.
  // Never while a dialog or list is up: that layer owns the keyboard.
  const owns = useCallback((e: KeyboardEvent) => {
    const el = root.current;
    if (!el || layerOpen()) return false;
    if (el.contains(e.target as Node)) return true;
    return e.target === document.body && focusedGroup(useApp.getState().tabLayout).active === SETTINGS_TAB;
  }, []);
  const [initial] = useState(() => {
    const q = handoffQuery;
    handoffQuery = "";
    return q;
  });
  // No focus grab on mount: a tab restored at launch is not a request to type.
  const search = useSettingsSearch({ initial, owns, autoFocus: false });
  const wantsFocus = useApp((s) => s.settingsTabFocus);
  useEffect(() => {
    if (!wantsFocus) return;
    useApp.setState({ settingsTabFocus: false });
    // A frame later: the tiles focus the pane itself as it comes forward.
    if (!window.matchMedia("(pointer: coarse)").matches) requestAnimationFrame(() => search.focus());
  }, [wantsFocus]); // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <div ref={root} className="mz-settings-tab flex min-h-0 min-w-0 flex-1 flex-col bg-[var(--color-panel)]">
      <div className="mz-settings-tab-head flex h-11 shrink-0 items-center border-b border-[var(--color-border)] px-3">{search.field}</div>
      {KEPT(<SettingsBody search={search} />)}
    </div>
  );
}

/** The rail and the page on screen, for the dialog and the tab alike. */
function SettingsBody({ search }: { search: ReturnType<typeof useSettingsSearch> }) {
  useEffect(() => finish("Open Settings"), []);
  // In the store, so "edit this zone" from anywhere can land on Zones.
  const stored = useApp((s) => s.settingsTab);
  const tab: Tab = isTab(stored) ? stored : "providers";
  const setStoredTab = useApp((s) => s.setSettingsTab);
  // Picking a tab while results are up means "show me that tab".
  const setTab = (t: Tab) => {
    search.clear();
    setStoredTab(t);
  };
  const zonesNonce = useApp((s) => s.zoneLibraryNonce);

  // The one rail, with the Zones page's own items nested under "Zones" while
  // it is open (0.18.1). Configure Zones used to be a second panel with a
  // second rail, and moving between the two changed the whole left side.
  const rail = (zoneItems?: React.ReactNode) => (
    <NavRail>
      {PHONE && <NavItem active={tab === "remote"} icon={<Smartphone size={14} />} label="Phone & remote" onClick={() => setTab("remote")} />}
      <NavItem active={tab === "connections"} icon={<Cable size={14} />} label="Connections" onClick={() => setTab("connections")} />
      <NavGroup label="Models" />
      <NavItem active={tab === "providers"} icon={<Server size={14} />} label="Providers" onClick={() => setTab("providers")} />
      <NavItem active={tab === "zones"} icon={<Layers size={14} />} label="Zones" parent={!!zoneItems} onClick={() => setTab("zones")} />
      {zoneItems}

      <NavGroup label="Interface" />
      <NavItem active={tab === "appearance"} icon={<Palette size={14} />} label="Appearance" onClick={() => setTab("appearance")} />
      <NavItem active={tab === "chat"} icon={<MessageSquare size={14} />} label="Chat" onClick={() => setTab("chat")} />
      <NavItem active={tab === "boards"} icon={<PenLine size={14} />} label="Boards" onClick={() => setTab("boards")} />
      <NavItem active={tab === "notifications"} icon={<Bell size={14} />} label="Notifications" onClick={() => setTab("notifications")} />
      <NavItem active={tab === "voice"} icon={<Mic size={14} />} label="Dictation" onClick={() => setTab("voice")} />
      <NavItem active={tab === "speech"} icon={<Volume2 size={14} />} label="Speech" onClick={() => setTab("speech")} />

      <NavGroup label="Agents" />
      <NavItem active={tab === "agents"} icon={<Bot size={14} />} label="Runs" onClick={() => setTab("agents")} />
      <NavItem active={tab === "approvals"} icon={<ShieldCheck size={14} />} label="Approvals" onClick={() => setTab("approvals")} />
      {!PHONE_ALONE && <NavItem active={tab === "schedules"} icon={<CalendarClock size={14} />} label="Schedules" onClick={() => setTab("schedules")} />}
      {!PHONE_ALONE && <NavItem active={tab === "automations"} icon={<Zap size={14} />} label="Automations" onClick={() => setTab("automations")} />}
      <NavItem active={tab === "savedRuns"} icon={<Bookmark size={14} />} label="Saved runs" onClick={() => setTab("savedRuns")} />

      <NavGroup label="Tools & context" />
      <NavItem active={tab === "skills"} icon={<Sparkles size={14} />} label="Skills" onClick={() => setTab("skills")} />
      <NavItem active={tab === "knowledge"} icon={<Library size={14} />} label="Knowledge" onClick={() => setTab("knowledge")} />
      <NavItem active={tab === "memory"} icon={<Brain size={14} />} label="Memory" onClick={() => setTab("memory")} />
      <NavItem active={tab === "mcp"} icon={<Plug size={14} />} label="MCP" onClick={() => setTab("mcp")} />
      {!PHONE_ALONE && <NavItem active={tab === "secrets"} icon={<KeyRound size={14} />} label="Secrets" onClick={() => setTab("secrets")} />}

      <NavGroup label="System" />
      {/* Its own tab above API (0.17.3): someone connecting a phone is not
          thinking about REST, even though the two share a socket. */}
      {!PHONE && <NavItem active={tab === "remote"} icon={<Smartphone size={14} />} label="Phone & remote" onClick={() => setTab("remote")} />}
      <NavItem active={tab === "api"} icon={<Globe size={14} />} label="API" onClick={() => setTab("api")} />
      <NavItem active={tab === "usage"} icon={<ChartColumn size={14} />} label="Usage" onClick={() => setTab("usage")} />
      <NavItem active={tab === "data"} icon={<Database size={14} />} label="Data" onClick={() => setTab("data")} />
      <NavItem active={false} icon={<CircleHelp size={14} />} label="Help" onClick={() => useApp.getState().openHelp()} />
    </NavRail>
  );

  return (
    <>
      <UnsavableWarning />
        {/* A left rail of tabs is 176px the phone does not have (0.17.3). On a
            narrow screen the same buttons become one horizontally scrolling
            strip along the top — the tab list is the one part of Settings that
            has to stay reachable from every panel, and a strip keeps it visible
            without a second navigation concept to learn. */}
        <div className="mz-rail-host mz-fields flex min-h-0 flex-1 overflow-hidden narrow:flex-col">
          {search.results ? (
            <>
              {rail()}
              {search.results}
            </>
          ) : tab === "zones" ? (
            // The Zones page draws the rail itself, so its list can sit under
            // "Zones" in it; keyed so each "open zones" request starts fresh.
            <ErrorBoundary label="Zones settings" resetKey={zonesNonce}>
              <ZoneLibrary key={zonesNonce} rail={rail} />
            </ErrorBoundary>
          ) : (
          <>
          {rail()}
          {/* `items-start`: a flex row stretches its child to the scroller's
              own height, which put the page's bottom padding at the bottom
              of the view instead of after the last section. */}
          <div data-settings-content={tab} className="flex flex-1 items-start overflow-y-auto p-5">
            {/* Per tab, and remounted when the tab changes: one screen that
                throws is one screen, not the window. The bottom padding keeps
                the last section off the panel's edge. */}
            <ErrorBoundary label={`${TAB_LABELS[tab]} settings`} resetKey={tab}>
              {/* Capped: a wide pane does not stretch a row of controls
                  across the screen. A big screen's cap is wider. */}
              <div className="min-w-0 max-w-[max(48rem,min(100%-14rem,var(--mz-page,48rem)))] mz-fade-end flex-1">
                {HOOKS_UP.has(tab) && (
                  <button type="button" onClick={() => setTab("connections")} className="mb-3 flex items-center gap-1.5 text-xs text-[var(--color-text-muted)] hover:text-[var(--color-accent)] coarse:min-h-10">
                    <Cable size={13} /> All connections
                  </button>
                )}
                {tab === "connections" && <ConnectionsTab />}
                {tab === "providers" && <ProvidersTab />}
                {tab === "appearance" && <AppearanceTab />}
                {tab === "chat" && <ChatTab />}
                {tab === "boards" && <BoardsTab />}
                {tab === "notifications" && <NotificationsTab />}
                {tab === "agents" && <AgentsTab />}
                {tab === "approvals" && <ApprovalsTab />}
                {tab === "schedules" && <SchedulesTab />}
                {tab === "automations" && <AutomationsTab />}
                {tab === "savedRuns" && <SavedRunsTab />}
                {tab === "voice" && <VoiceTab />}
                {tab === "speech" && <SpeechTab />}
                {tab === "skills" && <SkillsTab />}
                {tab === "mcp" && <McpTab />}
                {tab === "secrets" && <SecretsTab />}
                {tab === "knowledge" && <KnowledgeTab />}
                {tab === "memory" && <MemoryTab />}
                {tab === "remote" && <RemoteTab />}
                {tab === "api" && <ApiTab />}
                {tab === "usage" && <UsageTab />}
                {tab === "data" && <DataTab />}
              </div>
            </ErrorBoundary>
          </div>
          </>
          )}
        </div>
    </>
  );
}

// ─── Zones ────────────────────────────────────────────────────────────────────
