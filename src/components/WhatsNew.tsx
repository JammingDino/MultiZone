import { useEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { Sparkles } from "lucide-react";
import { Modal, ModalTitle } from "@/components/common/Modal";
import { Markdown } from "@/components/Renderers/Markdown";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { useApp } from "@/store/app";
import { whatsNewDecision } from "@/lib/whatsNew";
import { hasReleaseNotes, loadReleaseNotes } from "@/lib/whatsNewNotes";
import { tryItems, type TryId } from "@/lib/whatsNewTry";
import { openGoals } from "@/components/Goals/openGoals";
import { tryNotebook } from "@/components/Sidebar/BoardList";
import { JOIN } from "@/components/Chat/ShareChat";
import { openEverything } from "@/lib/everything";
import { openSettingAt } from "@/components/Settings/SettingsSearch";
import { later } from "@/lib/part";
import { reportError } from "@/lib/reportError";
import { smoothScroll } from "@/lib/smoothScroll";

const settingsIndex = later(() => import("@/lib/settingsIndex.generated"));

/** Opens Settings at one section, scrolled to it. */
async function openSection(tab: string, heading: string) {
  const e = (await settingsIndex().catch(() => null))?.SETTINGS_INDEX.find((x) => x.tab === tab && x.heading === heading);
  if (e) openSettingAt(e); else useApp.getState().openSettings();
}

/** Opens where a feature lives. Share needs a chat, so without one it opens that feature's help instead. */
function openTry(id: TryId) {
  const s = useApp.getState();
  switch (id) {
    case "goals": return openGoals();
    case "automations": s.setSettingsTab("automations"); return s.openSettings();
    case "everything": return openEverything();
    case "notebook": return void tryNotebook().catch(reportError("Couldn't start the notebook"));
    case "share": return s.activeChatId ? s.openShare(s.activeChatId) : s.openHelp("live-sharing");
    case "join": return s.openShare(JOIN);
    case "packs": return void openSection("data", "Packs");
    case "secrets": s.setSettingsTab("secrets"); return s.openSettings();
    case "mcp": s.setSettingsTab("mcp"); return s.openSettings();
    case "browser": return void openSection("agents", "Agent browser");
    case "speed": return void openSection("data", "Speed report");
  }
}

/** The release notes of one version, as a dialog. Also used from Settings → Data. */
export function WhatsNewDialog({ version, onClose }: { version: string; onClose: () => void }) {
  const tries = tryItems(version);
  const [notes, setNotes] = useState<string | null>(null);
  const tryRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    void loadReleaseNotes(version).then(setNotes);
  }, [version]);
  return (
    <Modal
      onClose={onClose}
      size="dialog"
      className="w-[35rem]"
      header={
        <>
          <Sparkles size={16} className="shrink-0 text-[var(--color-accent)]" />
          <ModalTitle>What's new in {version}</ModalTitle>
        </>
      }
    >
      <div className="min-h-0 max-h-[60vh] overflow-y-auto px-5 py-4">
        {notes ? <Markdown source={notes} fontSize="0.875rem" plainTables /> : <span className="text-xs text-[var(--color-text-muted)]">No release notes for this version.</span>}
        {tries.length > 0 && (
          <div ref={tryRef} className="mt-5 border-t border-[var(--color-border)] pt-4" data-testid="whatsnew-try">
            <div className="mb-3 text-base font-semibold">Try it</div>
            <ul className="flex flex-col gap-2.5">
              {tries.map((t) => (
                <li key={t.id} className="flex items-center gap-4 rounded-lg border border-[var(--color-border)] bg-[var(--color-bg)]/40 px-4 py-3">
                  <div className="min-w-0 flex-1">
                    <div className="text-sm font-semibold">{t.title}</div>
                    <div className="mt-0.5 text-[0.8125rem] leading-snug text-[var(--color-text-muted)]">{t.blurb}</div>
                  </div>
                  <button
                    data-testid={`try-${t.id}`}
                    onClick={() => { onClose(); openTry(t.id); }}
                    className="shrink-0 rounded-lg border border-[var(--color-accent)]/50 px-4 py-1.5 text-[0.8125rem] font-semibold text-[var(--color-accent)] hover:bg-[var(--color-accent)]/10 coarse:min-h-11"
                  >
                    Try it
                  </button>
                </li>
              ))}
            </ul>
          </div>
        )}
      </div>
      <div className="flex shrink-0 items-center justify-between gap-3 border-t border-[var(--color-border)] px-5 py-4">
        {tries.length > 0 ? <button onClick={() => tryRef.current?.scrollIntoView({ block: "start", behavior: smoothScroll() })} className="text-xs text-[var(--color-accent)] underline-offset-2 hover:underline coarse:min-h-11">Try the new things ↓</button> : <span />}
        <button onClick={onClose} className={`rounded-lg px-5 py-2 text-[0.8125rem] font-semibold coarse:min-h-11 ${PRIMARY_ACTION}`}>
          Got it
        </button>
      </div>
    </Modal>
  );
}

/** Launch-time: the first start on a new version shows its notes once (setting `whatsNew`). */
export function WhatsNew() {
  const loaded = useApp((s) => s.appSettingsLoaded);
  const providersLoaded = useApp((s) => s.providersLoaded);
  const hasProviders = useApp((s) => s.providers.length > 0);
  const s = useApp((st) => st.appSettings);
  const setAppSettings = useApp((st) => st.setAppSettings);
  const [version, setVersion] = useState<string | null>(null);
  const done = useState({ v: false })[0];

  useEffect(() => {
    if (!loaded || !providersLoaded || done.v) return;
    done.v = true;
    void getVersion().then((current) => {
      const d = whatsNewDecision({
        enabled: s.whatsNew,
        seen: s.whatsNewSeenVersion,
        current,
        freshInstall: !hasProviders && !s.whatsNewSeenVersion,
        hasNotes: hasReleaseNotes(current),
      });
      if (d.record) void setAppSettings({ whatsNewSeenVersion: current });
      if (d.show) setVersion(current);
    }).catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [loaded, providersLoaded]);

  if (!version) return null;
  const close = () => {
    void setAppSettings({ whatsNewSeenVersion: version });
    setVersion(null);
  };
  return <WhatsNewDialog version={version} onClose={close} />;
}
