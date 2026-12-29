import { useEffect, useRef, useState, type ReactNode } from "react";
import { downloadDir } from "@tauri-apps/api/path";
import { fillDefaultDirectory } from "./lib/fillDefaultDirectory";
import { Sidebar } from "./components/Sidebar/Sidebar";
import { ChatPanel } from "./components/Chat/ChatPanel";
import { WorkspacePanel } from "@/components/Workspace/WorkspacePanel";
import { BackgroundEffect } from "./components/BackgroundEffect";
import { TitleBar } from "./components/TitleBar";
import { McpApprovalBanner } from "./components/Onboarding/McpApprovalBanner";
import { NoProviderBanner } from "./components/Onboarding/NoProviderBanner";
import { setupOpen } from "@/lib/setupGate";
import { SyncGiveBack } from "./components/SyncGiveBack";
import { UpdatePrompt } from "./components/UpdatePrompt";
import { WhatsNew } from "./components/WhatsNew";
import { AppContextMenu } from "@/components/common/AppContextMenu";
import { ErrorToasts } from "@/components/common/ErrorToasts";
import { Announcer } from "@/components/common/Announcer";
import { ReminderToasts } from "@/components/common/ReminderToasts";
import { ConnectionBanner } from "@/components/Remote/ConnectionBanner";
import { ApprovalQueue } from "@/components/Remote/ApprovalQueue";
import { useRemote } from "@/lib/remote/useRemote";
import { isLocalBrowser, missedEvents, onConnectionChange } from "@/lib/remote/transport";
import { watchAway } from "@/lib/remote/away";
import { useIsNarrow } from "@/lib/useIsNarrow";
import { useApp } from "./store/app";
import { useGlobalShortcuts } from "./lib/useGlobalShortcuts";
import { usePdfReadBridge } from "./lib/usePdfReadBridge";
import { useBoardSnapshotBridge } from "./lib/useBoardSnapshotBridge";
import { CURATED_LIBRARY_VERSION, SKILL_SEED_VERSION } from "./lib/seedVersions";
import { part, warmParts } from "./lib/part";
import { carriesKeys } from "./lib/settingsBundleFile";
import { resolveBaseProvider } from "./lib/baseZone";
import * as api from "./lib/tauri";
import { installPerfHandle, mark, markInteractive } from "./lib/perf";
import { serveSpeedReports, watchSpeed, watchUse } from "./lib/speed";
import { setCovered } from "./lib/appActivity";
import { useBackDismiss } from "./lib/useBackDismiss";
import { dropTaps } from "./lib/mobileLayout";
import { useLaunchPath } from "./lib/useLaunchPath";
import { useAppData } from "./lib/useAppData";

const NotebookElsewhere = part(null, () => import("./components/Board/notebook/now").then((m) => m.NotebookElsewhere), undefined, undefined, undefined, "Couldn't load the notebook's recording bar"); // a recording with its board out of view
const Onboarding = part("Setup", () => import("./components/Onboarding/Onboarding").then((m) => m.Onboarding));
const ImportSettingsDialog = part("Import settings", () => import("./components/Settings/ImportSettingsDialog").then((m) => m.ImportSettingsDialog), () => useApp.getState().clearImport(),
  (kept) => useApp.getState().stageImport(JSON.parse(kept)),
  // A file with keys or passwords in it isn't written down to outlive the page: it has to be picked again.
  () => { const p = useApp.getState().pendingImport; return p && !carriesKeys(p.bundle) ? JSON.stringify(p) : null; });
const ShortcutsHelpModal = part("Keyboard shortcuts", () => import("./components/common/ShortcutsHelpModal").then((m) => m.ShortcutsHelpModal), () => useApp.getState().closeShortcutsHelp(), () => useApp.getState().openShortcutsHelp());
const HelpModal = part("Help", () => import("./components/common/HelpModal").then((m) => m.HelpModal), () => useApp.getState().closeHelp(), () => useApp.getState().openHelp());
const CommandPalette = part("The command palette", () => import("@/components/CommandPalette").then((m) => m.CommandPalette), () => useApp.getState().closeCommandPalette(), () => useApp.getState().openCommandPalette());
const PairingScreen = part("Pairing", () => import("@/components/Remote/PairingScreen").then((m) => m.PairingScreen));

/**
 * The sidebar on a phone (a wide window docks it as a pane in Tiles): an
 * overlay with a backdrop, so the chat keeps the full width underneath and
 * tapping away closes it — the gesture people already expect from every drawer
 * on a phone.
 */
/** The app's lists and settings, loaded only once there is a backend to ask. */
function AppData() {
  useAppData();
  return null;
}

function SidebarSlot() {
  const narrow = useIsNarrow();
  const sidebarOpen = useApp((s) => s.sidebarOpen);
  const setSidebarOpen = useApp((s) => s.setSidebarOpen);

  // Back closes the drawer before it does anything else — the same expectation
  // as tapping the backdrop, on the control people reach for first.
  useBackDismiss(narrow && sidebarOpen, () => setSidebarOpen(false));
  useEffect(() => (narrow && sidebarOpen ? () => dropTaps() : undefined), [narrow, sidebarOpen]);

  // No collapsed rail on a phone (0.21): the menu button in the tab strip
  // opens the drawer, and a 48px strip is an eighth of the screen. Closed, it
  // stays mounted off-screen.
  return (
    <>
      <div
        className={`absolute inset-0 z-20 bg-black/50 transition-[opacity,visibility] duration-200 ease-in-out ${sidebarOpen ? "" : "invisible opacity-0"}`}
        onClick={() => setSidebarOpen(false)}
        aria-hidden
      />
      <div
        className={`absolute inset-y-0 left-0 z-30 flex w-[min(90vw,20rem)] shadow-2xl transition-[translate,visibility] duration-200 ease-in-out ${
          sidebarOpen ? "" : "invisible -translate-x-full"
        }`}
        // Solid, whatever the theme's translucency: a drawer the chat shows
        // through reads as two screens on top of each other.
        style={{ background: "var(--color-panel)" }}
      >
        <Sidebar />
      </div>
    </>
  );
}

/** On a phone a dialog is the whole screen: it starts under these (`.mz-safe-overlay`), or an approval that comes while Settings is open is never seen. */
function TopBars({ children }: { children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = ref.current!, root = document.documentElement.style, seen = new ResizeObserver(() => {
      const r = el.getBoundingClientRect(), now = r.height ? Math.ceil(r.bottom) : 0;
      // Unwritten is 0: writing it restyles every element, which at each start was before anything had been seen.
      if (now !== (parseInt(root.getPropertyValue("--mz-bars")) || 0)) root.setProperty("--mz-bars", `${now}px`);
    });
    seen.observe(el);
    return () => seen.disconnect();
  }, []);
  // Taller than a phone's window (five approvals, the keyboard up), they scroll: the last Approve has to be in reach.
  // Several approvals opened on a phone cover the page, rather than push it: squeezed to nothing, the chat lost its place.
  return <div ref={ref} className="min-h-0 overflow-y-auto narrow:has-[[data-approval-queue=open]]:absolute narrow:has-[[data-approval-queue=open]]:inset-0 narrow:has-[[data-approval-queue=open]]:z-[60] narrow:has-[[data-approval-queue=open]]:bg-[var(--color-bg)]">{children}</div>;
}

export default function App() {
  // Whether this window is the app or a window onto it (0.17.2). A phone that
  // has not been paired can do exactly one thing, so it is checked before
  // anything else mounts — every hook below assumes a backend to talk to.
  const remote = useRemote();
  // Pairing ends on its own screen (naming the device, then a reload): the
  // session lands a step earlier, and without this the app took over there.
  const [pairingOpen, setPairingOpen] = useState(false);
  useEffect(() => {
    if (remote.needsPairing) setPairingOpen(true);
  }, [remote.needsPairing]);
  useEffect(() => watchAway(onConnectionChange, (away) => useApp.getState().setAway(away)), []);
  // Each time a remote's stream comes (back) up, catch up on what it missed, if anything.
  useEffect(() => {
    if (remote.session && remote.connection === "live" && missedEvents()) void useApp.getState().resyncAfterReconnect();
  }, [remote.session, remote.connection]);
  const providersLoaded = useApp((s) => s.providersLoaded);
  const importing = useApp((s) => !!s.pendingImport);
  const providers = useApp((s) => s.providers);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const appSettingsLoaded = useApp((s) => s.appSettingsLoaded);
  const libraryCuratedVersion = useApp((s) => s.appSettings.libraryCuratedVersion);
  const seededStarterZones = useApp((s) => s.appSettings.seededStarterZones);
  const seededSkills = useApp((s) => s.appSettings.seededSkills);
  const seededSkillsVersion = useApp((s) => s.appSettings.seededSkillsVersion);
  const defaultDirectory = useApp((s) => s.appSettings.defaultDirectory);
  const onboardingSkipped = useApp((s) => s.appSettings.onboardingSkipped);
  const onboardingStarted = useApp((s) => s.appSettings.onboardingStarted);
  const accent = useApp((s) => s.theme.accent);
  const refreshZones = useApp((s) => s.refreshZones);
  const refreshSkills = useApp((s) => s.refreshSkills);
  const shortcutsHelpOpen = useApp((s) => s.shortcutsHelpOpen);
  const narrow = useIsNarrow();
  // Mounted at the first opening and kept, so its script stays out of the start-up one.
  const paletteOpen = useApp((s) => s.commandPaletteOpen);
  const paletteSeen = useRef(false);
  paletteSeen.current = paletteOpen || (paletteSeen.current && CommandPalette.loaded()); // closed before it came: gone
  const closeShortcutsHelp = useApp((s) => s.closeShortcutsHelp);
  const helpOpen = useApp((s) => s.helpOpen);
  const helpTopic = useApp((s) => s.helpTopic);
  const closeHelp = useApp((s) => s.closeHelp);

  // Launch marks, off unless `localStorage.mzPerf = "1"` — see lib/perf.ts. The
  // 1.0.0 performance item wants a number, and this is where the number starts.
  useEffect(() => {
    installPerfHandle();
    mark("app mounted");
    watchSpeed();
    const live = (s = useApp.getState()) => Object.keys(s.streamingByChat).length > 0;
    const offs = [serveSpeedReports(), watchUse(live, (changed) => useApp.subscribe((s, was) => { if (live(s) !== live(was)) changed(); }))];
    const covered = api.onWindowCovered(setCovered);
    return () => { offs.forEach((off) => off()); void covered.then((off) => off()); };
  }, []);
  // "Interactive" is providers *and* settings resolved: before both, the window
  // is drawn but every control in it is still guessing.
  useEffect(() => {
    if (!providersLoaded || !appSettingsLoaded) return;
    markInteractive();
    window.setTimeout(warmParts, 600); // once the first screen has had the machine to itself
  }, [providersLoaded, appSettingsLoaded]);

  // App-wide keyboard shortcuts (new chat, settings, sidebar, navigation, …).
  useGlobalShortcuts();
  // Answers `read`'s PDF page requests — the rasterizer is PDF.js, and it
  // lives in the window (see lib/usePdfReadBridge.ts).
  usePdfReadBridge();
  useBoardSnapshotBridge(); // board pictures for `board_read` view
  // `multizone <path>` and Explorer's "Open in MultiZone" (0.19.3). Desktop
  // only, and only once the settings it reads the default zone from are in.
  // Never on a phone: after a revoke it has no session, and still no launch path.
  useLaunchPath(!remote.session && !remote.shell && appSettingsLoaded && providersLoaded);
  // Guard against concurrent invocations of the one-time seeders.
  const libRef = useRef(false);
  const zonesRef = useRef(false);
  const skillsRef = useRef(false);
  const defaultDirRef = useRef(false);

  // Give the file tools a working directory the first time (0.9.9): Downloads,
  // which exists on every desktop and is where a user already looks for files
  // an app produced. Without it, a chat outside a project has nowhere to read
  // or write and every file tool fails until the user picks a folder. Only
  // fills a blank — a directory the user chose is never moved — and it stays
  // out of settings exports, so each install resolves its own.
  //
  // Never from a remote (0.17.2): the file tools run on the *desktop*, and a
  // phone helpfully filling this in would set the desktop's working directory
  // to a path that exists on the phone. The one place the local/remote
  // distinction leaks into the app proper, and it leaks because the answer
  // genuinely differs.
  useEffect(() => {
    if (remote.session) return;
    if (!appSettingsLoaded || defaultDirectory?.trim() || defaultDirRef.current) return;
    defaultDirRef.current = true;
    (async () => {
      try {
        await fillDefaultDirectory(() => api.getSetting("app_settings"), (defaultDirectory) => setAppSettings({ defaultDirectory }), downloadDir);
      } catch (e) {
        // No Downloads folder (or not running in the Tauri shell) — leave it
        // blank and let the user pick one.
        console.warn("could not default the file directory", e);
      }
    })();
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [appSettingsLoaded, defaultDirectory, remote.session]);

  // Seed the curated zone library onto disk (all curated presets, including the
  // community extras). Re-runs when the shipped set version grows so existing
  // installs pick up newly added presets. Provider-independent.
  useEffect(() => {
    if (!appSettingsLoaded || libraryCuratedVersion >= CURATED_LIBRARY_VERSION || libRef.current) return;
    libRef.current = true;
    (async () => {
      try {
        await (await import("./lib/zoneLibrary")).seedCuratedLibrary();
        await setAppSettings({ seededLibrary: true, libraryCuratedVersion: CURATED_LIBRARY_VERSION });
      } finally {
        libRef.current = false;
      }
    })();
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [appSettingsLoaded, libraryCuratedVersion]);

  // One-time pre-install of the curated MultiZone zones as live zones, bound to
  // the quick-chat provider + model, so a new user lands with a useful spread of
  // assistants. Only the pre-install set is created (community extras stay in
  // the library). Skipped once done; never sets a default zone.
  useEffect(() => {
    if (!providersLoaded || !appSettingsLoaded || seededStarterZones || zonesRef.current) return;
    // Nothing is seeded yet at this point, so this is just "the first provider"
    // — the same floor Quick Chat falls back to.
    const quick = resolveBaseProvider(providers, [], null);
    const model = quick?.defaultModel?.trim();
    if (!quick || !model) return;
    zonesRef.current = true;
    (async () => {
      try {
        const existing = await api.listZones();
        if (existing.length === 0) {
          await (await import("./lib/defaultZones")).seedDefaultZones(quick.id, model);
          await refreshZones();
        }
        await setAppSettings({ seededStarterZones: true });
      } finally {
        zonesRef.current = false;
      }
    })();
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [providersLoaded, appSettingsLoaded, seededStarterZones, providers]);

  // Seed the built-in skill templates, so the Skills panel starts populated.
  // Provider-independent. Runs on first launch, and again whenever the shipped
  // set grows past what this install has seen — otherwise a skill added in a
  // later version would only ever reach brand-new installs.
  useEffect(() => {
    if (!appSettingsLoaded || skillsRef.current) return;
    if (seededSkills && seededSkillsVersion >= SKILL_SEED_VERSION) return;
    skillsRef.current = true;
    (async () => {
      try {
        const existing = await api.listSkills();
        // On a genuine first run into a catalog the user has already filled
        // themselves, stay out of it — they built that list deliberately. A
        // later top-up is a different matter: the install has accepted the
        // built-ins before, so the ones added since are filled in by name.
        const theirs = !seededSkills && existing.length > 0;
        const [{ seedDefaultSkills, DEFAULT_SKILLS }, { retireDefaultSkills, refreshDefaultSkills }] = await Promise.all([import("./lib/defaultSkills"), import("./lib/retiredSkills")]);
        const retired = await retireDefaultSkills(existing, api.deleteSkill);
        const seeded = theirs ? 0 : await seedDefaultSkills(existing.map((s) => s.name));
        const updated = await refreshDefaultSkills(existing, DEFAULT_SKILLS, api.upsertSkill);
        if (retired + seeded + updated > 0) await refreshSkills();
        await setAppSettings({ seededSkills: true, seededSkillsVersion: SKILL_SEED_VERSION });
      } finally {
        skillsRef.current = false;
      }
    })();
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [appSettingsLoaded, seededSkills, seededSkillsVersion]);

  // First-run setup, until a provider exists or the user waves it away. Skipping
  // swaps the overlay for a banner rather than leaving the state unexplained —
  // see `onboardingSkipped`. Both wait on appSettingsLoaded so a skip recorded
  // last session doesn't flash the overlay on the way in.
  const ready = providersLoaded && appSettingsLoaded;
  const noProvider = ready && providers.length === 0;
  const setupStarted = useRef(false);
  const showOnboarding = setupOpen(setupStarted.current || !!onboardingStarted, ready, providers, !!onboardingSkipped);
  if (showOnboarding) setupStarted.current = true;
  const showNoProviderBanner = noProvider && onboardingSkipped;

  // Nothing to show and nothing to load: this device holds no copy of anything,
  // which is the point. Rendered before the rest of the tree so the seeders and
  // the provider check never run against a backend that is not there.
  // A browser tab the app opened on itself (0.21): nothing to draw until its
  // one-time code is traded for a session, and nothing to do once the app that
  // issued it has quit.
  if (isLocalBrowser() && !remote.session) {
    return (
      <div className="flex h-full w-full items-center justify-center p-6 text-center text-sm text-[var(--color-text-muted)]">
        {remote.browserEnded
          ? "This session ended when MultiZone closed. Open it again (tray icon → Open in browser)."
          : "Signing in…"}
      </div>
    );
  }

  if (remote.needsPairing || pairingOpen) {
    return (
      <div className="h-full w-full overflow-hidden text-[var(--color-text)]">
        <BackgroundEffect />
        <div className="relative z-10 h-full w-full">
          <PairingScreen onPaired={() => window.location.reload()} />
        </div>
      </div>
    );
  }

  return (
    <div className="h-full w-full overflow-hidden text-[var(--color-text)]">
      <AppData />
      <BackgroundEffect />
      <div className="relative z-10 flex h-full w-full flex-col">
        {/* The window chrome is the desktop's; a phone has the system's. */}
        {!remote.shell && <TitleBar />}
        <div className="relative flex min-h-0 flex-1 flex-col">
        <TopBars>
          {remote.session && <ConnectionBanner state={remote.connection} />}
          {/* Above the chat, not inside it: the call that is waiting is often not
              in the chat you are looking at. */}
          <ApprovalQueue />
        </TopBars>
        {showNoProviderBanner && <NoProviderBanner />}
        <McpApprovalBanner />
        {/* Onboarding overlays only the content area so the title bar stays
            draggable/resizable while it's up. */}
        <div className="relative flex flex-1 overflow-hidden">
          {/* On a phone the sidebar overlays the chat instead of sitting beside
              it (0.17.3). A 288px column beside a chat panel needs roughly twice
              the width a handset has, and the two side by side is what the first
              build actually did — both squeezed, the chat's own content clipped.
              Its menu button is in the phone's tab strip (MobileTiles). */}
          {/* On a wide window the sidebar and the workspace sections are panes
              of the layout ChatPanel draws (0.21.0), moved and docked like any
              tab. On a phone they stay drawers over the chat. */}
          {narrow && <SidebarSlot />}
          <ChatPanel />
          {narrow && <WorkspacePanel />}
          {showOnboarding && <Onboarding />}
          {shortcutsHelpOpen && <ShortcutsHelpModal onClose={closeShortcutsHelp} />}
          {helpOpen && <HelpModal topic={helpTopic} onClose={closeHelp} />}
          {/* Above the panels but inside the content area, so the title bar
              stays draggable while it is up (same reasoning as onboarding). */}
          {paletteSeen.current && <CommandPalette />}
        </div>
        </div>
      </div>
      {/* App-wide so the confirmation can sit above onboarding as well as the
          chat — a settings file may be dropped or picked from either. */}
      {importing && <ImportSettingsDialog />}
      {/* Checks for a new release shortly after launch and only appears if it
          finds one — see UpdatePrompt for why the failures stay quiet. */}
      <UpdatePrompt />
      <WhatsNew />
      <SyncGiveBack />
      {/* Right-click anywhere gets the app's menu, never the webview's (0.22). */}
      <AppContextMenu />
      {/* Failures of one-off actions that have no panel to show them in. */}
      <ErrorToasts />
      <Announcer />
      <ReminderToasts />
      <NotebookElsewhere />
    </div>
  );
}
