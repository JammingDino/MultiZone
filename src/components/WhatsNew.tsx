import { useEffect, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { Sparkles } from "lucide-react";
import { Modal, ModalTitle } from "@/components/common/Modal";
import { Markdown } from "@/components/Renderers/Markdown";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { useApp } from "@/store/app";
import { whatsNewDecision } from "@/lib/whatsNew";
import { hasReleaseNotes, loadReleaseNotes } from "@/lib/whatsNewNotes";

/** The release notes of one version, as a dialog. Also used from Settings → Data. */
export function WhatsNewDialog({ version, onClose }: { version: string; onClose: () => void }) {
  const [notes, setNotes] = useState<string | null>(null);
  useEffect(() => {
    void loadReleaseNotes(version).then(setNotes);
  }, [version]);
  return (
    <Modal
      onClose={onClose}
      size="dialog"
      className="w-[560px]"
      header={
        <>
          <Sparkles size={16} className="shrink-0 text-[var(--color-accent)]" />
          <ModalTitle>What's new in {version}</ModalTitle>
        </>
      }
    >
      <div className="min-h-0 max-h-[60vh] overflow-y-auto px-5 py-4">
        {notes ? <Markdown source={notes} fontSize="13px" plainTables /> : <span className="text-xs text-[var(--color-text-muted)]">No release notes for this version.</span>}
      </div>
      <div className="flex shrink-0 justify-end border-t border-[var(--color-border)] px-5 py-3">
        <button onClick={onClose} className={`rounded-lg px-3.5 py-1.5 text-[12.5px] font-semibold ${PRIMARY_ACTION}`}>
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
